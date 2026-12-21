//! Video releases live in the content database. Readers open existing tables
//! only. Writers verify content-addressed editions and the scene index before
//! making a release visible with one catalog append.

mod ingest;
mod search;
#[cfg(test)]
mod tests;

use anyhow::{ensure, Context, Result};
use futures::TryStreamExt;
pub use ingest::{validate, VideoSources};
pub use static_flow_lance::lancedb::blob::BlobFile;
use static_flow_lance::{
    arrow_array::{Array, BinaryArray, RecordBatch, StringArray},
    lancedb::{
        query::{ColumnOrdering, ExecutableQuery, QueryBase, Select},
        Connection, Table,
    },
    storage,
};
use static_flow_shared::video::{Video, VideoFile, VideoInfo, VideoPage};

const CATALOG: &str = "videos";
const ASSETS: &str = "video_assets";
const SEGMENTS: &str = "video_segments";

/// Content tables used by the catalog, scene search and streaming.
pub const VIDEO_TABLE_NAMES: &[&str] = &[CATALOG, SEGMENTS, ASSETS];

/// A scoped adapter over the site's existing content connection.
#[derive(Clone, Copy)]
pub struct VideoStore<'a> {
    db: &'a Connection,
}

/// Browser playback and downloadable source edition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edition {
    /// H.264 / AAC MP4.
    Playback,
    /// Additional MOV, potentially with a lossless soundtrack.
    Archive,
}

/// Small stills are inline binary columns, projected only by the image routes.
#[derive(Clone, Copy)]
pub enum Artwork {
    /// Full-size JPEG cover.
    Poster,
    /// Chapter thumbnails packed in four columns in chronological order.
    Storyboard,
}

impl Artwork {
    fn column(self) -> &'static str {
        match self {
            Self::Poster => "poster",
            Self::Storyboard => "storyboard",
        }
    }
}

/// Validate slugs before interpolation in SQL predicates or attachment names.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id != "search"
        && id.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn column<'a, T: Array + 'static>(batch: &'a RecordBatch, name: &str) -> Result<&'a T> {
    batch
        .column_by_name(name)
        .and_then(|a| a.as_any().downcast_ref::<T>())
        .filter(|a| a.null_count() == 0)
        .with_context(|| format!("missing, null or invalid video column {name}"))
}

fn string(batch: &RecordBatch, name: &str, row: usize) -> Result<String> {
    Ok(column::<StringArray>(batch, name)?.value(row).to_owned())
}

fn info(batch: &RecordBatch, row: usize) -> Result<VideoInfo> {
    let value: VideoInfo = serde_json::from_str(column::<StringArray>(batch, "info")?.value(row))?;
    ensure!(
        valid_id(&value.id) && value.id == column::<StringArray>(batch, "id")?.value(row),
        "inconsistent video ID"
    );
    Ok(value)
}

async fn lookup(table: &Table, id: &str, columns: &[&str]) -> Result<Option<RecordBatch>> {
    ensure!(valid_id(id), "invalid video ID");
    let mut stream = table
        .query()
        .only_if(format!("id = '{id}'"))
        .select(Select::columns(columns))
        .limit(2)
        .execute()
        .await?;
    let mut result = None;
    while let Some(batch) = stream.try_next().await? {
        if batch.num_rows() > 0 {
            ensure!(batch.num_rows() == 1 && result.is_none(), "duplicate ID in video catalog");
            result = Some(batch);
        }
    }
    Ok(result)
}

impl<'a> VideoStore<'a> {
    /// Borrow a content connection without opening another database or starting
    /// workers.
    pub fn new(db: &'a Connection) -> Self {
        Self {
            db,
        }
    }

    async fn catalog(&self) -> Result<Option<Table>> {
        match self.db.open_table(CATALOG).execute().await {
            Ok(table) => Ok(Some(table.checkout_current().await?)),
            Err(static_flow_lance::lancedb::Error::TableNotFound {
                ..
            }) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// Page through the metadata only, using a single snapshot for count and
    /// rows.
    pub async fn list(&self, offset: usize, limit: usize) -> Result<VideoPage> {
        let mut page = VideoPage {
            items: Vec::new(),
            total: 0,
        };
        let Some(table) = self.catalog().await? else { return Ok(page) };
        page.total = table.count_rows(None).await?;
        if offset >= page.total {
            return Ok(page);
        }
        let mut rows = table
            .query()
            .select(Select::columns(&["id", "info"]))
            .order_by(Some(vec![
                ColumnOrdering::desc_nulls_last("published_on".into()),
                ColumnOrdering::asc_nulls_last("id".into()),
            ]))
            .offset(offset)
            .limit(limit.clamp(1, 50))
            .execute()
            .await?;
        while let Some(batch) = rows.try_next().await? {
            for row in 0..batch.num_rows() {
                page.items.push(info(&batch, row)?);
            }
        }
        Ok(page)
    }

    /// Read a complete manifest, never the video payloads.
    pub async fn get(&self, id: &str) -> Result<Option<Video>> {
        let Some(table) = self.catalog().await? else { return Ok(None) };
        let Some(batch) = lookup(&table, id, &["id", "info", "chapters"]).await? else {
            return Ok(None);
        };
        Ok(Some(decode_video(&batch, 0)?))
    }

    /// Fetch a cover or contact sheet without reading the movie into memory.
    pub async fn artwork(&self, id: &str, kind: Artwork) -> Result<Option<Vec<u8>>> {
        let Some(table) = self.catalog().await? else { return Ok(None) };
        let name = kind.column();
        let Some(batch) = lookup(&table, id, &[name]).await? else { return Ok(None) };
        Ok(Some(column::<BinaryArray>(&batch, name)?.value(0).to_vec()))
    }

    /// Resolve only a published edition. Metadata and blob handles use the
    /// same asset table version, even if another process compacts the table.
    pub async fn open(&self, id: &str, edition: Edition) -> Result<Option<(VideoFile, BlobFile)>> {
        let Some(table) = self.catalog().await? else { return Ok(None) };
        let Some(batch) = lookup(&table, id, &["id", "info"]).await? else { return Ok(None) };
        let video = info(&batch, 0)?;
        let file = match edition {
            Edition::Playback => video.playback,
            Edition::Archive => match video.archive {
                Some(file) => file,
                None => return Ok(None),
            },
        };
        let assets = self.db.open_table(ASSETS).execute().await?;
        let blob = open_file(&assets, &file)
            .await?
            .context("published edition has no payload")?;
        Ok(Some((file, blob)))
    }
}

fn decode_video(batch: &RecordBatch, row: usize) -> Result<Video> {
    Ok(Video {
        info: info(batch, row)?,
        chapters: serde_json::from_str(column::<StringArray>(batch, "chapters")?.value(row))?,
    })
}

fn valid_digest(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

async fn open_file(table: &Table, file: &VideoFile) -> Result<Option<BlobFile>> {
    ensure!(valid_digest(&file.sha256), "invalid edition digest");
    let snapshot = table.checkout_current().await?;
    storage::require_managed_blob(&snapshot, "bytes").await?;
    let predicate = format!("id = '{}'", file.sha256);
    let Some((_, row)) = storage::lookup_blob_row(&snapshot, predicate, &["id"]).await? else {
        return Ok(None);
    };
    let blob = storage::open_blob(&snapshot, "bytes", row).await?;
    ensure!(blob.size() == file.bytes, "stored video size mismatch");
    Ok(Some(blob))
}
