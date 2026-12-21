use std::path::Path;

use anyhow::{Context, Result};
use static_flow_lance::{lancedb, storage};

use super::db_manage::ensure_policy_indexes;
use crate::db::connect_db;

/// The top-level command also covers a sibling music DB. An absent music
/// library is optional, but an unreadable one must fail the command.
pub async fn run(db_path: &Path) -> Result<()> {
    let db = connect_db(db_path).await?;
    let articles = db
        .open_table("articles")
        .execute()
        .await
        .context("cannot open articles, initialize the content database first")?;
    let images = db
        .open_table("images")
        .execute()
        .await
        .context("cannot open images, initialize the content database first")?;
    storage::require_managed_blob(&images, "data").await?;
    ensure_policy_indexes(&articles).await?;
    ensure_policy_indexes(&images).await?;

    for &name in static_flow_store::video_store::VIDEO_TABLE_NAMES {
        match db.open_table(name).execute().await {
            Ok(table) => {
                if name == "video_assets" {
                    storage::require_managed_blob(&table, "bytes").await?;
                }
                ensure_policy_indexes(&table).await?;
            },
            Err(lancedb::Error::TableNotFound {
                ..
            }) => {},
            Err(e) => return Err(e).with_context(|| format!("open video table {name}")),
        }
    }

    let music_path = db_path.parent().unwrap_or(db_path).join("lancedb-music");
    if music_path.try_exists()? {
        let music = connect_db(&music_path).await?;
        match music.open_table("songs").execute().await {
            Ok(songs) => {
                storage::require_managed_blob(&songs, "audio_data").await?;
                ensure_policy_indexes(&songs).await?;
            },
            Err(lancedb::Error::TableNotFound {
                ..
            }) => {},
            Err(error) => return Err(error).context("cannot open the songs table"),
        }
    }
    tracing::info!("Index ensure run finished for {}", db_path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use static_flow_lance::arrow_schema::{DataType, Field, Schema};

    use super::*;
    use crate::db::{has_fts_index, has_scalar_index};

    #[tokio::test]
    async fn bootstrap_indexes_empty_tables_and_reject_an_old_music_writer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let content = dir.path().join("lancedb");
        crate::commands::init::run(&content).await?;
        let db = connect_db(&content).await?;
        let articles = db.open_table("articles").execute().await?;
        let indexes = articles.list_indices().await?;
        assert!(has_scalar_index(&indexes, "id"));
        assert!(has_fts_index(&indexes, "content"));
        run(&content).await?;
        let music = connect_db(&dir.path().join("lancedb-music")).await?;
        run(&content).await?;
        let legacy = music
            .create_empty_table(
                "songs",
                Arc::new(Schema::new(vec![Field::new("audio_data", DataType::LargeBinary, false)])),
            )
            .execute()
            .await?;
        let version = legacy.version().await?;
        let error = run(&content).await.expect_err("reject unmanaged songs");
        assert!(error.to_string().contains("managed Blob v2"));
        legacy.checkout_latest().await?;
        assert_eq!(legacy.version().await?, version);
        Ok(())
    }
}
