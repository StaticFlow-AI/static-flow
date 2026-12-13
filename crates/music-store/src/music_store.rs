use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anyhow::{Context, Result};
use chrono::Utc;
use futures::TryStreamExt;
use serde::{Deserialize, Serialize};
use static_flow_embedding::text::{
    detect_language, embed_text_with_language, TextEmbeddingLanguage, TEXT_VECTOR_DIM_EN,
    TEXT_VECTOR_DIM_ZH,
};
use static_flow_lance::{
    arrow_array::{
        self,
        builder::{
            FixedSizeListBuilder, Float32Builder, LargeBinaryBuilder, StringBuilder,
            TimestampMillisecondBuilder, UInt64Builder,
        },
        Array, FixedSizeListArray, RecordBatch, StringArray, TimestampMillisecondArray,
        UInt64Array,
    },
    arrow_schema::{DataType, Field, Schema, TimeUnit},
    lancedb::{
        self, connect,
        index::{scalar::BTreeIndexBuilder, Index},
        query::{ExecutableQuery, HasQuery, QueryBase, Select},
        table::NewColumnTransform,
        Connection, Table,
    },
};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const SONGS_TABLE: &str = "songs";
const MUSIC_PLAYS_TABLE: &str = "music_plays";
const MUSIC_COMMENTS_TABLE: &str = "music_comments";

pub const MUSIC_TABLE_NAMES: &[&str] = &["songs", "music_plays", "music_comments"];

async fn embed_text_with_language_async(
    text: &str,
    language: TextEmbeddingLanguage,
) -> Result<Vec<f32>> {
    let owned = text.to_string();
    tokio::task::spawn_blocking(move || embed_text_with_language(&owned, language))
        .await
        .context("music text embedding blocking task panicked")?
}

// ---------------------------------------------------------------------------
// Record structs (DB rows)
// ---------------------------------------------------------------------------

