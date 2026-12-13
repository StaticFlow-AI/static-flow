use std::{
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use static_flow_worker_runtime::{
    parse_bool_env, read_result_json, sanitize_id_for_path, RunnerProcessOutput, RunnerTimeout,
};
use static_flow_workflow_store::article_request_store::{
    ArticleRequestRecord, ArticleRequestStore, NewArticleRequestAiRunChunkInput,
    NewArticleRequestAiRunInput, REQUEST_AI_RUN_STATUS_FAILED, REQUEST_AI_RUN_STATUS_SUCCESS,
    REQUEST_STATUS_APPROVED, REQUEST_STATUS_DONE, REQUEST_STATUS_FAILED, REQUEST_STATUS_REJECTED,
    REQUEST_STATUS_RUNNING,
};
use tokio::{process::Command, sync::mpsc};

use crate::email::{build_article_detail_url, EmailNotifier};

#[derive(Clone, Debug)]
/// Runner configuration for the article request queue.
pub struct ArticleRequestWorkerConfig {
    runner_program: String,
    runner_args: Vec<String>,
    timeout_seconds: u64,
    workdir: PathBuf,
    content_db_path: String,
    skill_path: PathBuf,
    result_dir: PathBuf,
    cleanup_result_file_on_success: bool,
}

impl ArticleRequestWorkerConfig {
    /// Read worker settings for the selected database.
    pub fn from_env(content_db_path: String) -> Self {
        let runner_program =
            env::var("ARTICLE_REQUEST_RUNNER_PROGRAM").unwrap_or_else(|_| "bash".to_string());
        let runner_args = env::var("ARTICLE_REQUEST_RUNNER_ARGS")
            .ok()
            .map(|v| {
                v.split_whitespace()
                    .map(str::to_string)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec!["scripts/article_request_worker_runner.sh".to_string()]);
        let timeout_seconds = env::var("ARTICLE_REQUEST_TIMEOUT_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(3600)
            .max(30);
        let workdir = env::var("ARTICLE_REQUEST_WORKDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let skill_path = env::var("ARTICLE_REQUEST_SKILL_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| workdir.join("skills/external-blog-repost-publisher/SKILL.md"));
        let result_dir = env::var("ARTICLE_REQUEST_RESULT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/tmp/staticflow-article-request-results"));
        let cleanup_result_file_on_success = env::var("ARTICLE_REQUEST_RESULT_CLEANUP_ON_SUCCESS")
            .ok()
            .map(|v| parse_bool_env(&v))
            .unwrap_or(true);

        Self {
            runner_program,
            runner_args,
            timeout_seconds,
            workdir,
            content_db_path,
            skill_path,
            result_dir,
            cleanup_result_file_on_success,
        }
    }
}

#[derive(Debug, Serialize)]
struct ArticleRequestWorkerPayload<'a> {
    request_id: &'a str,
    article_url: &'a str,
    title_hint: Option<&'a str>,
    request_message: &'a str,
    content_db_path: &'a str,
    skill_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_request_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_context: Option<Vec<ParentContextEntry>>,
}

#[derive(Debug, Serialize)]
struct ParentContextEntry {
    request_id: String,
    article_url: String,
    request_message: String,
    ingested_article_id: Option<String>,
    ai_reply: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ArticleRequestRunnerResultRaw {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    ingested_article_id: Option<String>,
    #[serde(default)]
    reply_markdown: Option<String>,
    #[serde(default)]
    failure_reason: Option<String>,
}

#[derive(Debug)]
enum ArticleRequestRunnerOutcome {
    Success { ingested_article_id: String },
    Failed { failure_reason: String },
}

#[derive(Debug)]
struct ArticleRequestRunnerResult {
    outcome: ArticleRequestRunnerOutcome,
    reply_markdown: String,
}

/// Consume queued IDs in order until the sender closes.
pub fn spawn_article_request_worker(
    store: Arc<ArticleRequestStore>,
    config: ArticleRequestWorkerConfig,
    email_notifier: Option<Arc<EmailNotifier>>,
) -> mpsc::Sender<String> {
    let (sender, mut receiver) = mpsc::channel::<String>(128);
    tokio::spawn(async move {
        while let Some(request_id) = receiver.recv().await {
            if let Err(err) = process_one_request(
                store.clone(),
                config.clone(),
                email_notifier.clone(),
                &request_id,
            )
            .await
            {
                tracing::error!("article request worker failed for {request_id}: {err}");
            }
        }
    });
    sender
}

async fn process_one_request(
    store: Arc<ArticleRequestStore>,
    config: ArticleRequestWorkerConfig,
    email_notifier: Option<Arc<EmailNotifier>>,
    request_id: &str,
) -> Result<()> {
    let request = match store.get_request(request_id).await? {
        Some(w) => w,
        None => {
            tracing::warn!("article request worker skipped missing request {request_id}");
            return Ok(());
        },
    };

    if request.status == REQUEST_STATUS_REJECTED || request.status == REQUEST_STATUS_DONE {
        tracing::info!("article request worker skipped finalized request {request_id}");
        return Ok(());
    }

    if request.status == REQUEST_STATUS_APPROVED {
        store
            .transition_request(request_id, REQUEST_STATUS_RUNNING, None, None, None, None)
            .await?;
    } else if request.status != REQUEST_STATUS_RUNNING {
        tracing::warn!(
            "article request worker skipped request {request_id} with status {}",
            request.status
        );
        return Ok(());
    }

    let run_id = format!("arrun-{}-{}", request_id, chrono::Utc::now().timestamp_millis());
    if let Err(err) = store
        .create_ai_run(NewArticleRequestAiRunInput {
            run_id: run_id.clone(),
            request_id: request_id.to_string(),
            runner_program: config.runner_program.clone(),
        })
        .await
    {
        let reason = format!("failed to create article request ai run: {err}");
        mark_request_failed(&store, request_id, &reason, None).await;
        return Ok(());
    }

    let run_output = match run_request_runner(store.clone(), &config, &request, &run_id).await {
        Ok(output) => output,
        Err(err) => {
            let reason = err.to_string();
            let is_timeout = err.is::<RunnerTimeout>();

            // On timeout, check if the result file was already written before
            // giving up. The runner may have completed ingestion but exceeded
            // the wall-clock limit during post-verification steps.
            if is_timeout {
                let result_path = build_result_file_path(&config.result_dir, request_id);
                if let Ok(result) = read_runner_result(&result_path).await {
                    tracing::info!(
                        "article request runner timed out but result file exists for \
                         {request_id}, applying persisted result"
                    );
                    let did_ingest = apply_runner_result(
                        &store,
                        email_notifier.as_ref(),
                        &request,
                        request_id,
                        &run_id,
                        None,
                        result,
                    )
                    .await;
                    if did_ingest && config.cleanup_result_file_on_success {
                        let _ = tokio::fs::remove_file(&result_path).await;
                    }
                    return Ok(());
                }
            }

            let _ = store
                .finalize_ai_run(&run_id, REQUEST_AI_RUN_STATUS_FAILED, None, Some(&reason), None)
                .await;
            mark_request_failed(&store, request_id, &reason, None).await;
            return Ok(());
        },
    };

    let result = match read_runner_result(&run_output.result_file_path).await {
        Ok(result) => result,
        Err(err) => {
            let reason = format!(
                "article request result file invalid: {err} path={} exit_code={:?}",
                run_output.result_file_path.display(),
                run_output.exit_code,
            );
            let _ = store
                .finalize_ai_run(
                    &run_id,
                    REQUEST_AI_RUN_STATUS_FAILED,
                    run_output.exit_code,
                    Some(&reason),
                    None,
                )
                .await;
            mark_request_failed(&store, request_id, &reason, None).await;
            return Ok(());
        },
    };

    let did_ingest = apply_runner_result(
        &store,
        email_notifier.as_ref(),
        &request,
        request_id,
        &run_id,
        run_output.exit_code,
        result,
    )
    .await;

    if did_ingest && config.cleanup_result_file_on_success {
        let _ = tokio::fs::remove_file(&run_output.result_file_path).await;
    }

    Ok(())
}

async fn run_request_runner(
    store: Arc<ArticleRequestStore>,
    config: &ArticleRequestWorkerConfig,
    request: &ArticleRequestRecord,
    run_id: &str,
) -> Result<RunnerProcessOutput> {
    tokio::fs::create_dir_all(&config.result_dir)
        .await
        .with_context(|| {
            format!("failed to ensure article request result dir {}", config.result_dir.display())
        })?;
    let result_file_path = build_result_file_path(&config.result_dir, &request.request_id);

    let (parent_id, parent_context) = if let Some(ref pid) = request.parent_request_id {
        let chain = store
            .build_parent_context_chain(pid, 5)
            .await
            .unwrap_or_default();
        let entries: Vec<ParentContextEntry> = chain
            .into_iter()
            .map(|r| ParentContextEntry {
                request_id: r.request_id,
                article_url: r.article_url,
                request_message: r.request_message,
                ingested_article_id: r.ingested_article_id,
                ai_reply: r.ai_reply,
            })
            .collect();
        (Some(pid.as_str()), if entries.is_empty() { None } else { Some(entries) })
    } else {
        (None, None)
    };

    let payload = ArticleRequestWorkerPayload {
        request_id: &request.request_id,
        article_url: &request.article_url,
        title_hint: request.title_hint.as_deref(),
        request_message: &request.request_message,
        content_db_path: &config.content_db_path,
        skill_path: config.skill_path.display().to_string(),
        parent_request_id: parent_id,
        parent_context,
    };

    let mut command = Command::new(&config.runner_program);
    command.args(&config.runner_args);
    command.current_dir(&config.workdir);
    command.env("ARTICLE_REQUEST_SKILL_PATH", &config.skill_path);
    command.env("CONTENT_DB_PATH", &config.content_db_path);
    command.env("ARTICLE_REQUEST_RESULT_DIR", &config.result_dir);
    command.env("ARTICLE_REQUEST_RESULT_PATH", &result_file_path);
    static_flow_worker_runtime::run(
        command,
        &payload,
        result_file_path,
        Duration::from_secs(config.timeout_seconds),
        |chunk| {
            store.append_ai_run_chunk(NewArticleRequestAiRunChunkInput {
                chunk_id: format!("{run_id}-{}", chunk.batch_index),
                run_id: run_id.to_owned(),
                request_id: request.request_id.clone(),
                stream: chunk.stream.to_owned(),
                batch_index: chunk.batch_index,
                content: chunk.content,
            })
        },
    )
    .await
}

async fn read_runner_result(path: &Path) -> Result<ArticleRequestRunnerResult> {
    let raw = read_result_json(path).await?;
    ArticleRequestRunnerResult::from_json(raw)
        .with_context(|| format!("result schema is invalid: {}", path.display()))
}

fn build_result_file_path(result_dir: &Path, request_id: &str) -> PathBuf {
    let safe = sanitize_id_for_path(request_id);
    result_dir.join(format!("request-{safe}.json"))
}

async fn apply_runner_result(
    store: &ArticleRequestStore,
    email_notifier: Option<&Arc<EmailNotifier>>,
    request: &ArticleRequestRecord,
    request_id: &str,
    run_id: &str,
    exit_code: Option<i32>,
    result: ArticleRequestRunnerResult,
) -> bool {
    match result.outcome {
        ArticleRequestRunnerOutcome::Success {
            ingested_article_id,
        } => {
            if let Err(err) = store
                .transition_request(
                    request_id,
                    REQUEST_STATUS_DONE,
                    None,
                    None,
                    Some(&ingested_article_id),
                    Some(&result.reply_markdown),
                )
                .await
            {
                let reason = format!("failed to mark request done: {err}");
                let _ = store
                    .finalize_ai_run(
                        run_id,
                        REQUEST_AI_RUN_STATUS_FAILED,
                        exit_code,
                        Some(&reason),
                        Some(&result.reply_markdown),
                    )
                    .await;
                mark_request_failed(store, request_id, &reason, Some(&result.reply_markdown)).await;
                return false;
            }
            send_request_done_notification(
                email_notifier,
                request,
                Some(&ingested_article_id),
                &result.reply_markdown,
            )
            .await;

            let _ = store
                .finalize_ai_run(
                    run_id,
                    REQUEST_AI_RUN_STATUS_SUCCESS,
                    exit_code,
                    None,
                    Some(&result.reply_markdown),
                )
                .await;
            true
        },
        ArticleRequestRunnerOutcome::Failed {
            failure_reason,
        } => {
            let _ = store
                .finalize_ai_run(
                    run_id,
                    REQUEST_AI_RUN_STATUS_FAILED,
                    exit_code,
                    Some(&failure_reason),
                    Some(&result.reply_markdown),
                )
                .await;
            mark_request_failed(store, request_id, &failure_reason, Some(&result.reply_markdown))
                .await;
            false
        },
    }
}

async fn mark_request_failed(
    store: &ArticleRequestStore,
    request_id: &str,
    message: &str,
    ai_reply: Option<&str>,
) {
    let _ = store
        .transition_request(request_id, REQUEST_STATUS_FAILED, None, Some(message), None, ai_reply)
        .await;
}

async fn send_request_done_notification(
    notifier: Option<&Arc<EmailNotifier>>,
    request: &ArticleRequestRecord,
    ingested_article_id: Option<&str>,
    reply_markdown: &str,
) {
    let Some(notifier) = notifier else {
        return;
    };
    let Some(requester_email) = request.requester_email.as_deref() else {
        return;
    };

    let article_url_link = match (request.frontend_page_url.as_deref(), ingested_article_id) {
        (Some(frontend_page_url), Some(article_id)) => {
            match build_article_detail_url(frontend_page_url, article_id) {
                Ok(url) => Some(url),
                Err(err) => {
                    tracing::warn!(
                        "failed to build article URL for done request {}: {}",
                        request.request_id,
                        err
                    );
                    None
                },
            }
        },
        _ => None,
    };

    let mut done_request = request.clone();
    done_request.status = REQUEST_STATUS_DONE.to_string();
    done_request.ingested_article_id = ingested_article_id.map(str::to_string);
    done_request.ai_reply = Some(reply_markdown.to_string());
    done_request.requester_email = Some(requester_email.to_string());

    if let Err(err) = notifier
        .send_user_article_request_done_notification(&done_request, article_url_link.as_deref())
        .await
    {
        tracing::warn!(
            "failed to send done notification email for request {}: {}",
            request.request_id,
            err
        );
    }
}

impl ArticleRequestRunnerResult {
    fn from_json(value: serde_json::Value) -> Result<Self> {
        let raw: ArticleRequestRunnerResultRaw =
            serde_json::from_value(value).context("failed to decode article request result")?;
        let status = normalize_optional_string(raw.status);
        let ingested_article_id = normalize_optional_string(raw.ingested_article_id);
        let reply_markdown = normalize_optional_string(raw.reply_markdown).unwrap_or_default();
        let failure_reason = normalize_optional_string(raw.failure_reason);

        let outcome = match status.as_deref() {
            Some("success") => {
                let article_id = ingested_article_id.ok_or_else(|| {
                    anyhow::anyhow!("result marked success but ingested_article_id is missing")
                })?;
                ArticleRequestRunnerOutcome::Success {
                    ingested_article_id: article_id,
                }
            },
            Some("blocked" | "failed") => ArticleRequestRunnerOutcome::Failed {
                failure_reason: failure_reason
                    .or_else(|| {
                        if reply_markdown.is_empty() {
                            None
                        } else {
                            Some(reply_markdown.clone())
                        }
                    })
                    .unwrap_or_else(|| {
                        "article request runner reported failure without a reason".to_string()
                    }),
            },
            Some(other) => {
                anyhow::bail!("unsupported result status `{other}`");
            },
            None => match ingested_article_id {
                Some(article_id) => ArticleRequestRunnerOutcome::Success {
                    ingested_article_id: article_id,
                },
                None => ArticleRequestRunnerOutcome::Failed {
                    failure_reason: failure_reason
                        .or_else(|| {
                            if reply_markdown.is_empty() {
                                Some(
                                    "article request runner completed without ingested_article_id"
                                        .to_string(),
                                )
                            } else {
                                Some(reply_markdown.clone())
                            }
                        })
                        .unwrap_or_else(|| {
                            "article request runner completed without ingested_article_id"
                                .to_string()
                        }),
                },
            },
        };

        Ok(Self {
            outcome,
            reply_markdown,
        })
    }
}

fn normalize_optional_string(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{ArticleRequestRunnerOutcome, ArticleRequestRunnerResult};

    #[test]
    fn parses_legacy_success_result_with_article_id() {
        let result = ArticleRequestRunnerResult::from_json(serde_json::json!({
            "ingested_article_id": "article-123",
            "reply_markdown": "done"
        }))
        .expect("result should parse");

        match result.outcome {
            ArticleRequestRunnerOutcome::Success {
                ingested_article_id,
            } => assert_eq!(ingested_article_id, "article-123"),
            ArticleRequestRunnerOutcome::Failed {
                failure_reason,
            } => {
                panic!("expected success, got failure: {failure_reason}")
            },
        }
    }

    #[test]
    fn treats_legacy_missing_article_id_as_failure() {
        let result = ArticleRequestRunnerResult::from_json(serde_json::json!({
            "reply_markdown": "no write performed"
        }))
        .expect("result should parse");

        match result.outcome {
            ArticleRequestRunnerOutcome::Success {
                ingested_article_id,
            } => panic!("expected failure, got success: {ingested_article_id}"),
            ArticleRequestRunnerOutcome::Failed {
                failure_reason,
            } => {
                assert_eq!(failure_reason, "no write performed");
            },
        }
    }

    #[test]
    fn rejects_success_status_without_article_id() {
        let err = ArticleRequestRunnerResult::from_json(serde_json::json!({
            "status": "success",
            "reply_markdown": "missing id"
        }))
        .expect_err("result should fail validation");

        assert!(err.to_string().contains("ingested_article_id is missing"));
    }
}
