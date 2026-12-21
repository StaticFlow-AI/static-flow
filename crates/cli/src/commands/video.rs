use std::{fs::OpenOptions, io::Read, path::Path};

use anyhow::{ensure, Context, Result};
use static_flow_shared::video::Video;
use static_flow_store::video_store::{VideoSources, VideoStore};
use static_flow_table_admin::db::connect_db;

use crate::cli::VideoCommands;

pub async fn run(db_path: &Path, command: VideoCommands) -> Result<()> {
    let root = db_path
        .canonicalize()
        .with_context(|| format!("resolve {}", db_path.display()))?;
    ensure!(root.is_dir(), "expected an existing content database directory");
    let db = connect_db(&root).await?;
    let store = VideoStore::new(&db);
    match command {
        VideoCommands::Import {
            manifest,
            file,
            archive,
            poster,
            storyboard,
        } => {
            let mut data = Vec::new();
            let input = std::fs::File::open(manifest)?;
            ensure!(input.metadata()?.is_file(), "manifest must be a regular file");
            input.take((1 << 20) + 1).read_to_end(&mut data)?;
            ensure!(data.len() <= 1 << 20, "manifest exceeds 1 MiB");
            let video: Video = serde_json::from_slice(&data).context("read video manifest")?;
            // A process lock spans the asset checks, scene write and final
            // append. The OS releases it on cancellation or a CLI crash.
            let lock = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(root.join(".video-writer.lock"))?;
            lock.try_lock()
                .context("cannot take the video import lock")?;
            let created = store
                .import(&video, VideoSources {
                    playback: &file,
                    archive: archive.as_deref(),
                    poster: &poster,
                    storyboard: &storyboard,
                })
                .await?;
            println!(
                "{}",
                serde_json::json!({"created":created,"id":video.info.id,"chapters":video.chapters.len(),
                "playback":video.info.playback,"archive":video.info.archive})
            );
        },
        VideoCommands::Verify {
            id,
        } => println!("{}", serde_json::to_string(&store.verify(&id).await?)?),
        VideoCommands::Search {
            query,
            mode,
            limit,
        } => println!("{}", serde_json::to_string(&store.search(&query, mode, limit).await?)?),
    }
    Ok(())
}
