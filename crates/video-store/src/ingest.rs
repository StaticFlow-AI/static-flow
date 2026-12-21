//! Immutable local imports. The caller serializes writers for the database.
//! A retry can reuse verified files and the complete scene batch of a previous
//! interrupted attempt. Only the final catalog append publishes the release.

use std::{path::Path, sync::Arc};

use anyhow::{ensure, Context, Result};
use chrono::NaiveDate;
use futures::TryStreamExt;
use sha2::{Digest, Sha256};
use static_flow_embedding::{embed_texts_with_language, TextEmbeddingLanguage, TEXT_VECTOR_DIM_ZH};
use static_flow_lance::{
    arrow::buffer::{Buffer, OffsetBuffer},
    arrow_array::{
        types::Float32Type, Array, BinaryArray, FixedSizeListArray, LargeBinaryArray, RecordBatch,
        StringArray, UInt32Array, UInt64Array,
    },
    arrow_schema::{DataType, Field, Schema},
    lancedb::{
        self,
        index::{Index, IndexType},
        query::{ExecutableQuery, QueryBase, Select},
        Table,
    },
    storage,
};
use static_flow_shared::video::{Video, VideoFile};
use tokio::io::AsyncReadExt;

use super::{
    column, open_file,
    search::{documents, tokens},
    valid_digest, valid_id, Artwork, BlobFile, Edition, VideoStore, ASSETS, CATALOG, SEGMENTS,
};

const MAX_FILE: u64 = 1 << 30;
const MAX_STILL: u64 = 4 << 20;
const MAX_CHAPTERS: usize = 256;

/// Paths are input-only. No local path or remote signed URL is kept in the
/// catalog.
pub struct VideoSources<'a> {
    /// H.264 / AAC MP4.
    pub playback: &'a Path,
    /// MOV, required exactly when the manifest includes it.
    pub archive: Option<&'a Path>,
    /// JPEG cover.
    pub poster: &'a Path,
    /// Four-column JPEG contact sheet.
    pub storyboard: &'a Path,
}

fn text_ok(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(char::is_control)
}

fn validate_file(file: &VideoFile) -> Result<()> {
    ensure!(
        valid_digest(&file.sha256)
            && (12..=MAX_FILE).contains(&file.bytes)
            && text_ok(&file.label, 256),
        "invalid video file metadata or edition exceeds 1 GiB"
    );
    Ok(())
}

/// Check manifest invariants before reading any large inputs or creating
/// tables.
pub fn validate(video: &Video) -> Result<()> {
    let info = &video.info;
    ensure!(valid_id(&info.id), "video ID must be a lowercase ASCII slug");
    ensure!(
        text_ok(&info.title, 512)
            && text_ok(&info.synopsis, 4096)
            && info.tags.len() <= 32
            && info.tags.iter().all(|tag| text_ok(tag, 128)),
        "invalid video metadata"
    );
    ensure!(
        info.published_on.len() == 10
            && NaiveDate::parse_from_str(&info.published_on, "%Y-%m-%d").is_ok(),
        "invalid publication date"
    );
    ensure!(
        (1..=86_400_000).contains(&info.duration_ms)
            && (1..=8192).contains(&info.width)
            && (1..=8192).contains(&info.height),
        "invalid video duration or dimensions"
    );
    validate_file(&info.playback)?;
    if let Some(archive) = &info.archive {
        validate_file(archive)?;
        ensure!(archive.sha256 != info.playback.sha256, "identical playback and archive");
    }
    ensure!(
        (1..=MAX_CHAPTERS).contains(&video.chapters.len())
            && video
                .chapters
                .first()
                .is_some_and(|scene| scene.start_ms == 0),
        "the first chapter must begin at zero"
    );
    for (i, scene) in video.chapters.iter().enumerate() {
        let end = video
            .chapters
            .get(i + 1)
            .map_or(info.duration_ms, |next| next.start_ms);
        ensure!(
            scene.start_ms < end
                && end <= info.duration_ms
                && text_ok(&scene.title, 256)
                && text_ok(&scene.summary, 2048)
                && scene.lines.len() <= 64,
            "invalid chapter {}",
            i + 1
        );
        let mut last = scene.start_ms;
        for line in &scene.lines {
            ensure!(
                line.start_ms >= last
                    && line.start_ms < end
                    && line.start_ms < line.end_ms
                    && line.end_ms <= info.duration_ms
                    && text_ok(&line.zh, 1024)
                    && text_ok(&line.ja, 1024),
                "invalid dialogue in chapter {}",
                i + 1
            );
            last = line.start_ms;
        }
    }
    ensure!(serde_json::to_vec(video)?.len() <= 1 << 20, "manifest exceeds 1 MiB");
    Ok(())
}