pub struct SongRecord {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: Option<String>,
    pub cover_image: Option<String>,
    pub duration_ms: u64,
    pub format: String,
    pub bitrate: u64,
    pub lyrics_lrc: Option<String>,
    pub lyrics_translation: Option<String>,
    pub audio_data: Vec<u8>,
    pub source: String,
    pub source_id: Option<String>,
    pub tags: String,
    pub searchable_text: String,
    pub vector_en: Option<Vec<f32>>,
    pub vector_zh: Option<Vec<f32>>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct MusicPlayRecord {
    pub id: String,
    pub song_id: String,
    pub played_at: i64,
    pub day_bucket: String,
    pub client_fingerprint: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct MusicCommentRecord {
    pub id: String,
    pub song_id: String,
    pub nickname: String,
    pub comment_text: String,
    pub client_fingerprint: String,
    pub client_ip: Option<String>,
    pub ip_region: Option<String>,
    pub created_at: i64,
}

// ---------------------------------------------------------------------------
// Shared response types (Serialize + Deserialize for frontend/backend)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongListItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_image: Option<String>,
    pub duration_ms: u64,
    pub format: String,
    pub tags: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongDetail {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_image: Option<String>,
    pub duration_ms: u64,
    pub format: String,
    pub bitrate: u64,
    pub tags: String,
    pub source: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongLyrics {
    pub song_id: String,
    pub lyrics_lrc: Option<String>,
    pub lyrics_translation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongSearchResult {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_image: Option<String>,
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtistInfo {
    pub name: String,
    pub song_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlbumInfo {
    pub name: String,
    pub artist: String,
    pub song_count: usize,
    pub cover_image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayTrackResponse {
    pub song_id: String,
    pub counted: bool,
    pub total_plays: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicCommentItem {
    pub id: String,
    pub song_id: String,
    pub nickname: String,
    pub comment_text: String,
    pub ip_region: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongListResponse {
    pub songs: Vec<SongListItem>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicCommentListResponse {
    pub comments: Vec<MusicCommentItem>,
    pub total: usize,
    pub song_id: String,
}

// ---------------------------------------------------------------------------
// Arrow schemas
// ---------------------------------------------------------------------------

fn songs_schema() -> Arc<Schema> {
    crate::storage::managed_schema(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("title", DataType::Utf8, false),
        Field::new("artist", DataType::Utf8, false),
        Field::new("album", DataType::Utf8, false),
        Field::new("album_id", DataType::Utf8, true),
        Field::new("cover_image", DataType::Utf8, true),
        Field::new("duration_ms", DataType::UInt64, false),
        Field::new("format", DataType::Utf8, false),
        Field::new("bitrate", DataType::UInt64, false),
        Field::new("lyrics_lrc", DataType::Utf8, true),
        Field::new("lyrics_translation", DataType::Utf8, true),
        lancedb::blob("audio_data", false),
        Field::new("source", DataType::Utf8, false),
        Field::new("source_id", DataType::Utf8, true),
        Field::new("tags", DataType::Utf8, false),
        Field::new("searchable_text", DataType::Utf8, false),
        Field::new(
            "vector_en",
            DataType::FixedSizeList(
                Arc::new(Field::new("item", DataType::Float32, false)),
                TEXT_VECTOR_DIM_EN as i32,
            ),
            true,
        ),
        Field::new(
            "vector_zh",
            DataType::FixedSizeList(
                Arc::new(Field::new("item", DataType::Float32, false)),
                TEXT_VECTOR_DIM_ZH as i32,
            ),
            true,
        ),
        Field::new("created_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
        Field::new("updated_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
    ]))
}

/// Schema for metadata-only updates (all columns except `audio_data`).
/// Used by partial upsert to avoid rewriting the large audio blob.
fn songs_metadata_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("title", DataType::Utf8, false),
        Field::new("artist", DataType::Utf8, false),
        Field::new("album", DataType::Utf8, false),
        Field::new("album_id", DataType::Utf8, true),
        Field::new("cover_image", DataType::Utf8, true),
        Field::new("duration_ms", DataType::UInt64, false),
        Field::new("format", DataType::Utf8, false),
        Field::new("bitrate", DataType::UInt64, false),
        Field::new("lyrics_lrc", DataType::Utf8, true),
        Field::new("lyrics_translation", DataType::Utf8, true),
        // audio_data intentionally omitted
        Field::new("source", DataType::Utf8, false),
        Field::new("source_id", DataType::Utf8, true),
        Field::new("tags", DataType::Utf8, false),
        Field::new("searchable_text", DataType::Utf8, false),
        Field::new(
            "vector_en",
            DataType::FixedSizeList(
                Arc::new(Field::new("item", DataType::Float32, false)),
                TEXT_VECTOR_DIM_EN as i32,
            ),
            true,
        ),
        Field::new(
            "vector_zh",
            DataType::FixedSizeList(
                Arc::new(Field::new("item", DataType::Float32, false)),
                TEXT_VECTOR_DIM_ZH as i32,
            ),
            true,
        ),
        Field::new("created_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
        Field::new("updated_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
    ]))
}

fn music_plays_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("song_id", DataType::Utf8, false),
        Field::new("played_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
        Field::new("day_bucket", DataType::Utf8, false),
        Field::new("client_fingerprint", DataType::Utf8, false),
        Field::new("created_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
        Field::new("updated_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
    ]))
}

fn music_comments_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Utf8, false),
        Field::new("song_id", DataType::Utf8, false),
        Field::new("nickname", DataType::Utf8, false),
        Field::new("comment_text", DataType::Utf8, false),
        Field::new("client_fingerprint", DataType::Utf8, false),
        Field::new("client_ip", DataType::Utf8, true),
        Field::new("ip_region", DataType::Utf8, true),
        Field::new("created_at", DataType::Timestamp(TimeUnit::Millisecond, None), false),
    ]))
}

// ---------------------------------------------------------------------------
// Table helpers (reuse comments_store pattern)
// ---------------------------------------------------------------------------


fn escape_literal(value: &str) -> String {
    value.replace('\'', "''")
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn append_optional_str(builder: &mut StringBuilder, value: &Option<String>) {
    match value {
        Some(v) => builder.append_value(v),
        None => builder.append_null(),
    }
}

// ---------------------------------------------------------------------------
// Batch builders
// ---------------------------------------------------------------------------

fn build_song_batch(record: &SongRecord) -> Result<RecordBatch> {
    let schema = songs_schema();
    let mut id = StringBuilder::new();
    let mut title = StringBuilder::new();
    let mut artist = StringBuilder::new();
    let mut album = StringBuilder::new();
    let mut album_id = StringBuilder::new();
    let mut cover_image = StringBuilder::new();
    let mut duration_ms = UInt64Builder::new();
    let mut format = StringBuilder::new();
    let mut bitrate = UInt64Builder::new();
    let mut lyrics_lrc = StringBuilder::new();
    let mut lyrics_translation = StringBuilder::new();
    let mut audio_data = LargeBinaryBuilder::with_capacity(1, record.audio_data.len());
    let mut source = StringBuilder::new();
    let mut source_id = StringBuilder::new();
    let mut tags = StringBuilder::new();
    let mut searchable_text = StringBuilder::new();
    let mut vector_en_builder =
        FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_EN as i32)
            .with_field(Field::new("item", DataType::Float32, false));
    let mut vector_zh_builder =
        FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_ZH as i32)
            .with_field(Field::new("item", DataType::Float32, false));
    let mut created_at = TimestampMillisecondBuilder::new();
    let mut updated_at = TimestampMillisecondBuilder::new();

    id.append_value(&record.id);
    title.append_value(&record.title);
    artist.append_value(&record.artist);
    album.append_value(&record.album);
    append_optional_str(&mut album_id, &record.album_id);
    append_optional_str(&mut cover_image, &record.cover_image);
    duration_ms.append_value(record.duration_ms);
    format.append_value(&record.format);
    bitrate.append_value(record.bitrate);
    append_optional_str(&mut lyrics_lrc, &record.lyrics_lrc);
    append_optional_str(&mut lyrics_translation, &record.lyrics_translation);
    audio_data.append_value(&record.audio_data);
    source.append_value(&record.source);
    append_optional_str(&mut source_id, &record.source_id);
    tags.append_value(&record.tags);
    searchable_text.append_value(&record.searchable_text);

    // vector_en
    match &record.vector_en {
        Some(v) if v.len() == TEXT_VECTOR_DIM_EN => {
            for val in v {
                vector_en_builder.values().append_value(*val);
            }
            vector_en_builder.append(true);
        },
        _ => {
            for _ in 0..TEXT_VECTOR_DIM_EN {
                vector_en_builder.values().append_value(0.0);
            }
            vector_en_builder.append(false);
        },
    }

    // vector_zh
    match &record.vector_zh {
        Some(v) if v.len() == TEXT_VECTOR_DIM_ZH => {
            for val in v {
                vector_zh_builder.values().append_value(*val);
            }
            vector_zh_builder.append(true);
        },
        _ => {
            for _ in 0..TEXT_VECTOR_DIM_ZH {
                vector_zh_builder.values().append_value(0.0);
            }
            vector_zh_builder.append(false);
        },
    }

    created_at.append_value(record.created_at);
    updated_at.append_value(record.updated_at);

    RecordBatch::try_new(schema, vec![
        Arc::new(id.finish()),
        Arc::new(title.finish()),
        Arc::new(artist.finish()),
        Arc::new(album.finish()),
        Arc::new(album_id.finish()),
        Arc::new(cover_image.finish()),
        Arc::new(duration_ms.finish()),
        Arc::new(format.finish()),
        Arc::new(bitrate.finish()),
        Arc::new(lyrics_lrc.finish()),
        Arc::new(lyrics_translation.finish()),
        crate::storage::blob_array(audio_data.finish())?,
        Arc::new(source.finish()),
        Arc::new(source_id.finish()),
        Arc::new(tags.finish()),
        Arc::new(searchable_text.finish()),
        Arc::new(vector_en_builder.finish()),
        Arc::new(vector_zh_builder.finish()),
        Arc::new(created_at.finish()),
        Arc::new(updated_at.finish()),
    ])
    .context("failed to build song batch")
}

/// Build a partial batch with all columns except `audio_data`.
/// Used for metadata-only updates so the large audio blob is not rewritten.
fn build_song_metadata_batch(record: &SongRecord) -> Result<RecordBatch> {
    let schema = songs_metadata_schema();
    let mut id = StringBuilder::new();
    let mut title = StringBuilder::new();
    let mut artist = StringBuilder::new();
    let mut album = StringBuilder::new();
    let mut album_id = StringBuilder::new();
    let mut cover_image = StringBuilder::new();
    let mut duration_ms = UInt64Builder::new();
    let mut format = StringBuilder::new();
    let mut bitrate = UInt64Builder::new();
    let mut lyrics_lrc = StringBuilder::new();
    let mut lyrics_translation = StringBuilder::new();
    let mut source = StringBuilder::new();
    let mut source_id = StringBuilder::new();
    let mut tags = StringBuilder::new();
    let mut searchable_text = StringBuilder::new();
    let mut vector_en_builder =
        FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_EN as i32)
            .with_field(Field::new("item", DataType::Float32, false));
    let mut vector_zh_builder =
        FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_ZH as i32)
            .with_field(Field::new("item", DataType::Float32, false));
    let mut created_at = TimestampMillisecondBuilder::new();
    let mut updated_at = TimestampMillisecondBuilder::new();

    id.append_value(&record.id);
    title.append_value(&record.title);
    artist.append_value(&record.artist);
    album.append_value(&record.album);
    append_optional_str(&mut album_id, &record.album_id);
    append_optional_str(&mut cover_image, &record.cover_image);
    duration_ms.append_value(record.duration_ms);
    format.append_value(&record.format);
    bitrate.append_value(record.bitrate);
    append_optional_str(&mut lyrics_lrc, &record.lyrics_lrc);
    append_optional_str(&mut lyrics_translation, &record.lyrics_translation);
    source.append_value(&record.source);
    append_optional_str(&mut source_id, &record.source_id);
    tags.append_value(&record.tags);
    searchable_text.append_value(&record.searchable_text);

    // vector_en
    match &record.vector_en {
        Some(v) if v.len() == TEXT_VECTOR_DIM_EN => {
            for val in v {
                vector_en_builder.values().append_value(*val);
            }
            vector_en_builder.append(true);
        },
        _ => {
            for _ in 0..TEXT_VECTOR_DIM_EN {
                vector_en_builder.values().append_value(0.0);
            }
            vector_en_builder.append(false);
        },
    }

    // vector_zh
    match &record.vector_zh {
        Some(v) if v.len() == TEXT_VECTOR_DIM_ZH => {
            for val in v {
                vector_zh_builder.values().append_value(*val);
            }
            vector_zh_builder.append(true);
        },
        _ => {
            for _ in 0..TEXT_VECTOR_DIM_ZH {
                vector_zh_builder.values().append_value(0.0);
            }
            vector_zh_builder.append(false);
        },
    }

    created_at.append_value(record.created_at);
    updated_at.append_value(record.updated_at);

    RecordBatch::try_new(schema, vec![
        Arc::new(id.finish()),
        Arc::new(title.finish()),
        Arc::new(artist.finish()),
        Arc::new(album.finish()),
        Arc::new(album_id.finish()),
        Arc::new(cover_image.finish()),
        Arc::new(duration_ms.finish()),
        Arc::new(format.finish()),
        Arc::new(bitrate.finish()),
        Arc::new(lyrics_lrc.finish()),
        Arc::new(lyrics_translation.finish()),
        Arc::new(source.finish()),
        Arc::new(source_id.finish()),
        Arc::new(tags.finish()),
        Arc::new(searchable_text.finish()),
        Arc::new(vector_en_builder.finish()),
        Arc::new(vector_zh_builder.finish()),
        Arc::new(created_at.finish()),
        Arc::new(updated_at.finish()),
    ])
    .context("failed to build song metadata batch")
}

fn build_music_play_batch(record: &MusicPlayRecord) -> Result<RecordBatch> {
    let schema = music_plays_schema();
    let mut id = StringBuilder::new();
    let mut song_id = StringBuilder::new();
    let mut played_at = TimestampMillisecondBuilder::new();
    let mut day_bucket = StringBuilder::new();
    let mut client_fingerprint = StringBuilder::new();
    let mut created_at = TimestampMillisecondBuilder::new();
    let mut updated_at = TimestampMillisecondBuilder::new();

    id.append_value(&record.id);
    song_id.append_value(&record.song_id);
    played_at.append_value(record.played_at);
    day_bucket.append_value(&record.day_bucket);
    client_fingerprint.append_value(&record.client_fingerprint);
    created_at.append_value(record.created_at);
    updated_at.append_value(record.updated_at);

    RecordBatch::try_new(schema, vec![
        Arc::new(id.finish()),
        Arc::new(song_id.finish()),
        Arc::new(played_at.finish()),
        Arc::new(day_bucket.finish()),
        Arc::new(client_fingerprint.finish()),
        Arc::new(created_at.finish()),
        Arc::new(updated_at.finish()),
    ])
    .context("failed to build music play batch")
}

