//! Index the work itself at ordinal zero, then one document per scene.
//! The same tokenization is used by writes, keyword searches and read-back.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{ensure, Context, Result};
use futures::TryStreamExt;
use static_flow_embedding::{embed_text_with_language, TextEmbeddingLanguage};
use static_flow_lance::{
    arrow_array::{RecordBatch, StringArray, UInt32Array},
    lancedb::{
        index::scalar::FullTextSearchQuery,
        query::{ExecutableQuery, HasQuery, QueryBase, Select},
        Table,
    },
};
use static_flow_shared::video::{Video, VideoHit, VideoSearchMode};

use super::{column, decode_video, string, valid_id, VideoStore, SEGMENTS};

pub(super) fn documents(video: &Video) -> Vec<String> {
    let info = &video.info;
    let work = format!("{}\n{}\n{}", info.title, info.tags.join(" "), info.synopsis);
    std::iter::once(work)
        .chain(video.chapters.iter().map(|scene| {
            let mut text = format!("{}\n{}", scene.title, scene.summary);
            for line in &scene.lines {
                text.push('\n');
                text.push_str(&line.zh);
                text.push('\n');
                text.push_str(&line.ja);
            }
            text
        }))
        .collect()
}

// Space-separated CJK bigrams keep names and short quotes searchable even
// when the default full-text tokenizer sees a whole sentence as a word.
pub(super) fn tokens(s: &str) -> String {
    let mut terms = Vec::new();
    for run in s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        if run.is_ascii() {
            terms.push(run.to_ascii_lowercase());
        } else {
            let mut chars = run.chars();
            if let Some(mut prev) = chars.next() {
                if chars.as_str().is_empty() {
                    terms.push(prev.to_string());
                }
                for c in chars {
                    terms.push(format!("{prev}{c}"));
                    prev = c;
                }
            }
        }
    }
    terms.join(" ")
}

