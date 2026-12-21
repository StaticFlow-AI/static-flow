use std::fs;

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use static_flow_embedding::TEXT_VECTOR_DIM_ZH;
use static_flow_lance::{lancedb, storage};
use static_flow_shared::video::{
    Video, VideoChapter, VideoFile, VideoInfo, VideoLine, VideoSearchMode,
};

use super::{Artwork, Edition, VideoSources, VideoStore, ASSETS, CATALOG, SEGMENTS};

fn edition(bytes: &[u8]) -> VideoFile {
    VideoFile {
        sha256: format!("{:x}", Sha256::digest(bytes)),
        bytes: bytes.len() as u64,
        label: "测试版".into(),
    }
}

fn vector(stars: bool) -> Vec<f32> {
    let mut v = vec![0.0; TEXT_VECTOR_DIM_ZH];
    v[usize::from(stars)] = 1.0;
    v
}

fn embed(texts: &[String]) -> Result<Vec<Vec<f32>>> {
    Ok(texts.iter().map(|t| vector(t.contains("星空"))).collect())
}

#[tokio::test]
async fn release_publishes_last_keeps_stable_blobs_and_seeks_bilingual_scenes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let db = lancedb::connect(root.join("content").to_str().context("temp path")?)
        .execute()
        .await?;
    let store = VideoStore::new(&db);
    assert_eq!(store.list(0, 1).await?.total, 0);
    assert!(db.table_names().execute().await?.is_empty());
    let mp4 = root.join("test.mp4");
    let mov = root.join("test.mov");
    let jpg = root.join("test.jpg");
    let mut bytes = b"\0\0\0\x14ftypisom".to_vec();
    bytes.resize((1 << 20) + 23, 42);
    let archive = b"\0\0\0\x14ftypqt  more";
    fs::write(&mp4, &bytes)?;
    fs::write(&mov, b"broken")?;
    let still = [0xff, 0xd8, 0xff, 0xe0, 1, 2, 3, 0xff, 0xd9];
    fs::write(&jpg, still)?;
    let sources = || VideoSources {
        playback: &mp4,
        archive: Some(&mov),
        poster: &jpg,
        storyboard: &jpg,
    };
    let mut film = Video {
        info: VideoInfo {
            id: "test-night".into(),
            title: "夏日来信".into(),
            synopsis: "暑假的约定".into(),
            tags: vec!["短片".into()],
            published_on: "2026-01-15".into(),
            duration_ms: 9200,
            width: 640,
            height: 360,
            playback: edition(&bytes),
            archive: Some(edition(archive)),
        },
        chapters: vec![
            VideoChapter {
                start_ms: 0,
                title: "雨伞".into(),
                summary: "下雨的车站".into(),
                lines: vec![],
            },
            VideoChapter {
                start_ms: 4000,
                title: "栈桥".into(),
                summary: "看星空".into(),
                lines: vec![VideoLine {
                    start_ms: 4750,
                    end_ms: 6600,
                    zh: "青梅竹马".into(),
                    ja: "幼なじみ".into(),
                }],
            },
        ],
    };
    assert!(store.import_with(&film, sources(), embed).await.is_err());
    assert!(store
        .open(&film.info.id, Edition::Playback)
        .await?
        .is_none());
    fs::write(&mov, archive)?;
    assert!(store.import_with(&film, sources(), embed).await?);
    let assets = db.open_table(ASSETS).execute().await?;
    let version = assets.version().await?;
    assert!(
        !store
            .import_with(&film, sources(), |_| bail!("should not re-embed"))
            .await?
    );
    assert_eq!(assets.version().await?, version);
    for (name, count) in [(CATALOG, 1), (SEGMENTS, 3), (ASSETS, 2)] {
        let table = db.open_table(name).execute().await?;
        assert_eq!(table.count_rows(None).await?, count);
        assert!(storage::table_uses_stable_row_ids(&table).await?);
    }
    storage::require_managed_blob(&assets, "bytes").await?;
    fs::remove_file(&mp4)?;
    fs::remove_file(&mov)?;
    let id = &film.info.id;
    assert_eq!(store.verify(id).await?, film);
    assert_eq!(store.artwork(id, Artwork::Poster).await?, Some(still.to_vec()));
    let (_, file) = store
        .open(id, Edition::Playback)
        .await?
        .context("payload")?;
    assert_eq!(file.read_range(4..8).await?.as_ref(), b"ftyp");
    assert_eq!(
        file.read_range(file.size() - 8..file.size())
            .await?
            .as_ref(),
        &[42; 8]
    );
    assert!(store.get("a' OR true --").await.is_err());
    for (q, mode, time) in [
        ("夏日来信", VideoSearchMode::Keyword, 0),
        ("幼なじみ", VideoSearchMode::Keyword, 4750),
        ("青梅竹马", VideoSearchMode::Hybrid, 4750),
        ("儿时的朋友", VideoSearchMode::Semantic, 4000),
    ] {
        let found = store.search_with(q, mode, 5, |_| Ok(vector(true))).await?;
        assert_eq!(found.len(), 1, "{q}");
        assert_eq!(found[0].at_ms, time, "{q}");
    }
    assert!(store
        .search("无人飞船", VideoSearchMode::Keyword, 10)
        .await?
        .is_empty());
    film.info.title = "未获准的修改".into();
    assert!(store.import_with(&film, sources(), embed).await.is_err());
    film.info.id = "second-cut".into();
    film.info.published_on = "2026-01-16".into();
    assert!(store.import_with(&film, sources(), embed).await?);
    assert_eq!(store.list(0, 1).await?.items, vec![film.info.clone()]);
    assert_eq!(store.list(1, 1).await?.items[0].id, "test-night");
    assert_eq!(
        db.open_table(ASSETS)
            .execute()
            .await?
            .count_rows(None)
            .await?,
        2
    );
    Ok(())
}