fn build_music_comment_batch(record: &MusicCommentRecord) -> Result<RecordBatch> {
    let schema = music_comments_schema();
    let mut id = StringBuilder::new();
    let mut song_id = StringBuilder::new();
    let mut nickname = StringBuilder::new();
    let mut comment_text = StringBuilder::new();
    let mut client_fingerprint = StringBuilder::new();
    let mut client_ip = StringBuilder::new();
    let mut ip_region = StringBuilder::new();
    let mut created_at = TimestampMillisecondBuilder::new();

    id.append_value(&record.id);
    song_id.append_value(&record.song_id);
    nickname.append_value(&record.nickname);
    comment_text.append_value(&record.comment_text);
    client_fingerprint.append_value(&record.client_fingerprint);
    append_optional_str(&mut client_ip, &record.client_ip);
    append_optional_str(&mut ip_region, &record.ip_region);
    created_at.append_value(record.created_at);

    RecordBatch::try_new(schema, vec![
        Arc::new(id.finish()),
        Arc::new(song_id.finish()),
        Arc::new(nickname.finish()),
        Arc::new(comment_text.finish()),
        Arc::new(client_fingerprint.finish()),
        Arc::new(client_ip.finish()),
        Arc::new(ip_region.finish()),
        Arc::new(created_at.finish()),
    ])
    .context("failed to build music comment batch")
}

// ---------------------------------------------------------------------------
// Row extraction helpers
// ---------------------------------------------------------------------------

fn extract_string(batch: &RecordBatch, col: &str, row: usize) -> String {
    batch
        .column_by_name(col)
        .and_then(|c| c.as_any().downcast_ref::<StringArray>())
        .and_then(|a| if a.is_null(row) { None } else { Some(a.value(row).to_string()) })
        .unwrap_or_default()
}

fn extract_optional_string(batch: &RecordBatch, col: &str, row: usize) -> Option<String> {
    batch
        .column_by_name(col)
        .and_then(|c| c.as_any().downcast_ref::<StringArray>())
        .and_then(|a| if a.is_null(row) { None } else { Some(a.value(row).to_string()) })
}

fn extract_u64(batch: &RecordBatch, col: &str, row: usize) -> u64 {
    batch
        .column_by_name(col)
        .and_then(|c| c.as_any().downcast_ref::<UInt64Array>())
        .map(|a| a.value(row))
        .unwrap_or(0)
}

fn extract_ts_ms(batch: &RecordBatch, col: &str, row: usize) -> i64 {
    batch
        .column_by_name(col)
        .and_then(|c| c.as_any().downcast_ref::<TimestampMillisecondArray>())
        .map(|a| a.value(row))
        .unwrap_or(0)
}

fn row_to_song_list_item(batch: &RecordBatch, row: usize) -> SongListItem {
    SongListItem {
        id: extract_string(batch, "id", row),
        title: extract_string(batch, "title", row),
        artist: extract_string(batch, "artist", row),
        album: extract_string(batch, "album", row),
        cover_image: extract_optional_string(batch, "cover_image", row),
        duration_ms: extract_u64(batch, "duration_ms", row),
        format: extract_string(batch, "format", row),
        tags: extract_string(batch, "tags", row),
    }
}

fn row_to_song_detail(batch: &RecordBatch, row: usize) -> SongDetail {
    SongDetail {
        id: extract_string(batch, "id", row),
        title: extract_string(batch, "title", row),
        artist: extract_string(batch, "artist", row),
        album: extract_string(batch, "album", row),
        cover_image: extract_optional_string(batch, "cover_image", row),
        duration_ms: extract_u64(batch, "duration_ms", row),
        format: extract_string(batch, "format", row),
        bitrate: extract_u64(batch, "bitrate", row),
        tags: extract_string(batch, "tags", row),
        source: extract_string(batch, "source", row),
        created_at: extract_ts_ms(batch, "created_at", row),
    }
}

fn row_to_comment_item(batch: &RecordBatch, row: usize) -> MusicCommentItem {
    MusicCommentItem {
        id: extract_string(batch, "id", row),
        song_id: extract_string(batch, "song_id", row),
        nickname: extract_string(batch, "nickname", row),
        comment_text: extract_string(batch, "comment_text", row),
        ip_region: extract_optional_string(batch, "ip_region", row),
        created_at: extract_ts_ms(batch, "created_at", row),
    }
}

// ---------------------------------------------------------------------------
// MusicDataStore
// ---------------------------------------------------------------------------

pub struct MusicDataStore {
    db: Connection,
}

impl MusicDataStore {
    pub fn connection(&self) -> &Connection {
        &self.db
    }

    pub async fn connect(db_uri: &str) -> Result<Self> {
        let db = connect(db_uri)
            .execute()
            .await
            .context("failed to connect music LanceDB")?;
        let store = Self {
            db,
        };
        store.bootstrap_tables().await?;
        Ok(store)
    }

    async fn bootstrap_tables(&self) -> Result<()> {
        self.bootstrap_songs_table().await?;
        self.bootstrap_plays_table().await?;
        self.bootstrap_comments_table().await?;
        Ok(())
    }

    async fn bootstrap_songs_table(&self) -> Result<()> {
        let table = crate::storage::ensure_table(&self.db, SONGS_TABLE, songs_schema()).await?;

        // Auto-migrate: add missing vector columns to existing tables
        let schema = table.schema().await?;
        let mut missing_fields = Vec::new();
        if schema.field_with_name("vector_en").is_err() {
            missing_fields.push(Field::new(
                "vector_en",
                DataType::FixedSizeList(
                    Arc::new(Field::new("item", DataType::Float32, false)),
                    TEXT_VECTOR_DIM_EN as i32,
                ),
                true,
            ));
        }
        if schema.field_with_name("vector_zh").is_err() {
            missing_fields.push(Field::new(
                "vector_zh",
                DataType::FixedSizeList(
                    Arc::new(Field::new("item", DataType::Float32, false)),
                    TEXT_VECTOR_DIM_ZH as i32,
                ),
                true,
            ));
        }
        if !missing_fields.is_empty() {
            let names: Vec<&str> = missing_fields.iter().map(|f| f.name().as_str()).collect();
            tracing::info!("Auto-migrating songs table: adding vector columns {:?}", names);
            let new_schema = Arc::new(Schema::new(missing_fields));
            table
                .add_columns()
                .transform(NewColumnTransform::AllNulls(new_schema))
                .execute()
                .await
                .context("failed to add vector columns to songs table")?;
        }

        // Auto-ensure FTS index on searchable_text for full-text search
        let indices = table
            .list_indices()
            .await
            .context("failed to list song indexes")?;
        if !indices.iter().any(|idx| idx.columns == ["searchable_text"]) {
            tracing::info!("Creating FTS index on songs.searchable_text...");
            if let Err(err) = table
                .create_index(&["searchable_text"], Index::FTS(Default::default()))
                .execute()
                .await
            {
                tracing::warn!("Failed to auto-create FTS index on songs.searchable_text: {err}");
            } else {
                tracing::info!("FTS index on songs.searchable_text created successfully");
            }
        }
        // Auto-ensure BTree index on id for point lookups
        if !indices.iter().any(|idx| idx.columns == ["id"]) {
            tracing::info!("Creating BTree index on songs.id...");
            if let Err(err) = table
                .create_index(&["id"], Index::BTree(BTreeIndexBuilder::default()))
                .execute()
                .await
            {
                tracing::warn!("Failed to auto-create BTree index on songs.id: {err}");
            } else {
                tracing::info!("BTree index on songs.id created successfully");
            }
        }
        Ok(())
    }

    async fn bootstrap_plays_table(&self) -> Result<()> {
        crate::storage::ensure_table(&self.db, MUSIC_PLAYS_TABLE, music_plays_schema()).await?;
        Ok(())
    }

    async fn bootstrap_comments_table(&self) -> Result<()> {
        crate::storage::ensure_table(&self.db, MUSIC_COMMENTS_TABLE, music_comments_schema())
            .await?;
        Ok(())
    }

    async fn open_table(&self, table_name: &str) -> Result<Table> {
        self.db
            .open_table(table_name)
            .execute()
            .await
            .with_context(|| format!("failed to open music table {table_name}"))
    }