fn utf8(name: &str) -> Field {
    Field::new(name, DataType::Utf8, false)
}

fn catalog_batch(video: &Video, poster: &[u8], storyboard: &[u8]) -> Result<RecordBatch> {
    let schema = Arc::new(Schema::new(vec![
        utf8("id"),
        utf8("published_on"),
        utf8("title"),
        utf8("info"),
        utf8("chapters"),
        Field::new("poster", DataType::Binary, false),
        Field::new("storyboard", DataType::Binary, false),
    ]));
    let info = &video.info;
    Ok(RecordBatch::try_new(schema, vec![
        Arc::new(StringArray::from(vec![info.id.as_str()])),
        Arc::new(StringArray::from(vec![info.published_on.as_str()])),
        Arc::new(StringArray::from(vec![info.title.as_str()])),
        Arc::new(StringArray::from(vec![serde_json::to_string(info)?])),
        Arc::new(StringArray::from(vec![serde_json::to_string(&video.chapters)?])),
        Arc::new(BinaryArray::from(vec![poster])),
        Arc::new(BinaryArray::from(vec![storyboard])),
    ])?)
}

fn scene_batch(id: &str, texts: &[String], vectors: Vec<Vec<f32>>) -> Result<RecordBatch> {
    ensure!(
        vectors.len() == texts.len()
            && vectors.iter().all(|v| v.len() == TEXT_VECTOR_DIM_ZH
                && v.iter().all(|x| x.is_finite())
                && v.iter().any(|x| *x != 0.0)),
        "invalid video embedding"
    );
    let vectors = FixedSizeListArray::from_iter_primitive::<Float32Type, _, _>(
        vectors.into_iter().map(|v| Some(v.into_iter().map(Some))),
        TEXT_VECTOR_DIM_ZH as i32,
    );
    let schema = Arc::new(Schema::new(vec![
        utf8("video_id"),
        Field::new("ordinal", DataType::UInt32, false),
        utf8("scene_text"),
        utf8("searchable_text"),
        Field::new("vector_zh", vectors.data_type().clone(), false),
    ]));
    Ok(RecordBatch::try_new(schema, vec![
        Arc::new(StringArray::from(vec![id; texts.len()])),
        Arc::new(UInt32Array::from_iter_values(0..u32::try_from(texts.len())?)),
        Arc::new(StringArray::from_iter_values(texts)),
        Arc::new(StringArray::from_iter_values(texts.iter().map(|t| tokens(t)))),
        Arc::new(vectors),
    ])?)
}

async fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>> {
    let f = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("open {}", path.display()))?;
    let stat = f.metadata().await?;
    ensure!(
        stat.is_file() && stat.len() <= max,
        "oversize or non-regular input {}",
        path.display()
    );
    let mut bytes = Vec::with_capacity(usize::try_from(stat.len())?);
    f.take(max + 1).read_to_end(&mut bytes).await?;
    ensure!(bytes.len() as u64 == stat.len(), "input changed while reading {}", path.display());
    Ok(bytes)
}

async fn read_jpeg(path: &Path) -> Result<Vec<u8>> {
    let bytes = read_bounded(path, MAX_STILL).await?;
    ensure!(
        bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9]),
        "expected complete JPEG {}",
        path.display()
    );
    Ok(bytes)
}