fn compact(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

type Scene = (String, u32);
type Scores = BTreeMap<Scene, f64>;
const COLUMNS: &[&str] = &["video_id", "ordinal", "scene_text"];

fn fuse(
    rows: &RecordBatch,
    rank: &mut usize,
    scores: &mut Scores,
    literal: Option<&str>,
) -> Result<()> {
    let ordinals = column::<UInt32Array>(rows, "ordinal")?;
    let texts = column::<StringArray>(rows, "scene_text")?;
    for row in 0..rows.num_rows() {
        *rank += 1;
        let id = string(rows, "video_id", row)?;
        ensure!(valid_id(&id), "invalid video reference");
        let score = scores.entry((id, ordinals.value(row))).or_default();
        *score += 1.0 / (60.0 + *rank as f64);
        if literal.is_some_and(|q| compact(texts.value(row)).contains(q)) {
            // A verbatim match beats two near-misses from different rankings.
            *score += 1.0;
        }
    }
    Ok(())
}

async fn keyword(
    table: &Table,
    query: &str,
    literal: &str,
    limit: usize,
    scores: &mut Scores,
) -> Result<()> {
    let mut q = table.query().select(Select::columns(COLUMNS)).limit(limit);
    if literal.chars().count() == 1 {
        // Only one alphanumeric scalar can reach this predicate.
        q = q.only_if(format!("lower(scene_text) LIKE '%{literal}%'"));
    } else {
        q = q.full_text_search(FullTextSearchQuery::new(tokens(query)));
        q.mut_query().disable_scoring_autoprojection = true;
    }
    let mut stream = q.execute().await?;
    let mut rank = 0;
    while let Some(rows) = stream.try_next().await? {
        fuse(&rows, &mut rank, scores, Some(literal))?;
    }
    Ok(())
}

async fn semantic(table: &Table, vector: &[f32], limit: usize, scores: &mut Scores) -> Result<()> {
    // Unit-normalized BGE embeddings and squared Euclidean distance. Exclude
    // remote neighbors rather than returning every work in a small catalog.
    let mut q = table
        .query()
        .nearest_to(vector)?
        .column("vector_zh")
        .distance_range(None, Some(0.96))
        .select(Select::columns(COLUMNS))
        .limit(limit);
    q.mut_query().disable_scoring_autoprojection = true;
    let mut stream = q.execute().await?;
    let mut rank = 0;
    while let Some(rows) = stream.try_next().await? {
        fuse(&rows, &mut rank, scores, None)?;
    }
    Ok(())
}

impl VideoStore<'_> {
    /// Search title, tags, scene descriptions and bilingual lines. Return the
    /// highest ranked moment for each release, never an unpublished segment.
    pub async fn search(
        &self,
        query: &str,
        mode: VideoSearchMode,
        limit: usize,
    ) -> Result<Vec<VideoHit>> {
        self.search_with(query, mode, limit, |q| {
            embed_text_with_language(q, TextEmbeddingLanguage::Chinese)
        })
        .await
    }

    pub(super) async fn search_with(
        &self,
        query: &str,
        mode: VideoSearchMode,
        limit: usize,
        embed: impl FnOnce(&str) -> Result<Vec<f32>> + Send + 'static,
    ) -> Result<Vec<VideoHit>> {
        let query = query.trim();
        ensure!(query.chars().count() <= 128, "video query exceeds 128 characters");
        let literal = compact(query);
        if literal.is_empty() {
            return Ok(Vec::new());
        }
        let Some(catalog) = self.catalog().await? else { return Ok(Vec::new()) };
        let table = self
            .db
            .open_table(SEGMENTS)
            .execute()
            .await?
            .checkout_current()
            .await?;
        let limit = limit.clamp(1, 50);
        let candidates = (limit * 8).clamp(48, 256);
        let mut scores = Scores::new();
        if mode != VideoSearchMode::Semantic {
            keyword(&table, query, &literal, candidates, &mut scores).await?;
        }
        if mode != VideoSearchMode::Keyword {
            let text = query.to_owned();
            let vector = tokio::task::spawn_blocking(move || embed(&text)).await??;
            semantic(&table, &vector, candidates, &mut scores).await?;
        }
        let mut ranked = scores.into_iter().collect::<Vec<_>>();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut seen = HashSet::new();
        ranked.retain(|((id, _), _)| seen.insert(id.clone()));
        if ranked.is_empty() {
            return Ok(Vec::new());
        }
        let ids = ranked
            .iter()
            .map(|((id, _), _)| format!("'{id}'"))
            .collect::<Vec<_>>()
            .join(",");
        let mut stream = catalog
            .query()
            .only_if(format!("id IN ({ids})"))
            .select(Select::columns(&["id", "info", "chapters"]))
            .limit(ranked.len() + 1)
            .execute()
            .await?;
        let mut videos = HashMap::new();
        while let Some(rows) = stream.try_next().await? {
            for row in 0..rows.num_rows() {
                let video = decode_video(&rows, row)?;
                ensure!(
                    videos.insert(video.info.id.clone(), video).is_none(),
                    "duplicate video ID"
                );
            }
        }
        let mut hits = Vec::new();
        for ((id, ordinal), _) in ranked {
            let Some(video) = videos.remove(&id) else { continue };
            let chapter = match ordinal.checked_sub(1) {
                None => None,
                Some(index) => Some(
                    video
                        .chapters
                        .into_iter()
                        .nth(index as usize)
                        .context("missing indexed scene")?,
                ),
            };
            let at_ms = chapter.as_ref().map_or(0, |scene| {
                scene
                    .lines
                    .iter()
                    .find(|line| {
                        compact(&line.zh).contains(&literal) || compact(&line.ja).contains(&literal)
                    })
                    .map_or(scene.start_ms, |line| line.start_ms)
            });
            hits.push(VideoHit {
                video: video.info,
                chapter,
                at_ms,
            });
            if hits.len() == limit {
                break;
            }
        }
        Ok(hits)
    }
}
