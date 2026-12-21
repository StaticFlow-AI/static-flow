//! Portable video release and search contracts. All times use the presentation
//! timeline of the web edition, including titles and silence before the song.

use serde::{Deserialize, Serialize};

/// A finished edition stored by content hash, without client filesystem paths.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideoFile {
    /// Lowercase SHA-256 of the complete file, also used as its strong ETag.
    pub sha256: String,
    /// Exact byte length, including container metadata.
    pub bytes: u64,
    /// Viewer-facing edition description, including subtitle and audio choices.
    pub label: String,
}

/// Lightweight fields for a catalog card or a search result.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideoInfo {
    /// Stable ASCII slug used by the player and asset routes.
    pub id: String,
    /// Display title of the work.
    pub title: String,
    /// Short description or credits, without HTML.
    pub synopsis: String,
    /// Public keywords such as the source work and soundtrack.
    pub tags: Vec<String>,
    /// Release date in YYYY-MM-DD form.
    pub published_on: String,
    /// Running time in milliseconds.
    pub duration_ms: u32,
    /// Display width in pixels.
    pub width: u32,
    /// Display height in pixels.
    pub height: u32,
    /// Browser-compatible MP4.
    pub playback: VideoFile,
    /// Optional MOV download, which can use audio unsupported by browsers.
    pub archive: Option<VideoFile>,
}

/// A timed line of dialogue on the original soundtrack.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideoLine {
    /// Inclusive onset.
    pub start_ms: u32,
    /// Exclusive end.
    pub end_ms: u32,
    /// Chinese subtitle.
    pub zh: String,
    /// Japanese subtitle.
    pub ja: String,
}

/// One continuous scene, ending at the next chapter or the end of the film.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VideoChapter {
    /// Inclusive chapter start.
    pub start_ms: u32,
    /// Short chapter heading.
    pub title: String,
    /// Visible action or searchable scene description.
    pub summary: String,
    /// Dialogue whose onset belongs to this chapter.
    #[serde(default)]
    pub lines: Vec<VideoLine>,
}

/// One immutable release. The same manifest drives ingestion and playback.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Video {
    /// Film and edition metadata.
    pub info: VideoInfo,
    /// Chronological chapters, corresponding to the cells of a four-column
    /// contact sheet.
    pub chapters: Vec<VideoChapter>,
}

/// A single page of the video catalog.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct VideoPage {
    /// Most recent releases first, with stable ID ordering on the same date.
    pub items: Vec<VideoInfo>,
    /// Number of releases before pagination.
    pub total: usize,
}

/// How to combine topic similarity and literal matches.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoSearchMode {
    /// Fuse lexical and semantic rankings, favoring exact matches.
    #[default]
    Hybrid,
    /// Full-text and exact phrase search only.
    Keyword,
    /// Scene embeddings only.
    Semantic,
}

/// Best matching scene for a release, or the whole work for a title match.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct VideoHit {
    /// Film to open.
    pub video: VideoInfo,
    /// Matched scene, if any.
    pub chapter: Option<VideoChapter>,
    /// Onset of the matched line or scene. Zero for a work-level match.
    pub at_ms: u32,
}