async fn verify_blob(blob: &BlobFile, file: &VideoFile) -> Result<()> {
    let mut hasher = Sha256::new();
    let mut start = 0;
    while start < blob.size() {
        let end = (start + (1 << 20)).min(blob.size());
        let bytes = blob.read_range(start..end).await?;
        ensure!(bytes.len() as u64 == end - start, "short video read");
        hasher.update(&bytes);
        start = end;
    }
    ensure!(
        blob.size() == file.bytes && format!("{:x}", hasher.finalize()) == file.sha256,
        "video payload does not match its SHA-256"
    );
    Ok(())
}

async fn stage_file(table: &Table, file: &VideoFile, path: &Path) -> Result<()> {
    if let Some(blob) = open_file(table, file).await? {
        return verify_blob(&blob, file).await;
    }
    let data = read_bounded(path, file.bytes).await?;
    ensure!(
        data.len() as u64 == file.bytes
            && data.get(4..8) == Some(b"ftyp")
            && format!("{:x}", Sha256::digest(&data)) == file.sha256,
        "file size, container or hash mismatch for {}",
        path.display()
    );
    let offsets = OffsetBuffer::new(vec![0_i64, i64::try_from(data.len())?].into());
    let payload = LargeBinaryArray::try_new(offsets, Buffer::from_vec(data), None)?;
    let batch = RecordBatch::try_new(table.schema().await?, vec![
        Arc::new(StringArray::from(vec![file.sha256.as_str()])),
        Arc::new(UInt64Array::from(vec![file.bytes])),
        storage::blob_array(payload)?,
    ])?;
    table.add(batch).execute().await?;
    verify_blob(
        &open_file(table, file)
            .await?
            .context("missing staged video")?,
        file,
    )
    .await
}

async fn check_scenes(table: &Table, id: &str, texts: &[String]) -> Result<()> {
    let mut rows = table
        .query()
        .only_if(format!("video_id = '{id}'"))
        .select(Select::columns(&["ordinal", "scene_text", "searchable_text", "vector_zh"]))
        .limit(texts.len() + 1)
        .execute()
        .await?;
    let mut seen = vec![false; texts.len()];
    while let Some(batch) = rows.try_next().await? {
        let ordinals = column::<UInt32Array>(&batch, "ordinal")?;
        let raw = column::<StringArray>(&batch, "scene_text")?;
        let terms = column::<StringArray>(&batch, "searchable_text")?;
        let vectors = column::<FixedSizeListArray>(&batch, "vector_zh")?;
        ensure!(vectors.value_length() == TEXT_VECTOR_DIM_ZH as i32, "unexpected embedding size");
        for row in 0..batch.num_rows() {
            let i = ordinals.value(row) as usize;
            let expected = texts.get(i).context("unexpected video segment")?;
            let flag = seen.get_mut(i).context("invalid segment ordinal")?;
            ensure!(
                !*flag && raw.value(row) == expected && terms.value(row) == tokens(expected),
                "duplicate or changed segment for {id} at ordinal {i}"
            );
            *flag = true;
        }
    }
    ensure!(seen.into_iter().all(|v| v), "incomplete video index for {id}");
    Ok(())
}

async fn ensure_lookup(table: &Table, name: &str) -> Result<()> {
    if !table
        .list_indices()
        .await?
        .iter()
        .any(|idx| idx.columns == [name] && idx.index_type == IndexType::BTree)
    {
        table
            .create_index(&[name], Index::BTree(Default::default()))
            .execute()
            .await?;
    }
    Ok(())
}