    async fn songs_table(&self) -> Result<Table> {
        self.open_table(SONGS_TABLE).await
    }

    async fn plays_table(&self) -> Result<Table> {
        self.open_table(MUSIC_PLAYS_TABLE).await
    }

    async fn comments_table(&self) -> Result<Table> {
        self.open_table(MUSIC_COMMENTS_TABLE).await
    }

    // -- Song CRUD --

    pub async fn upsert_song(&self, record: &SongRecord) -> Result<()> {
        let table = self.songs_table().await?;
        let escaped_id = escape_literal(&record.id);
        let existing_count = table
            .count_rows(Some(format!("id = '{escaped_id}'")))
            .await?;
        if existing_count == 0 {
            // New ID: write full row including audio_data.
            tracing::info!(
                song_id = %record.id,
                audio_len = record.audio_data.len(),
                "Inserting new song with audio blob v2"
            );
            let batch = build_song_batch(record)?;
            table
                .add(batch)
                .execute()
                .await
                .context("failed to add new song record")?;
            tracing::info!(song_id = %record.id, "New song inserted successfully");
        } else {
            // Existing song: partial update — metadata only, skip audio_data
            // to avoid copy-on-write bloat of the large audio blob.
            tracing::info!(
                song_id = %record.id,
                "Updating existing song metadata (audio_data unchanged)"
            );
            let batch = build_song_metadata_batch(record)?;
            crate::storage::update_metadata(&table, batch)
                .await
                .context("failed to upsert song metadata")?;
            tracing::info!(song_id = %record.id, "Song metadata updated successfully");
        }
        Ok(())
    }

    pub async fn song_exists(&self, id: &str) -> Result<bool> {
        let table = self.songs_table().await?;
        let escaped = escape_literal(id);
        let count = table
            .count_rows(Some(format!("id = '{escaped}'")))
            .await
            .context("failed to check song existence")?;
        Ok(count > 0)
    }

    pub async fn get_song(&self, id: &str) -> Result<Option<SongDetail>> {
        let table = self.songs_table().await?;
        let escaped = escape_literal(id);
        let cols = &[
            "id",
            "title",
            "artist",
            "album",
            "cover_image",
            "duration_ms",
            "format",
            "bitrate",
            "tags",
            "source",
            "created_at",
        ];
        let batches = table
            .query()
            .only_if(format!("id = '{escaped}'"))
            .limit(1)
            .select(Select::columns(cols))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;
        for batch in &batch_list {
            if batch.num_rows() > 0 {
                return Ok(Some(row_to_song_detail(batch, 0)));
            }
        }
        Ok(None)
    }

    /// Return a seekable payload tied to the row selected by the metadata
    /// query.
    pub async fn open_song_audio(
        &self,
        id: &str,
    ) -> Result<Option<(lancedb::blob::BlobFile, String)>> {
        let table = self.songs_table().await?.checkout_current().await?;
        let Some((batch, row_id)) =
            crate::storage::lookup_blob_row(&table, format!("id = '{}'", escape_literal(id)), &[
                "format",
            ])
            .await?
        else {
            return Ok(None);
        };
        let file = crate::storage::open_blob(&table, "audio_data", row_id).await?;
        if file.size() == 0 {
            return Ok(None);
        }
        Ok(Some((file, extract_string(&batch, "format", 0))))
    }

    pub async fn get_song_audio(&self, id: &str) -> Result<Option<(bytes::Bytes, String)>> {
        let Some((file, format)) = self.open_song_audio(id).await? else {
            return Ok(None);
        };
        Ok(Some((file.read().await?, format)))
    }

    pub async fn get_song_lyrics(&self, id: &str) -> Result<Option<SongLyrics>> {
        let table = self.songs_table().await?;
        let escaped = escape_literal(id);
        let batches = table
            .query()
            .only_if(format!("id = '{escaped}'"))
            .limit(1)
            .select(Select::columns(&["lyrics_lrc", "lyrics_translation"]))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;
        for batch in &batch_list {
            if batch.num_rows() > 0 {
                return Ok(Some(SongLyrics {
                    song_id: id.to_string(),
                    lyrics_lrc: extract_optional_string(batch, "lyrics_lrc", 0),
                    lyrics_translation: extract_optional_string(batch, "lyrics_translation", 0),
                }));
            }
        }
        Ok(None)
    }

    pub async fn list_songs(
        &self,
        limit: usize,
        offset: usize,
        artist: Option<&str>,
        album: Option<&str>,
        sort_by: Option<&str>,
    ) -> Result<SongListResponse> {
        let table = self.songs_table().await?;
        let cols = &[
            "id",
            "title",
            "artist",
            "album",
            "cover_image",
            "duration_ms",
            "format",
            "tags",
            "created_at",
        ];

        let mut filters = Vec::new();
        if let Some(a) = artist {
            filters.push(format!("artist = '{}'", escape_literal(a)));
        }
        if let Some(a) = album {
            filters.push(format!("album = '{}'", escape_literal(a)));
        }
        let filter_expr = if filters.is_empty() { None } else { Some(filters.join(" AND ")) };

        let total = table
            .count_rows(filter_expr.clone())
            .await
            .context("failed to count songs")? as usize;

        let effective_limit = limit.clamp(1, 100);
        let mut query = table.query();
        if let Some(f) = &filter_expr {
            query = query.only_if(f.clone());
        }
        let batches = query
            .select(Select::columns(cols))
            .limit(effective_limit + 1)
            .offset(offset)
            .execute()
            .await?;

        let batch_list = batches.try_collect::<Vec<_>>().await?;
        let mut songs = Vec::new();
        for batch in &batch_list {
            for row in 0..batch.num_rows() {
                songs.push(row_to_song_list_item(batch, row));
            }
        }

        let has_more = songs.len() > effective_limit;
        if has_more {
            songs.truncate(effective_limit);
        }

        // Sort client-side (LanceDB doesn't support ORDER BY directly)
        match sort_by {
            Some("popular") => {}, // would need play counts; skip for now
            Some("random") => {
                use rand::seq::SliceRandom;
                songs.shuffle(&mut rand::thread_rng());
            },
            _ => songs.reverse(), // latest first (default insert order)
        }

        Ok(SongListResponse {
            songs,
            total,
            offset,
            limit: effective_limit,
            has_more,
        })
    }

    pub async fn list_random_recommendations(
        &self,
        limit: usize,
        exclude_ids: &[String],
    ) -> Result<Vec<SongListItem>> {
        let table = self.songs_table().await?;
        let cols =
            &["id", "title", "artist", "album", "cover_image", "duration_ms", "format", "tags"];
        let effective_limit = limit.clamp(1, 50);
        let excluded: HashSet<String> = exclude_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .map(|id| id.to_string())
            .collect();

        let batches = table
            .query()
            .select(Select::columns(cols))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;
        let mut songs = Vec::new();
        for batch in &batch_list {
            for row in 0..batch.num_rows() {
                let item = row_to_song_list_item(batch, row);
                if excluded.contains(&item.id) {
                    continue;
                }
                songs.push(item);
            }
        }

        use rand::seq::SliceRandom;
        songs.shuffle(&mut rand::thread_rng());
        if songs.len() > effective_limit {
            songs.truncate(effective_limit);
        }
        Ok(songs)
    }

    pub async fn resolve_next_random_song(
        &self,
        exclude_ids: &[String],
    ) -> Result<Option<SongDetail>> {
        let table = self.songs_table().await?;
        let cols = &[
            "id",
            "title",
            "artist",
            "album",
            "cover_image",
            "duration_ms",
            "format",
            "bitrate",
            "tags",
            "source",
            "created_at",
        ];
        let excluded: HashSet<String> = exclude_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .map(|id| id.to_string())
            .collect();

        let batches = table
            .query()
            .select(Select::columns(cols))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;
        let mut songs = Vec::new();
        for batch in &batch_list {
            for row in 0..batch.num_rows() {
                let item = row_to_song_detail(batch, row);
                if excluded.contains(&item.id) {
                    continue;
                }
                songs.push(item);
            }
        }
        if songs.is_empty() {
            return Ok(None);
        }

        use rand::seq::SliceRandom;
        songs.shuffle(&mut rand::thread_rng());
        Ok(songs.into_iter().next())
    }

