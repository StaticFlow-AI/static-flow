use std::{
    env,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use static_flow_worker_runtime::{parse_bool_env, sanitize_id_for_path, RunnerProcessOutput};
use static_flow_workflow_store::comments_store::{
    CommentDataStore, CommentTaskRecord, NewCommentAiRunChunkInput, NewCommentAiRunInput,
    NewPublishedCommentInput, COMMENT_AI_RUN_STATUS_FAILED, COMMENT_AI_RUN_STATUS_SUCCESS,
    COMMENT_STATUS_APPROVED, COMMENT_STATUS_DONE, COMMENT_STATUS_FAILED, COMMENT_STATUS_REJECTED,
    COMMENT_STATUS_RUNNING,
};
use tokio::{process::Command, sync::mpsc};

#[derive(Clone, Debug)]
/// Runner configuration for the comment queue.
pub struct CommentAiWorkerConfig {
    runner_program: String,
    runner_args: Vec<String>,
    timeout_seconds: u64,
    workdir: PathBuf,
    comment_author_salt: String,
    content_db_path: String,
    content_api_base: String,
    skill_path: PathBuf,
    result_dir: PathBuf,
    cleanup_result_file_on_success: bool,
}

impl CommentAiWorkerConfig {
    /// Read worker settings for the selected database.
    pub fn from_env(content_db_path: String) -> Self {
        let runner_program =
            env::var("COMMENT_AI_RUNNER_PROGRAM").unwrap_or_else(|_| "bash".to_string());
        let runner_args = env::var("COMMENT_AI_RUNNER_ARGS")
            .ok()
            .map(|value| {
                value
                    .split_whitespace()
                    .map(str::to_string)
                    .filter(|item| !item.is_empty())
                    .collect::<Vec<_>>()
            })
            .filter(|items| !items.is_empty())
            .unwrap_or_else(|| vec!["scripts/comment_ai_worker_runner.sh".to_string()]);
        let timeout_seconds = env::var("COMMENT_AI_TIMEOUT_SECONDS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(180)
            .max(30);
        let workdir = env::var("COMMENT_AI_WORKDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let comment_author_salt =
            env::var("COMMENT_AUTHOR_SALT").unwrap_or_else(|_| "static-flow-comment".to_string());
        let content_api_base = env::var("COMMENT_AI_CONTENT_API_BASE")
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| {
                let port = env::var("PORT").unwrap_or_else(|_| "3000".to_string());
                format!("http://127.0.0.1:{port}/api")
            });
        let skill_path = env::var("COMMENT_AI_SKILL_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| workdir.join("skills/comment-review-ai-responder/SKILL.md"));
        let result_dir = env::var("COMMENT_AI_RESULT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/tmp/staticflow-comment-results"));
        let cleanup_result_file_on_success = env::var("COMMENT_AI_RESULT_CLEANUP_ON_SUCCESS")
            .ok()
            .map(|value| parse_bool_env(&value))
            .unwrap_or(true);

        Self {
            runner_program,
            runner_args,
            timeout_seconds,
            workdir,
            comment_author_salt,
            content_db_path,
            content_api_base,
            skill_path,
            result_dir,
            cleanup_result_file_on_success,
        }
    }
}

#[derive(Debug, Serialize)]
struct WorkerTaskPayload<'a> {
    task_id: &'a str,
    article_id: &'a str,
    entry_type: &'a str,
    comment_text: &'a str,
    selected_text: Option<&'a str>,
    anchor_block_id: Option<&'a str>,
    anchor_context_before: Option<&'a str>,
    anchor_context_after: Option<&'a str>,
    reply_to_comment_id: Option<&'a str>,
    reply_to_comment_text: Option<&'a str>,
    reply_to_ai_reply_markdown: Option<&'a str>,
    content_db_path: &'a str,
    content_api_base: &'a str,
    skill_path: String,
    instructions: &'a str,
}

const COMMENT_SKILL_HINT: &str = "Use skill comment-review-ai-responder. Fetch article raw \
                                  markdown via local HTTP API first, and fallback to sf-cli \
                                  content-only query when HTTP fails.";

/// Consume queued IDs in order until the sender closes.
pub fn spawn_comment_worker(
    store: Arc<CommentDataStore>,
    config: CommentAiWorkerConfig,
) -> mpsc::Sender<String> {
    let (sender, mut receiver) = mpsc::channel::<String>(128);
    tokio::spawn(async move {
        while let Some(task_id) = receiver.recv().await {
            if let Err(err) = process_one_task(store.clone(), config.clone(), &task_id).await {
                tracing::error!("comment worker failed for task {task_id}: {err}");
            }
        }
    });
    sender
}

async fn process_one_task(
    store: Arc<CommentDataStore>,
    config: CommentAiWorkerConfig,
    task_id: &str,
) -> Result<()> {
    let mut task = match store.get_comment_task(task_id).await? {
        Some(task) => task,
        None => {
            tracing::warn!("comment worker skipped missing task {task_id}");
            return Ok(());
        },
    };

    if task.status == COMMENT_STATUS_REJECTED || task.status == COMMENT_STATUS_DONE {
        tracing::info!("comment worker skipped finalized task {task_id}");
        return Ok(());
    }

    if task.status == COMMENT_STATUS_APPROVED {
        let transitioned = store
            .transition_comment_task(task_id, COMMENT_STATUS_RUNNING, None, None, true)
            .await?;
        if let Some(updated) = transitioned {
            task = updated;
        }
    } else if task.status != COMMENT_STATUS_RUNNING {
        tracing::warn!("comment worker skipped task {} with status {}", task.task_id, task.status);
        return Ok(());
    }

    let run_id = generate_ai_run_id(&task.task_id);
    let run_created = store
        .create_ai_run(NewCommentAiRunInput {
            run_id: run_id.clone(),
            task_id: task.task_id.clone(),
            runner_program: config.runner_program.clone(),
            runner_args_json: serde_json::to_string(&config.runner_args).unwrap_or_default(),
            skill_path: config.skill_path.display().to_string(),
        })
        .await;
    if let Err(err) = run_created {
        let reason = format!("failed to create comment ai run record: {err}");
        mark_task_failed(store.as_ref(), task_id, reason).await;
        return Ok(());
    }

    let run_output = match run_ai_runner(store.clone(), &config, &task, &run_id).await {
        Ok(output) => output,
        Err(err) => {
            let reason = err.to_string();
            let _ = store
                .finalize_ai_run(
                    &run_id,
                    COMMENT_AI_RUN_STATUS_FAILED,
                    None,
                    Some(reason.clone()),
                    None,
                )
                .await;
            mark_task_failed(store.as_ref(), task_id, reason).await;
            return Ok(());
        },
    };

    let reply_markdown = match read_comment_result_markdown(&run_output.result_file_path).await {
        Ok(reply) => reply,
        Err(err) => {
            let stdout_diagnostics = inspect_runner_output(&run_output.stdout).summary();
            let stderr_diagnostics = inspect_runner_output(&run_output.stderr).summary();
            let reason = format!(
                "comment ai result file invalid: {err}. result_file={} exit_code={:?} \
                 stdout_diagnostics={stdout_diagnostics} stderr_diagnostics={stderr_diagnostics} \
                 stdout={} stderr={}",
                run_output.result_file_path.display(),
                run_output.exit_code,
                compact_for_reason(&run_output.stdout),
                compact_for_reason(&run_output.stderr)
            );
            let _ = store
                .finalize_ai_run(
                    &run_id,
                    COMMENT_AI_RUN_STATUS_FAILED,
                    run_output.exit_code,
                    Some(reason.clone()),
                    None,
                )
                .await;
            mark_task_failed(store.as_ref(), task_id, reason).await;
            return Ok(());
        },
    };

    if !run_output.success {
        tracing::warn!(
            "comment ai runner exited non-zero for task {} (exit_code={:?}) but result file {} \
             was valid; continuing with file-first success policy",
            task.task_id,
            run_output.exit_code,
            run_output.result_file_path.display()
        );
    }

    let (author_hash, author_name, avatar_seed) =
        derive_author_identity(&task.fingerprint, &config.comment_author_salt);
    let comment_id = format!("cmt-{}-{}", task.task_id, now_ms().unsigned_abs());

    let publish_result = store
        .upsert_published_comment(NewPublishedCommentInput {
            comment_id,
            task_id: task.task_id.clone(),
            article_id: task.article_id.clone(),
            author_name,
            author_avatar_seed: avatar_seed,
            author_hash,
            comment_text: task.comment_text.clone(),
            selected_text: task.selected_text.clone(),
            anchor_block_id: task.anchor_block_id.clone(),
            anchor_context_before: task.anchor_context_before.clone(),
            anchor_context_after: task.anchor_context_after.clone(),
            reply_to_comment_id: task.reply_to_comment_id.clone(),
            reply_to_comment_text: task.reply_to_comment_text.clone(),
            reply_to_ai_reply_markdown: task.reply_to_ai_reply_markdown.clone(),
            ai_reply_markdown: reply_markdown.clone(),
            ip_region: task.ip_region.clone(),
        })
        .await;
    if let Err(err) = publish_result {
        let reason = format!("failed to write published comment: {err}");
        let _ = store
            .finalize_ai_run(
                &run_id,
                COMMENT_AI_RUN_STATUS_FAILED,
                run_output.exit_code,
                Some(reason.clone()),
                Some(reply_markdown),
            )
            .await;
        mark_task_failed(store.as_ref(), task_id, reason).await;
        return Ok(());
    }

    if let Err(err) = store
        .transition_comment_task(task_id, COMMENT_STATUS_DONE, None, None, false)
        .await
    {
        let reason = format!("failed to mark comment task done: {err}");
        let _ = store
            .finalize_ai_run(
                &run_id,
                COMMENT_AI_RUN_STATUS_FAILED,
                run_output.exit_code,
                Some(reason.clone()),
                Some(reply_markdown),
            )
            .await;
        mark_task_failed(store.as_ref(), task_id, reason).await;
        return Ok(());
    }

    let _ = store
        .finalize_ai_run(
            &run_id,
            COMMENT_AI_RUN_STATUS_SUCCESS,
            run_output.exit_code,
            None,
            Some(reply_markdown),
        )
        .await;

    if config.cleanup_result_file_on_success {
        if let Err(err) = tokio::fs::remove_file(&run_output.result_file_path).await {
            tracing::warn!(
                "failed to remove comment ai result file after success task_id={} path={} \
                 err={err}",
                task.task_id,
                run_output.result_file_path.display()
            );
        }
    }

    Ok(())
}

async fn run_ai_runner(
    store: Arc<CommentDataStore>,
    config: &CommentAiWorkerConfig,
    task: &CommentTaskRecord,
    run_id: &str,
) -> Result<RunnerProcessOutput> {
    tokio::fs::create_dir_all(&config.result_dir)
        .await
        .with_context(|| {
            format!("failed to ensure comment ai result dir {}", config.result_dir.display())
        })?;
    let result_file_path = build_comment_result_file_path(&config.result_dir, &task.task_id);

    let payload = WorkerTaskPayload {
        task_id: &task.task_id,
        article_id: &task.article_id,
        entry_type: &task.entry_type,
        comment_text: &task.comment_text,
        selected_text: task.selected_text.as_deref(),
        anchor_block_id: task.anchor_block_id.as_deref(),
        anchor_context_before: task.anchor_context_before.as_deref(),
        anchor_context_after: task.anchor_context_after.as_deref(),
        reply_to_comment_id: task.reply_to_comment_id.as_deref(),
        reply_to_comment_text: task.reply_to_comment_text.as_deref(),
        reply_to_ai_reply_markdown: task.reply_to_ai_reply_markdown.as_deref(),
        content_db_path: &config.content_db_path,
        content_api_base: &config.content_api_base,
        skill_path: config.skill_path.display().to_string(),
        instructions: COMMENT_SKILL_HINT,
    };

    let mut command = Command::new(&config.runner_program);
    command.args(&config.runner_args);
    command.current_dir(&config.workdir);
    command.env("COMMENT_AI_SKILL_PATH", &config.skill_path);
    command.env("STATICFLOW_LANCEDB_URI", &config.content_db_path);
    command.env("COMMENT_AI_CONTENT_API_BASE", &config.content_api_base);
    command.env("COMMENT_AI_RESULT_DIR", &config.result_dir);
    command.env("COMMENT_AI_RESULT_PATH", &result_file_path);
    static_flow_worker_runtime::run(
        command,
        &payload,
        result_file_path,
        Duration::from_secs(config.timeout_seconds),
        |chunk| {
            store.append_ai_run_chunk(NewCommentAiRunChunkInput {
                chunk_id: format!("{run_id}-{}", chunk.batch_index),
                run_id: run_id.to_owned(),
                task_id: task.task_id.clone(),
                stream: chunk.stream.to_owned(),
                batch_index: chunk.batch_index,
                content: chunk.content,
            })
        },
    )
    .await
}

async fn read_comment_result_markdown(path: &Path) -> Result<String> {
    let raw = static_flow_worker_runtime::read_result(path).await?;
    let normalized = raw.trim();
    Ok(normalized.to_string())
}

fn build_comment_result_file_path(result_dir: &Path, task_id: &str) -> PathBuf {
    let safe_task_id = sanitize_id_for_path(task_id);
    result_dir.join(format!("task-{safe_task_id}.md"))
}

async fn mark_task_failed(store: &CommentDataStore, task_id: &str, message: String) {
    let _ = store
        .transition_comment_task(task_id, COMMENT_STATUS_FAILED, None, Some(message), false)
        .await;
}

#[derive(Default)]
struct RunnerOutputDiagnostics {
    line_count: usize,
    json_line_count: usize,
    item_completed_count: usize,
    agent_message_item_count: usize,
    turn_completed_count: usize,
}

impl RunnerOutputDiagnostics {
    fn summary(&self) -> String {
        format!(
            "lines={}, json_lines={}, item_completed={}, agent_message_items={}, turn_completed={}",
            self.line_count,
            self.json_line_count,
            self.item_completed_count,
            self.agent_message_item_count,
            self.turn_completed_count,
        )
    }
}

fn inspect_runner_output(raw: &str) -> RunnerOutputDiagnostics {
    let mut diagnostics = RunnerOutputDiagnostics::default();

    for line in raw.lines() {
        diagnostics.line_count += 1;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        diagnostics.json_line_count += 1;

        if let Some(event_type) = value.get("type").and_then(Value::as_str) {
            if event_type == "item.completed" {
                diagnostics.item_completed_count += 1;
                if value
                    .get("item")
                    .and_then(|item| item.get("type"))
                    .and_then(Value::as_str)
                    == Some("agent_message")
                {
                    diagnostics.agent_message_item_count += 1;
                }
            } else if event_type == "turn.completed" {
                diagnostics.turn_completed_count += 1;
            }
        }
    }

    if diagnostics.line_count == 0 {
        diagnostics.line_count = 1;
    }

    diagnostics
}

fn compact_for_reason(raw: &str) -> String {
    let compact = raw.trim();
    if compact.chars().count() <= 800 {
        return compact.to_string();
    }
    let head = compact.chars().take(800).collect::<String>();
    format!("{head}...(truncated)")
}

fn derive_author_identity(fingerprint: &str, salt: &str) -> (String, String, String) {
    let raw = format!("{fingerprint}:{salt}");
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    let short = &digest[..10];
    let author_name = format!("Reader-{}", &short[..6]);
    let avatar_seed = short.to_string();
    (digest, author_name, avatar_seed)
}

fn generate_ai_run_id(task_id: &str) -> String {
    format!("airun-{}-{}", task_id, now_ms().unsigned_abs())
}

fn now_ms() -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    i64::try_from(now).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{build_comment_result_file_path, sanitize_id_for_path};

    #[test]
    fn sanitize_task_id_for_path_replaces_unsafe_chars() {
        let safe = sanitize_id_for_path("cmt:17713/abc?*中文");
        assert_eq!(safe, "cmt_17713_abc____");
    }

    #[test]
    fn build_comment_result_file_path_uses_task_prefix_and_md_suffix() {
        let path =
            build_comment_result_file_path(Path::new("/tmp/staticflow-comment-results"), "cmt/1");
        assert_eq!(path.to_string_lossy(), "/tmp/staticflow-comment-results/task-cmt_1.md");
    }
}