impl VideoStore<'_> {
    /// Validate, stage and publish under an exclusive writer lock held by the
    /// CLI. Returns false for a verified, byte-identical existing release.
    pub async fn import(&self, video: &Video, sources: VideoSources<'_>) -> Result<bool> {
        self.import_with(video, sources, |texts| {
            embed_texts_with_language(texts, TextEmbeddingLanguage::Chinese)
        })
        .await
    }

    pub(super) async fn import_with(
        &self,
        video: &Video,
        sources: VideoSources<'_>,
        embed: impl FnOnce(&[String]) -> Result<Vec<Vec<f32>>> + Send + 'static,
    ) -> Result<bool> {
        validate(video)?;
        ensure!(
            sources.archive.is_some() == video.info.archive.is_some(),
            "archive flag differs from manifest"
        );
        let poster = read_jpeg(sources.poster).await?;
        let storyboard = read_jpeg(sources.storyboard).await?;
        let id = &video.info.id;
        if let Some(existing) = self.get(id).await? {
            ensure!(
                &existing == video
                    && self.artwork(id, Artwork::Poster).await?.as_ref() == Some(&poster)
                    && self.artwork(id, Artwork::Storyboard).await?.as_ref() == Some(&storyboard),
                "video {id} already exists with different metadata or artwork. Choose a new ID \
                 for a new cut"
            );
            self.verify(id).await?;
            return Ok(false);
        }
        let catalog = catalog_batch(video, &poster, &storyboard)?;
        let texts = documents(video);
        let (texts, vectors) = tokio::task::spawn_blocking(move || {
            let vectors = embed(&texts)?;
            Ok::<_, anyhow::Error>((texts, vectors))
        })
        .await??;
        let scenes = scene_batch(id, &texts, vectors)?;
        let assets = storage::ensure_table(
            self.db,
            ASSETS,
            storage::managed_schema(Schema::new(vec![
                utf8("id"),
                Field::new("size", DataType::UInt64, false),
                lancedb::blob("bytes", false),
            ])),
        )
        .await?;
        stage_file(&assets, &video.info.playback, sources.playback).await?;
        if let Some((archive, path)) = video.info.archive.as_ref().zip(sources.archive) {
            stage_file(&assets, archive, path).await?;
        }
        ensure_lookup(&assets, "id").await?;
        let segments = storage::ensure_table(self.db, SEGMENTS, scenes.schema()).await?;
        if segments
            .count_rows(Some(format!("video_id = '{id}'")))
            .await?
            == 0
        {
            segments.add(scenes).execute().await?;
        }
        check_scenes(&segments, id, &texts).await?;
        ensure_lookup(&segments, "video_id").await?;
        if !segments
            .list_indices()
            .await?
            .iter()
            .any(|idx| idx.columns == ["searchable_text"] && idx.index_type == IndexType::FTS)
        {
            segments
                .create_index(&["searchable_text"], Index::FTS(Default::default()))
                .execute()
                .await?;
        }
        // Exact vector scan is appropriate for short catalogs. Policy
        // maintenance may later add IVF_FLAT without changing the query or the
        // stored vectors.
        let table = storage::ensure_table(self.db, CATALOG, catalog.schema()).await?;
        ensure_lookup(&table, "id").await?;
        ensure!(self.get(id).await?.is_none(), "another writer published video {id}");
        table.add(catalog).execute().await?;
        ensure!(self.get(id).await?.as_ref() == Some(video), "catalog read-back mismatch");
        Ok(true)
    }

    /// Reopen a published release and verify all edition bytes, images and
    /// searchable text.
    pub async fn verify(&self, id: &str) -> Result<Video> {
        let video = self.get(id).await?.context("video does not exist")?;
        validate(&video)?;
        for kind in [Artwork::Poster, Artwork::Storyboard] {
            let bytes = self.artwork(id, kind).await?.context("missing artwork")?;
            ensure!(
                bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9]),
                "invalid JPEG"
            );
        }
        for edition in [Edition::Playback, Edition::Archive] {
            if edition == Edition::Archive && video.info.archive.is_none() {
                continue;
            }
            let (file, blob) = self
                .open(id, edition)
                .await?
                .context("missing video edition")?;
            verify_blob(&blob, &file).await?;
        }
        let segments = self.db.open_table(SEGMENTS).execute().await?;
        check_scenes(&segments, id, &documents(&video)).await?;
        Ok(video)
    }
}