    pub async fn resolve_next_semantic_song(
        &self,
        current_song_id: &str,
        exclude_ids: &[String],
        top_k: usize,
    ) -> Result<Option<SongDetail>> {
        let table = self.songs_table().await?;
        let escaped = escape_literal(current_song_id);
        let batches = table
            .query()
            .only_if(format!("id = '{escaped}'"))
            .limit(1)
            .select(Select::columns(&["title", "artist", "album", "tags", "searchable_text"]))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;

        let mut query_text = String::new();
        for batch in &batch_list {
            if batch.num_rows() == 0 {
                continue;
            }
            let searchable = extract_string(batch, "searchable_text", 0);
            if !searchable.trim().is_empty() {
                query_text = searchable;
            } else {
                query_text = format!(
                    "{} {} {} {}",
                    extract_string(batch, "title", 0),
                    extract_string(batch, "artist", 0),
                    extract_string(batch, "album", 0),
                    extract_string(batch, "tags", 0)
                );
            }
            break;
        }

        if query_text.trim().is_empty() {
            return Ok(None);
        }

        let mut excluded: HashSet<String> = exclude_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .map(|id| id.to_string())
            .collect();
        excluded.insert(current_song_id.to_string());

        let effective_top_k = top_k.clamp(1, 20);
        let candidates = self
            .search_songs_hybrid(&query_text, effective_top_k, None, None, None)
            .await?;

        for candidate in candidates {
            if excluded.contains(&candidate.id) {
                continue;
            }
            if let Some(song) = self.get_song(&candidate.id).await? {
                return Ok(Some(song));
            }
        }
        Ok(None)
    }

    pub async fn search_songs_fts(
        &self,
        query_text: &str,
        limit: usize,
    ) -> Result<Vec<SongSearchResult>> {
        let table = self.songs_table().await?;
        let cols = &["id", "title", "artist", "album", "cover_image"];
        let effective_limit = limit.clamp(1, 50);

        let fts_query = lancedb::index::scalar::FullTextSearchQuery::new(query_text.to_string());
        // Keyword hits use a constant public score. Request only the projected
        // fields while retaining Lance's ranking of the matches.
        let mut query = table
            .query()
            .full_text_search(fts_query)
            .select(Select::columns(cols))
            .limit(effective_limit);
        query.mut_query().disable_scoring_autoprojection = true;
        let mut batches = query.execute().await?;
        let mut results = Vec::new();
        while let Some(batch) = batches.try_next().await? {
            for row in 0..batch.num_rows() {
                results.push(SongSearchResult {
                    id: extract_string(&batch, "id", row),
                    title: extract_string(&batch, "title", row),
                    artist: extract_string(&batch, "artist", row),
                    album: extract_string(&batch, "album", row),
                    cover_image: extract_optional_string(&batch, "cover_image", row),
                    score: 1.0,
                });
            }
        }
        Ok(results)
    }

    pub async fn search_songs_semantic(
        &self,
        query_text: &str,
        limit: usize,
        max_distance: Option<f32>,
    ) -> Result<Vec<SongSearchResult>> {
        let table = self.songs_table().await?;
        let effective_limit = limit.clamp(1, 50);

        let lang = detect_language(query_text);
        let (primary_col, fallback_col) = match lang {
            TextEmbeddingLanguage::Chinese => ("vector_zh", "vector_en"),
            TextEmbeddingLanguage::English => ("vector_en", "vector_zh"),
        };

        let vector = embed_text_with_language_async(query_text, lang)
            .await
            .with_context(|| format!("failed to embed semantic music query with {:?}", lang))?;

        let results = Self::run_vector_search(
            &table,
            &vector,
            primary_col,
            effective_limit,
            max_distance,
            None,
        )
        .await?;

        if !results.is_empty() {
            return Ok(results);
        }

        // Fallback to the other language column
        let fallback_lang = match lang {
            TextEmbeddingLanguage::Chinese => TextEmbeddingLanguage::English,
            TextEmbeddingLanguage::English => TextEmbeddingLanguage::Chinese,
        };
        let fallback_vector = embed_text_with_language_async(query_text, fallback_lang)
            .await
            .with_context(|| {
                format!("failed to embed semantic music fallback query with {:?}", fallback_lang)
            })?;
        Self::run_vector_search(
            &table,
            &fallback_vector,
            fallback_col,
            effective_limit,
            max_distance,
            None,
        )
        .await
    }

    async fn run_vector_search(
        table: &Table,
        vector: &[f32],
        column: &str,
        limit: usize,
        max_distance: Option<f32>,
        exclude_id: Option<&str>,
    ) -> Result<Vec<SongSearchResult>> {
        let mut filter = format!("{column} IS NOT NULL");
        if let Some(id) = exclude_id {
            filter.push_str(&format!(" AND id != '{}'", escape_literal(id)));
        }
        let mut query = table
            .query()
            .nearest_to(vector)?
            .column(column)
            .only_if(filter)
            .select(Select::columns(&[
                "id",
                "title",
                "artist",
                "album",
                "cover_image",
                "_distance",
            ]))
            .limit(limit);
        if let Some(dist) = max_distance {
            query = query.distance_range(None, Some(dist));
        }

        let mut batches = query.execute().await?;
        let mut results = Vec::new();
        while let Some(batch) = batches.try_next().await? {
            let distances = batch
                .column_by_name("_distance")
                .and_then(|c| c.as_any().downcast_ref::<arrow_array::Float32Array>())
                .context("missing song search distance")?;
            for (row, distance) in distances.iter().enumerate() {
                let distance = distance.context("null song search distance")?;
                results.push(SongSearchResult {
                    id: extract_string(&batch, "id", row),
                    title: extract_string(&batch, "title", row),
                    artist: extract_string(&batch, "artist", row),
                    album: extract_string(&batch, "album", row),
                    cover_image: extract_optional_string(&batch, "cover_image", row),
                    score: 1.0 / (1.0 + distance),
                });
            }
        }
        Ok(results)
    }

    pub async fn search_songs_hybrid(
        &self,
        query_text: &str,
        limit: usize,
        rrf_k: Option<f32>,
        vector_limit: Option<usize>,
        fts_limit: Option<usize>,
    ) -> Result<Vec<SongSearchResult>> {
        let effective_limit = limit.clamp(1, 50);
        let vec_limit = vector_limit.unwrap_or(effective_limit * 2);
        let lex_limit = fts_limit.unwrap_or(effective_limit * 2);

        // Run FTS and vector search in parallel
        let fts_fut = self.search_songs_fts(query_text, lex_limit);
        let vec_fut = self.search_songs_semantic(query_text, vec_limit, None);
        let (fts_res, vec_res) = futures::join!(fts_fut, vec_fut);

        let fts_rows = fts_res.unwrap_or_default();
        let vec_rows = vec_res.unwrap_or_default();

        let k = rrf_k.unwrap_or(60.0);
        let mut fused = fuse_song_rrf(vec_rows, fts_rows, k);
        fused.truncate(effective_limit);
        Ok(fused)
    }

    // -- Related songs (vector similarity) --

    async fn fetch_song_vector(
        &self,
        table: &Table,
        id: &str,
    ) -> Result<Option<(Vec<f32>, &'static str)>> {
        let filter = format!("id = '{}'", escape_literal(id));
        let batches = table
            .query()
            .only_if(filter)
            .limit(1)
            .select(Select::columns(&["vector_en", "vector_zh"]))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;

        if let Some(vector) = Self::extract_fsl_vector(&batch_list, "vector_en") {
            return Ok(Some((vector, "vector_en")));
        }
        if let Some(vector) = Self::extract_fsl_vector(&batch_list, "vector_zh") {
            return Ok(Some((vector, "vector_zh")));
        }
        Ok(None)
    }

    fn extract_fsl_vector(batches: &[RecordBatch], column: &str) -> Option<Vec<f32>> {
        for batch in batches {
            if batch.num_rows() == 0 {
                continue;
            }
            let arr = batch.schema().index_of(column).ok().and_then(|idx| {
                batch
                    .column(idx)
                    .as_any()
                    .downcast_ref::<FixedSizeListArray>()
            })?;
            if arr.is_null(0) {
                return None;
            }
            let values = arr.value(0);
            let float_arr = values
                .as_any()
                .downcast_ref::<arrow_array::Float32Array>()?;
            return Some(float_arr.values().to_vec());
        }
        None
    }

    pub async fn related_songs(
        &self,
        song_id: &str,
        limit: usize,
    ) -> Result<Vec<SongSearchResult>> {
        let table = self.songs_table().await?.checkout_current().await?;
        let Some((vector, col)) = self.fetch_song_vector(&table, song_id).await? else {
            return Ok(vec![]);
        };
        Self::run_vector_search(&table, &vector, col, limit.clamp(1, 20), None, Some(song_id)).await
    }

