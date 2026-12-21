//! Read-only endpoints. Never initialize an absent table or resolve a path
//! supplied by a client. The content connection is shared with articles.

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Json, Response},
};
use serde::Deserialize;
use static_flow_shared::video::{Video, VideoHit, VideoPage, VideoSearchMode};
use static_flow_store::video_store::{valid_id, Artwork, Edition, VideoStore};

use super::{internal_error, stream_media, AppState, ErrorResponse};

type ApiResult<T> = Result<T, (StatusCode, Json<ErrorResponse>)>;

fn error(status: StatusCode, message: &str) -> (StatusCode, Json<ErrorResponse>) {
    (
        status,
        Json(ErrorResponse {
            code: status.as_u16(),
            error: message.to_owned(),
        }),
    )
}

fn found<T>(value: Option<T>) -> ApiResult<T> {
    value.ok_or_else(|| error(StatusCode::NOT_FOUND, "Video or edition not found"))
}

fn check_id(id: &str) -> ApiResult<()> {
    if !valid_id(id) {
        return Err(error(StatusCode::BAD_REQUEST, "Invalid video ID"));
    }
    Ok(())
}

#[derive(Deserialize)]
pub(crate) struct Page {
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
}

#[derive(Deserialize)]
pub(crate) struct Search {
    q: String,
    #[serde(default)]
    mode: VideoSearchMode,
    limit: Option<usize>,
}

pub(crate) async fn list(
    State(state): State<AppState>,
    Query(page): Query<Page>,
) -> ApiResult<Json<VideoPage>> {
    VideoStore::new(state.store.connection())
        .list(page.offset, page.limit.unwrap_or(12))
        .await
        .map(Json)
        .map_err(|e| internal_error("Failed to list videos", e))
}

pub(crate) async fn search(
    State(state): State<AppState>,
    Query(query): Query<Search>,
) -> ApiResult<Json<Vec<VideoHit>>> {
    let text = query.q.trim();
    if text.is_empty() || text.chars().count() > 128 {
        return Err(error(StatusCode::BAD_REQUEST, "Expected 1 to 128 characters"));
    }
    VideoStore::new(state.store.connection())
        .search(text, query.mode, query.limit.unwrap_or(12))
        .await
        .map(Json)
        .map_err(|e| internal_error("Failed to search video scenes", e))
}

pub(crate) async fn detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Video>> {
    check_id(&id)?;
    let video = VideoStore::new(state.store.connection())
        .get(&id)
        .await
        .map_err(|e| internal_error("Failed to load video metadata", e))?;
    found(video).map(Json)
}

async fn image(state: &AppState, id: &str, kind: Artwork) -> ApiResult<Response> {
    check_id(id)?;
    let bytes = found(
        VideoStore::new(state.store.connection())
            .artwork(id, kind)
            .await
            .map_err(|e| internal_error("Failed to read video artwork", e))?,
    )?;
    Response::builder()
        .header(header::CONTENT_TYPE, "image/jpeg")
        .header(header::CONTENT_LENGTH, bytes.len())
        .header(header::CACHE_CONTROL, "public, max-age=86400")
        .body(Body::from(bytes))
        .map_err(|e| internal_error("Failed to build response", e))
}

pub(crate) async fn poster(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    image(&state, &id, Artwork::Poster).await
}

pub(crate) async fn storyboard(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    image(&state, &id, Artwork::Storyboard).await
}

async fn media(
    state: &AppState,
    id: &str,
    headers: &HeaderMap,
    edition: Edition,
) -> ApiResult<Response> {
    check_id(id)?;
    let (file, blob) = found(
        VideoStore::new(state.store.connection())
            .open(id, edition)
            .await
            .map_err(|e| internal_error("Failed to open video edition", e))?,
    )?;
    let (mime, attachment) = match edition {
        Edition::Playback => ("video/mp4", None),
        Edition::Archive => ("video/quicktime", Some(format!("{id}.mov"))),
    };
    stream_media(blob, headers, mime, Some(&format!("\"{}\"", file.sha256)), attachment.as_deref())
}

pub(crate) async fn stream(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    media(&state, &id, &headers, Edition::Playback).await
}

pub(crate) async fn archive(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    media(&state, &id, &headers, Edition::Archive).await
}