    // -- Aggregation --

    pub async fn list_artists(&self) -> Result<Vec<ArtistInfo>> {
        let table = self.songs_table().await?;
        let batches = table
            .query()
            .select(Select::columns(&["artist"]))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;
        let mut counts: HashMap<String, usize> = HashMap::new();
        for batch in &batch_list {
            if let Some(col) = batch.column_by_name("artist") {
                if let Some(arr) = col.as_any().downcast_ref::<StringArray>() {
                    for i in 0..arr.len() {
                        if !arr.is_null(i) {
                            *counts.entry(arr.value(i).to_string()).or_default() += 1;
                        }
                    }
                }
            }
        }
        let mut artists: Vec<ArtistInfo> = counts
            .into_iter()
            .map(|(name, song_count)| ArtistInfo {
                name,
                song_count,
            })
            .collect();
        artists.sort_by_key(|a| std::cmp::Reverse(a.song_count));
        Ok(artists)
    }

    pub async fn list_albums(&self) -> Result<Vec<AlbumInfo>> {
        let table = self.songs_table().await?;
        let batches = table
            .query()
            .select(Select::columns(&["album", "artist", "cover_image"]))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;
        let mut album_map: HashMap<String, (String, usize, Option<String>)> = HashMap::new();
        for batch in &batch_list {
            for row in 0..batch.num_rows() {
                let album = extract_string(batch, "album", row);
                let artist = extract_string(batch, "artist", row);
                let cover = extract_optional_string(batch, "cover_image", row);
                let entry = album_map.entry(album).or_insert_with(|| (artist, 0, cover));
                entry.1 += 1;
            }
        }
        let mut albums: Vec<AlbumInfo> = album_map
            .into_iter()
            .map(|(name, (artist, song_count, cover_image))| AlbumInfo {
                name,
                artist,
                song_count,
                cover_image,
            })
            .collect();
        albums.sort_by_key(|a| std::cmp::Reverse(a.song_count));
        Ok(albums)
    }

    // -- Play tracking --

    pub async fn track_play(
        &self,
        song_id: &str,
        fingerprint: &str,
        dedupe_window_seconds: u64,
    ) -> Result<PlayTrackResponse> {
        let table = self.plays_table().await?;
        let now = now_ms();
        let dedupe_window_ms = (dedupe_window_seconds.max(1) as i64) * 1_000;
        let dedupe_bucket = now / dedupe_window_ms;
        let record_id = format!("{song_id}:{fingerprint}:{dedupe_bucket}");
        let escaped_id = escape_literal(&record_id);
        let escaped_song_id = escape_literal(song_id);

        let counted = table
            .count_rows(Some(format!("id = '{escaped_id}'")))
            .await
            .context("failed to check play dedupe key")?
            == 0;

        let tz = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8 offset is valid");
        let now_local = Utc::now().with_timezone(&tz);
        let day_bucket = now_local.format("%Y-%m-%d").to_string();

        let record = MusicPlayRecord {
            id: record_id,
            song_id: song_id.to_string(),
            played_at: now,
            day_bucket,
            client_fingerprint: fingerprint.to_string(),
            created_at: now,
            updated_at: now,
        };
        let batch = build_music_play_batch(&record)?;
        let mut merge = table.merge_insert(&["id"]);
        merge.when_matched_update_all(None);
        merge.when_not_matched_insert_all();
        merge
            .execute(batch)
            .await
            .context("failed to upsert music play")?;

        let total_plays = table
            .count_rows(Some(format!("song_id = '{escaped_song_id}'")))
            .await
            .context("failed to count total plays")? as u64;

        Ok(PlayTrackResponse {
            song_id: song_id.to_string(),
            counted,
            total_plays,
        })
    }

    // -- Comments --

    pub async fn submit_comment(&self, record: MusicCommentRecord) -> Result<MusicCommentItem> {
        let table = self.comments_table().await?;
        let item = MusicCommentItem {
            id: record.id.clone(),
            song_id: record.song_id.clone(),
            nickname: record.nickname.clone(),
            comment_text: record.comment_text.clone(),
            ip_region: record.ip_region.clone(),
            created_at: record.created_at,
        };
        let batch = build_music_comment_batch(&record)?;
        let mut merge = table.merge_insert(&["id"]);
        merge.when_matched_update_all(None);
        merge.when_not_matched_insert_all();
        merge
            .execute(batch)
            .await
            .context("failed to insert music comment")?;
        Ok(item)
    }

    pub async fn list_comments(
        &self,
        song_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<MusicCommentListResponse> {
        let table = self.comments_table().await?;
        let escaped = escape_literal(song_id);
        let filter = format!("song_id = '{escaped}'");

        let total = table
            .count_rows(Some(filter.clone()))
            .await
            .context("failed to count music comments")? as usize;

        let effective_limit = limit.clamp(1, 100);
        let batches = table
            .query()
            .only_if(filter)
            .limit(effective_limit)
            .offset(offset)
            .execute()
            .await?;

        let batch_list = batches.try_collect::<Vec<_>>().await?;
        let mut comments = Vec::new();
        for batch in &batch_list {
            for row in 0..batch.num_rows() {
                comments.push(row_to_comment_item(batch, row));
            }
        }
        // newest first
        comments.sort_by_key(|a| std::cmp::Reverse(a.created_at));

        Ok(MusicCommentListResponse {
            comments,
            total,
            song_id: song_id.to_string(),
        })
    }

    // -- Vector backfill --

    /// Backfill vector embeddings for all songs that have NULL vector_en.
    /// Returns the number of songs updated.
    pub async fn backfill_song_vectors(&self) -> Result<usize> {
        let table = self.songs_table().await?;

        // Read songs missing vectors
        let batches = table
            .query()
            .only_if("vector_en IS NULL")
            .select(Select::columns(&["id", "searchable_text"]))
            .execute()
            .await?;
        let batch_list = batches.try_collect::<Vec<_>>().await?;

        let mut ids = Vec::new();
        let mut texts = Vec::new();
        for batch in &batch_list {
            for row in 0..batch.num_rows() {
                ids.push(extract_string(batch, "id", row));
                texts.push(extract_string(batch, "searchable_text", row));
            }
        }

        if ids.is_empty() {
            return Ok(0);
        }

        let total = ids.len();
        tracing::info!("Backfilling vectors for {total} songs...");

        // Build partial batch: id + vector_en + vector_zh
        let partial_schema = Arc::new(Schema::new(vec![
            Field::new("id", DataType::Utf8, false),
            Field::new(
                "vector_en",
                DataType::FixedSizeList(
                    Arc::new(Field::new("item", DataType::Float32, false)),
                    TEXT_VECTOR_DIM_EN as i32,
                ),
                true,
            ),
            Field::new(
                "vector_zh",
                DataType::FixedSizeList(
                    Arc::new(Field::new("item", DataType::Float32, false)),
                    TEXT_VECTOR_DIM_ZH as i32,
                ),
                true,
            ),
        ]));

        let mut id_builder = StringBuilder::new();
        let mut vec_en_builder =
            FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_EN as i32)
                .with_field(Field::new("item", DataType::Float32, false));
        let mut vec_zh_builder =
            FixedSizeListBuilder::new(Float32Builder::new(), TEXT_VECTOR_DIM_ZH as i32)
                .with_field(Field::new("item", DataType::Float32, false));

        for (i, text) in texts.iter().enumerate() {
            id_builder.append_value(&ids[i]);

            let lang = detect_language(text);
            let primary_vector = embed_text_with_language_async(text, lang).await;

            match lang {
                TextEmbeddingLanguage::Chinese => {
                    let en_vector =
                        match embed_text_with_language_async(text, TextEmbeddingLanguage::English)
                            .await
                        {
                            Ok(vector) => Some(vector),
                            Err(err) => {
                                tracing::warn!(
                                    "song vector backfill English embedding failed for id `{}`; \
                                     leaving vector_en NULL: {}",
                                    ids[i],
                                    err
                                );
                                None
                            },
                        };
                    let zh_vector = match primary_vector {
                        Ok(vector) => Some(vector),
                        Err(err) => {
                            tracing::warn!(
                                "song vector backfill Chinese embedding failed for id `{}`; \
                                 leaving vector_zh NULL: {}",
                                ids[i],
                                err
                            );
                            None
                        },
                    };

                    match en_vector {
                        Some(vector) => {
                            let en_vals = vec_en_builder.values();
                            for value in &vector {
                                en_vals.append_value(*value);
                            }
                            vec_en_builder.append(true);
                        },
                        None => {
                            let en_vals = vec_en_builder.values();
                            for _ in 0..TEXT_VECTOR_DIM_EN {
                                en_vals.append_value(0.0);
                            }
                            vec_en_builder.append(false);
                        },
                    }

                    match zh_vector {
                        Some(vector) => {
                            let zh_vals = vec_zh_builder.values();
                            for value in &vector {
                                zh_vals.append_value(*value);
                            }
                            vec_zh_builder.append(true);
                        },
                        None => {
                            let zh_vals = vec_zh_builder.values();
                            for _ in 0..TEXT_VECTOR_DIM_ZH {
                                zh_vals.append_value(0.0);
                            }
                            vec_zh_builder.append(false);
                        },
                    }
                },
                TextEmbeddingLanguage::English => match primary_vector {
                    Ok(vector) => {
                        let en_vals = vec_en_builder.values();
                        for value in &vector {
                            en_vals.append_value(*value);
                        }
                        vec_en_builder.append(true);

                        let zh_vals = vec_zh_builder.values();
                        for _ in 0..TEXT_VECTOR_DIM_ZH {
                            zh_vals.append_value(0.0);
                        }
                        vec_zh_builder.append(false);
                    },
                    Err(err) => {
                        tracing::warn!(
                            "song vector backfill embedding failed for id `{}`; leaving vectors \
                             NULL: {}",
                            ids[i],
                            err
                        );

                        let en_vals = vec_en_builder.values();
                        for _ in 0..TEXT_VECTOR_DIM_EN {
                            en_vals.append_value(0.0);
                        }
                        vec_en_builder.append(false);

                        let zh_vals = vec_zh_builder.values();
                        for _ in 0..TEXT_VECTOR_DIM_ZH {
                            zh_vals.append_value(0.0);
                        }
                        vec_zh_builder.append(false);
                    },
                },
            }

            if (i + 1) % 10 == 0 || i + 1 == total {
                tracing::info!("  embedded {}/{total}", i + 1);
            }
        }

        let batch = RecordBatch::try_new(partial_schema.clone(), vec![
            Arc::new(id_builder.finish()),
            Arc::new(vec_en_builder.finish()),
            Arc::new(vec_zh_builder.finish()),
        ])
        .context("failed to build vector backfill batch")?;

        crate::storage::update_metadata(&table, batch)
            .await
            .context("failed to merge vector backfill batch")?;

        tracing::info!("Backfilled vectors for {total} songs");
        Ok(total)
    }
}

// ---------------------------------------------------------------------------
// RRF fusion for hybrid search
// ---------------------------------------------------------------------------

fn fuse_song_rrf(
    vector_rows: Vec<SongSearchResult>,
    fts_rows: Vec<SongSearchResult>,
    rrf_k: f32,
) -> Vec<SongSearchResult> {
    struct Accum {
        score: f32,
        best_rank: usize,
        row: SongSearchResult,
    }

    let rrf_score = |rank: usize| -> f32 { 1.0 / (rrf_k + rank as f32 + 1.0) };

    let mut fused: HashMap<String, Accum> = HashMap::new();

    for (rank, row) in vector_rows.into_iter().enumerate() {
        let boost = rrf_score(rank);
        let entry = fused.entry(row.id.clone()).or_insert_with(|| Accum {
            score: 0.0,
            best_rank: rank,
            row: row.clone(),
        });
        entry.score += boost;
        if rank < entry.best_rank {
            entry.best_rank = rank;
            entry.row = row;
        }
    }

    for (rank, row) in fts_rows.into_iter().enumerate() {
        let boost = rrf_score(rank);
        let entry = fused.entry(row.id.clone()).or_insert_with(|| Accum {
            score: 0.0,
            best_rank: rank,
            row: row.clone(),
        });
        entry.score += boost;
        if rank < entry.best_rank {
            entry.best_rank = rank;
            entry.row = row;
        }
    }

    let mut results: Vec<_> = fused.into_values().collect();
    results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.best_rank.cmp(&b.best_rank))
    });

    results
        .into_iter()
        .map(|a| {
            let mut row = a.row;
            row.score = a.score;
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use anyhow::Context;
    use static_flow_table_maintenance::optimize::{
        compact_table, prune_table_versions, CompactAction,
    };
    use tokio::{
        sync::Barrier,
        task::JoinSet,
        time::{sleep, timeout},
    };

    use super::{MusicDataStore, SongRecord};

    const TEST_SONG_COUNT: usize = 10;
    const TEST_AUDIO_BYTES: usize = 4 * 1024 * 1024 + 64 * 1024;
    const TEST_READER_TASKS: usize = 3;
    const TEST_READER_PASSES: usize = 3;
    const TEST_READ_TIMEOUT: Duration = Duration::from_secs(30);
    const TEST_COMPACT_TIMEOUT: Duration = Duration::from_secs(180);

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn song_audio_reads_complete_during_concurrent_compaction() {
        let dir = temp_music_db_dir("music-concurrent-compaction");
        fs::create_dir_all(&dir).expect("create temp db dir");
        let db_uri = dir.to_string_lossy().to_string();

        let seed_store = MusicDataStore::connect(&db_uri)
            .await
            .expect("connect seed music db");
        seed_test_songs(&seed_store, TEST_SONG_COUNT, TEST_AUDIO_BYTES)
            .await
            .expect("seed test songs");

        let fragment_count_before = seed_store
            .songs_table()
            .await
            .expect("open songs table before compaction")
            .dataset()
            .expect("songs dataset wrapper before compaction")
            .get()
            .await
            .expect("load songs dataset before compaction")
            .get_fragments()
            .len();
        assert!(
            fragment_count_before >= TEST_SONG_COUNT,
            "expected many fragments before compaction, got {fragment_count_before}"
        );
        drop(seed_store);

        let barrier = Arc::new(Barrier::new(TEST_READER_TASKS + 1));
        let completed_reads = Arc::new(AtomicUsize::new(0));
        let song_ids: Vec<String> = (0..TEST_SONG_COUNT).map(test_song_id).collect();

        let mut readers = JoinSet::new();
        for reader_idx in 0..TEST_READER_TASKS {
            let barrier = Arc::clone(&barrier);
            let completed_reads = Arc::clone(&completed_reads);
            let db_uri = db_uri.clone();
            let song_ids = song_ids.clone();
            readers.spawn(async move {
                let store = MusicDataStore::connect(&db_uri)
                    .await
                    .context("connect reader music db")?;
                barrier.wait().await;

                for pass in 0..TEST_READER_PASSES {
                    for offset in 0..song_ids.len() {
                        let song_idx = (reader_idx + pass + offset) % song_ids.len();
                        let song_id = &song_ids[song_idx];
                        let expected_byte = test_song_audio_byte(song_idx);

                        let audio = timeout(TEST_READ_TIMEOUT, store.get_song_audio(song_id))
                            .await
                            .with_context(|| {
                                format!(
                                    "get_song_audio timed out for `{song_id}` during pass {pass}"
                                )
                            })?
                            .with_context(|| format!("get_song_audio failed for `{song_id}`"))?;

                        let (data, format) = audio.with_context(|| {
                            format!("missing audio for `{song_id}` during concurrent compaction")
                        })?;
                        assert_eq!(format, "mp3", "unexpected format for `{song_id}`");
                        assert_eq!(
                            data.len(),
                            TEST_AUDIO_BYTES,
                            "unexpected audio size for `{song_id}`"
                        );
                        assert_eq!(
                            data.first().copied(),
                            Some(expected_byte),
                            "unexpected first byte for `{song_id}`"
                        );
                        assert_eq!(
                            data.last().copied(),
                            Some(expected_byte),
                            "unexpected last byte for `{song_id}`"
                        );
                        completed_reads.fetch_add(1, Ordering::AcqRel);
                        tokio::task::yield_now().await;
                    }
                }

                Ok::<(), anyhow::Error>(())
            });
        }

        let compaction_barrier = Arc::clone(&barrier);
        let compaction_db_uri = db_uri.clone();
        let compaction = tokio::spawn(async move {
            let store = MusicDataStore::connect(&compaction_db_uri)
                .await
                .context("connect compaction music db")?;
            let table = store
                .songs_table()
                .await
                .context("open songs table for compaction")?;
            compaction_barrier.wait().await;

            // Let readers enter `get_song_audio` first so the overlap window is
            // deterministic.
            sleep(Duration::from_millis(100)).await;

            timeout(TEST_COMPACT_TIMEOUT, async {
                let action = compact_table(&table)
                    .await
                    .map_err(anyhow::Error::msg)
                    .context("compact songs table")?;
                prune_table_versions(&table, 1, false, false)
                    .await
                    .map_err(anyhow::Error::msg)
                    .context("prune songs table versions")?;
                Ok::<CompactAction, anyhow::Error>(action)
            })
            .await
            .context("songs compaction timed out")?
        });

        let compact_action = compaction
            .await
            .expect("join compaction task")
            .expect("compaction succeeds");
        assert!(matches!(compact_action, CompactAction::CompactedMaintenance));

        while let Some(result) = readers.join_next().await {
            result.expect("join reader task").expect("reader succeeds");
        }

        assert!(
            completed_reads.load(Ordering::Acquire) >= TEST_READER_TASKS * song_ids.len(),
            "expected readers to complete enough concurrent reads"
        );

        let verify_store = MusicDataStore::connect(&db_uri)
            .await
            .expect("connect verification music db");
        let fragment_count_after = verify_store
            .songs_table()
            .await
            .expect("open songs table after compaction")
            .dataset()
            .expect("songs dataset wrapper after compaction")
            .get()
            .await
            .expect("load songs dataset after compaction")
            .get_fragments()
            .len();
        assert!(
            fragment_count_after < fragment_count_before,
            "expected compaction to reduce fragments: before={fragment_count_before}, \
             after={fragment_count_after}"
        );

        for idx in 0..TEST_SONG_COUNT {
            let song_id = test_song_id(idx);
            let expected_byte = test_song_audio_byte(idx);
            let (data, format) = verify_store
                .get_song_audio(&song_id)
                .await
                .expect("verify audio call succeeds")
                .expect("audio exists after compaction");
            assert_eq!(format, "mp3", "unexpected format for `{song_id}`");
            assert_eq!(
                data.len(),
                TEST_AUDIO_BYTES,
                "unexpected audio size after compaction for `{song_id}`"
            );
            assert_eq!(
                data.first().copied(),
                Some(expected_byte),
                "unexpected first byte after compaction for `{song_id}`"
            );
            assert_eq!(
                data.last().copied(),
                Some(expected_byte),
                "unexpected last byte after compaction for `{song_id}`"
            );
        }

        drop(verify_store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn managed_blob_v2_survives_metadata_update_and_range_reads() {
        let dir = temp_music_db_dir("music-blob-v2-naming");
        fs::create_dir_all(&dir).expect("create temp db dir");
        let db_uri = dir.to_string_lossy().to_string();

        let store = MusicDataStore::connect(&db_uri)
            .await
            .expect("connect music db");
        let audio_bytes = 128 * 1024;
        let record = SongRecord {
            id: "blob-v2-naming-song".to_string(),
            title: "Blob V2 Naming".to_string(),
            artist: "StaticFlow Test".to_string(),
            album: "Blob V2".to_string(),
            album_id: None,
            cover_image: None,
            duration_ms: 120_000,
            format: "flac".to_string(),
            bitrate: 999,
            lyrics_lrc: None,
            lyrics_translation: None,
            audio_data: vec![0x5a; audio_bytes],
            source: "test".to_string(),
            source_id: None,
            tags: "blob-v2,test".to_string(),
            searchable_text: "Blob V2 Naming".to_string(),
            vector_en: None,
            vector_zh: None,
            created_at: super::now_ms(),
            updated_at: super::now_ms(),
        };

        store
            .upsert_song(&record)
            .await
            .expect("insert blob v2 naming test song");

        let blobs = dir.join("songs.lance/_blobs");
        let before = collect_blob_file_names(&blobs).expect("collect managed objects");
        assert_eq!(before.len(), 1);
        let mut changed = record;
        changed.title = "updated".into();
        changed.audio_data.clear();
        store
            .upsert_song(&changed)
            .await
            .expect("metadata-only update");
        assert_eq!(before, collect_blob_file_names(&blobs).expect("managed objects"));
        assert_eq!(
            store
                .get_song(&changed.id)
                .await
                .expect("fetch updated song")
                .expect("song exists")
                .title,
            "updated"
        );
        let (file, _) = store
            .open_song_audio(&changed.id)
            .await
            .expect("open song")
            .expect("audio");
        assert_eq!(file.size(), audio_bytes as u64);
        assert_eq!(file.read_range(17..31).await.expect("range").as_ref(), &[0x5a; 14]);

        let (audio, format) = store
            .get_song_audio(&changed.id)
            .await
            .expect("get_song_audio succeeds")
            .expect("audio exists");
        assert_eq!(format, "flac");
        assert_eq!(audio.len(), audio_bytes);
        assert!(audio.iter().all(|byte| *byte == 0x5a));

        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn searches_project_scores_without_materializing_audio() -> anyhow::Result<()> {
        let dir = temp_music_db_dir("music-search-projection");
        fs::create_dir_all(&dir)?;
        let store = MusicDataStore::connect(&dir.to_string_lossy()).await?;
        for idx in 0..3 {
            let mut song = test_song_record(idx, 16);
            let mut vector = vec![0.0; super::TEXT_VECTOR_DIM_EN];
            vector[0] = idx as f32;
            song.vector_en = Some(vector);
            store.upsert_song(&song).await?;
        }
        let keywords = store.search_songs_fts("Concurrent", 3).await?;
        assert_eq!(keywords.len(), 3);
        assert!(keywords.iter().all(|song| song.score == 1.0));
        let related = store.related_songs(&test_song_id(0), 2).await?;
        assert_eq!(related.len(), 2);
        assert_eq!(related[0].id, test_song_id(1));
        assert_eq!(related[0].score, 0.5);
        assert!(related[1].score > 0.0 && related[1].score < related[0].score);
        drop(store);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    fn test_song_record(idx: usize, audio_bytes: usize) -> SongRecord {
        let now_ms = super::now_ms();
        let byte = test_song_audio_byte(idx);
        SongRecord {
            id: test_song_id(idx),
            title: format!("Concurrent Compact Song {idx}"),
            artist: "StaticFlow Test".to_string(),
            album: "Concurrent Compaction".to_string(),
            album_id: None,
            cover_image: None,
            duration_ms: 180_000,
            format: "mp3".to_string(),
            bitrate: 320,
            lyrics_lrc: None,
            lyrics_translation: None,
            audio_data: vec![byte; audio_bytes],
            source: "test".to_string(),
            source_id: None,
            tags: "test,compaction".to_string(),
            searchable_text: format!("Concurrent Compact Song {idx} StaticFlow Test"),
            vector_en: None,
            vector_zh: None,
            created_at: now_ms + idx as i64,
            updated_at: now_ms + idx as i64,
        }
    }

    async fn seed_test_songs(
        store: &MusicDataStore,
        count: usize,
        audio_bytes: usize,
    ) -> anyhow::Result<()> {
        for idx in 0..count {
            let record = test_song_record(idx, audio_bytes);
            store
                .upsert_song(&record)
                .await
                .with_context(|| format!("seed song `{}`", record.id))?;
        }
        Ok(())
    }

    fn test_song_id(idx: usize) -> String {
        format!("concurrent-compact-song-{idx:03}")
    }

    fn test_song_audio_byte(idx: usize) -> u8 {
        (idx as u8).wrapping_add(33)
    }

    fn temp_music_db_dir(test_name: &str) -> PathBuf {
        let base = std::env::var_os("STATICFLOW_TEST_DB_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        base.join(format!("{test_name}-{nanos}"))
    }

    fn collect_blob_file_names(dir: &Path) -> anyhow::Result<Vec<String>> {
        let mut names = Vec::new();
        collect_blob_file_names_recursive(dir, &mut names)?;
        Ok(names)
    }

    fn collect_blob_file_names_recursive(dir: &Path, out: &mut Vec<String>) -> anyhow::Result<()> {
        for entry in fs::read_dir(dir).with_context(|| format!("read dir {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                collect_blob_file_names_recursive(&path, out)?;
                continue;
            }
            if path.extension().and_then(|ext| ext.to_str()) == Some("blob") {
                out.push(
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .expect("blob file name is valid utf-8")
                        .to_string(),
                );
            }
        }
        Ok(())
    }
}
