use std::{
    env,
    path::{Path, PathBuf},
    process::ExitStatus,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::Serialize;
use static_flow_worker_runtime::{
    parse_bool_env, read_result_json, sanitize_id_for_path, RunnerProcessOutput, RunnerTimeout,
};
use static_flow_workflow_store::music_wish_store::{
    MusicWishRecord, MusicWishStore, NewMusicWishAiRunChunkInput, NewMusicWishAiRunInput,
    WISH_AI_RUN_STATUS_FAILED, WISH_AI_RUN_STATUS_SUCCESS, WISH_STATUS_APPROVED, WISH_STATUS_DONE,
    WISH_STATUS_FAILED, WISH_STATUS_REJECTED, WISH_STATUS_RUNNING,
};
use tokio::{process::Command, sync::mpsc};

use crate::email::{build_music_player_url, EmailNotifier};

#[derive(Clone, Debug)]
/// Runner configuration for the music wish queue.
pub struct MusicWishWorkerConfig {
    runner_program: String,
    runner_args: Vec<String>,
    timeout_seconds: u64,
    workdir: PathBuf,
    music_db_path: String,
    skill_path: PathBuf,
    result_dir: PathBuf,
    cleanup_result_file_on_success: bool,
}

impl MusicWishWorkerConfig {
    /// Read worker settings for the selected database.
    pub fn from_env(music_db_path: String) -> Self {
        let runner_program =
            env::var("MUSIC_WISH_RUNNER_PROGRAM").unwrap_or_else(|_| "bash".to_string());
        let runner_args = env::var("MUSIC_WISH_RUNNER_ARGS")
            .ok()
            .map(|v| {
                v.split_whitespace()
                    .map(str::to_string)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec!["scripts/music_wish_worker_runner.sh".to_string()]);
        let timeout_seconds = env::var("MUSIC_WISH_TIMEOUT_SECONDS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(3600)
            .max(30);
        let workdir = env::var("MUSIC_WISH_WORKDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let skill_path = env::var("MUSIC_WISH_SKILL_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| workdir.join("skills/music-ingestion-publisher/SKILL.md"));
        let result_dir = env::var("MUSIC_WISH_RESULT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/tmp/staticflow-music-wish-results"));
        let cleanup_result_file_on_success = env::var("MUSIC_WISH_RESULT_CLEANUP_ON_SUCCESS")
            .ok()
            .map(|v| parse_bool_env(&v))
            .unwrap_or(true);

        Self {
            runner_program,
            runner_args,
            timeout_seconds,
            workdir,
            music_db_path,
            skill_path,
            result_dir,
            cleanup_result_file_on_success,
        }
    }
}

#[derive(Debug, Serialize)]
struct WishWorkerPayload<'a> {
    wish_id: &'a str,
    song_name: &'a str,
    artist_hint: Option<&'a str>,
    wish_message: &'a str,
    music_db_path: &'a str,
    sf_cli_path: String,
    skill_path: String,
}

/// Consume queued IDs in order until the sender closes.
pub fn spawn_music_wish_worker(
    store: Arc<MusicWishStore>,
    config: MusicWishWorkerConfig,
    email_notifier: Option<Arc<EmailNotifier>>,
) -> mpsc::Sender<String> {
    let (sender, mut receiver) = mpsc::channel::<String>(128);
    tokio::spawn(async move {
        while let Some(wish_id) = receiver.recv().await {
            if let Err(err) =
                process_one_wish(store.clone(), config.clone(), email_notifier.clone(), &wish_id)
                    .await
            {
                tracing::error!("music wish worker failed for {wish_id}: {err}");
            }
        }
    });
    sender
}

async fn process_one_wish(
    store: Arc<MusicWishStore>,
    config: MusicWishWorkerConfig,
    email_notifier: Option<Arc<EmailNotifier>>,
    wish_id: &str,
) -> Result<()> {
    let wish = match store.get_wish(wish_id).await? {
        Some(w) => w,
        None => {
            tracing::warn!("music wish worker skipped missing wish {wish_id}");
            return Ok(());
        },
    };

    if wish.status == WISH_STATUS_REJECTED || wish.status == WISH_STATUS_DONE {
        tracing::info!("music wish worker skipped finalized wish {wish_id}");
        return Ok(());
    }

    if wish.status == WISH_STATUS_APPROVED {
        store
            .transition_wish(wish_id, WISH_STATUS_RUNNING, None, None, None, None)
            .await?;
    } else if wish.status != WISH_STATUS_RUNNING {
        tracing::warn!("music wish worker skipped wish {wish_id} with status {}", wish.status);
        return Ok(());
    }

    let run_id = format!("mwrun-{}-{}", wish_id, chrono::Utc::now().timestamp_millis());
    if let Err(err) = store
        .create_ai_run(NewMusicWishAiRunInput {
            run_id: run_id.clone(),
            wish_id: wish_id.to_string(),
            runner_program: config.runner_program.clone(),
        })
        .await
    {
        let reason = format!("failed to create music wish ai run: {err}");
        mark_wish_failed(&store, wish_id, reason).await;
        return Ok(());
    }

    let run_output = match run_wish_runner(store.clone(), &config, &wish, &run_id).await {
        Ok(output) => output,
        Err(err) => {
            let reason = err.to_string();
            let is_timeout = err.is::<RunnerTimeout>();

            // On timeout, check if the result file was already written before
            // giving up. The runner may have completed the actual work (e.g.
            // song ingestion) but exceeded the wall-clock limit during
            // post-verification steps.
            if is_timeout {
                let result_path = build_result_file_path(&config.result_dir, wish_id);
                if let Ok(result_json) = read_result_json(&result_path).await {
                    tracing::info!(
                        "music wish runner timed out but result file exists for {wish_id}, \
                         treating as success"
                    );
                    let ingested_song_id = result_json
                        .get("ingested_song_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let reply_markdown = result_json
                        .get("reply_markdown")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();

                    if let Err(e) = store
                        .transition_wish(
                            wish_id,
                            WISH_STATUS_DONE,
                            None,
                            None,
                            ingested_song_id.as_deref(),
                            Some(&reply_markdown),
                        )
                        .await
                    {
                        tracing::warn!("failed to mark timed-out wish as done: {e}");
                    }
                    send_done_notification(
                        email_notifier.as_ref(),
                        &wish,
                        ingested_song_id.as_deref(),
                        &reply_markdown,
                    )
                    .await;
                    let _ = store
                        .finalize_ai_run(
                            &run_id,
                            WISH_AI_RUN_STATUS_SUCCESS,
                            None,
                            None,
                            Some(&reply_markdown),
                        )
                        .await;
                    if config.cleanup_result_file_on_success {
                        let _ = tokio::fs::remove_file(&result_path).await;
                    }
                    return Ok(());
                }
            }

            let _ = store
                .finalize_ai_run(&run_id, WISH_AI_RUN_STATUS_FAILED, None, Some(&reason), None)
                .await;
            mark_wish_failed(&store, wish_id, reason).await;
            return Ok(());
        },
    };

    let result_json = match read_result_json(&run_output.result_file_path).await {
        Ok(j) => j,
        Err(err) => {
            let reason = format!(
                "music wish result file invalid: {err} path={} exit_code={:?}",
                run_output.result_file_path.display(),
                run_output.exit_code,
            );
            let _ = store
                .finalize_ai_run(
                    &run_id,
                    WISH_AI_RUN_STATUS_FAILED,
                    run_output.exit_code,
                    Some(&reason),
                    None,
                )
                .await;
            mark_wish_failed(&store, wish_id, reason).await;
            return Ok(());
        },
    };

    let ingested_song_id = result_json
        .get("ingested_song_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let reply_markdown = result_json
        .get("reply_markdown")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if let Err(err) = store
        .transition_wish(
            wish_id,
            WISH_STATUS_DONE,
            None,
            None,
            ingested_song_id.as_deref(),
            Some(&reply_markdown),
        )
        .await
    {
        let reason = format!("failed to mark wish done: {err}");
        let _ = store
            .finalize_ai_run(
                &run_id,
                WISH_AI_RUN_STATUS_FAILED,
                run_output.exit_code,
                Some(&reason),
                Some(&reply_markdown),
            )
            .await;
        mark_wish_failed(&store, wish_id, reason).await;
        return Ok(());
    }
    send_done_notification(
        email_notifier.as_ref(),
        &wish,
        ingested_song_id.as_deref(),
        &reply_markdown,
    )
    .await;

    let _ = store
        .finalize_ai_run(
            &run_id,
            WISH_AI_RUN_STATUS_SUCCESS,
            run_output.exit_code,
            None,
            Some(&reply_markdown),
        )
        .await;

    if config.cleanup_result_file_on_success {
        let _ = tokio::fs::remove_file(&run_output.result_file_path).await;
    }

    Ok(())
}

async fn run_wish_runner(
    store: Arc<MusicWishStore>,
    config: &MusicWishWorkerConfig,
    wish: &MusicWishRecord,
    run_id: &str,
) -> Result<RunnerProcessOutput> {
    let sf_cli_path = ensure_fresh_sf_cli_binary(&config.workdir).await?;
    tracing::info!(
        wish_id = wish.wish_id,
        sf_cli_path = %sf_cli_path.display(),
        "resolved fresh sf-cli binary for music wish worker"
    );
    tokio::fs::create_dir_all(&config.result_dir)
        .await
        .with_context(|| {
            format!("failed to ensure music wish result dir {}", config.result_dir.display())
        })?;
    let result_file_path = build_result_file_path(&config.result_dir, &wish.wish_id);

    let payload = WishWorkerPayload {
        wish_id: &wish.wish_id,
        song_name: &wish.song_name,
        artist_hint: wish.artist_hint.as_deref(),
        wish_message: &wish.wish_message,
        music_db_path: &config.music_db_path,
        sf_cli_path: sf_cli_path.display().to_string(),
        skill_path: config.skill_path.display().to_string(),
    };

    let mut command = Command::new(&config.runner_program);
    command.args(&config.runner_args);
    command.current_dir(&config.workdir);
    command.env("MUSIC_WISH_SKILL_PATH", &config.skill_path);
    command.env("MUSIC_DB_PATH", &config.music_db_path);
    command.env("SF_CLI_PATH", &sf_cli_path);
    command.env("MUSIC_WISH_RESULT_DIR", &config.result_dir);
    command.env("MUSIC_WISH_RESULT_PATH", &result_file_path);
    static_flow_worker_runtime::run(
        command,
        &payload,
        result_file_path,
        Duration::from_secs(config.timeout_seconds),
        |chunk| {
            store.append_ai_run_chunk(NewMusicWishAiRunChunkInput {
                chunk_id: format!("{run_id}-{}", chunk.batch_index),
                run_id: run_id.to_owned(),
                wish_id: wish.wish_id.clone(),
                stream: chunk.stream.to_owned(),
                batch_index: chunk.batch_index,
                content: chunk.content,
            })
        },
    )
    .await
}

fn build_result_file_path(result_dir: &Path, wish_id: &str) -> PathBuf {
    let safe = sanitize_id_for_path(wish_id);
    result_dir.join(format!("wish-{safe}.json"))
}

async fn mark_wish_failed(store: &MusicWishStore, wish_id: &str, message: String) {
    let _ = store
        .transition_wish(wish_id, WISH_STATUS_FAILED, None, Some(&message), None, None)
        .await;
}

// The local launchers export CARGO_TARGET_DIR. Cargo resolves a relative
// target directory against the working directory of the build command.
fn cli_target_dir(workdir: &Path, configured: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = configured.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(workdir.join(path));
    }
    if cfg!(target_os = "macos") {
        return Ok(env::home_dir()
            .context("missing home directory for sf-cli builds")?
            .join("static-flow-data/cargo-target/static_flow"));
    }
    if Path::new("/mnt/wsl/data4tb").is_dir() {
        return Ok(PathBuf::from("/mnt/wsl/data4tb/static-flow-data/cargo-target/static_flow"));
    }
    Ok(workdir.join("target"))
}

/// Check the CLI in the shared host profile. The backend manifest participates
/// in feature resolution even when only the CLI binary is requested.
async fn ensure_fresh_sf_cli_binary(workdir: &Path) -> Result<PathBuf> {
    let target = env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    let target = cli_target_dir(&workdir.canonicalize()?, target.as_deref())?;
    let binary_path = target.join("release-backend/sf-cli");
    let repo_relative_paths = [
        "crates/cli",
        "crates/import",
        "crates/table-admin",
        "crates/table-maintenance",
        "crates/content-store",
        "crates/interactive-store",
        "crates/workflow-store",
        "crates/music-store",
        "crates/gateway-archive",
        "crates/shared",
        "crates/store",
        "crates/lance-storage",
        "crates/backend/Cargo.toml",
        "scripts/build_host.sh",
        "scripts/ci_rust_toolchain_channel.sh",
        "crates/embedding",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "deps/lance",
        "deps/lancedb",
        "deps/jieba-rs",
    ];
    let latest_commit_epoch =
        latest_relevant_git_commit_epoch(workdir, &repo_relative_paths).await?;
    let dirty = git_has_relevant_changes(workdir, &repo_relative_paths).await?;
    let build_epoch = binary_build_epoch_seconds(&binary_path)?;

    let needs_rebuild = dirty || build_epoch.is_none_or(|epoch| epoch < latest_commit_epoch);
    if needs_rebuild {
        tracing::warn!(
            dirty,
            latest_commit_epoch,
            build_epoch,
            binary_path = %binary_path.display(),
            "sf-cli binary is stale relative to current checkout; rebuilding before music wish write"
        );
        build_sf_cli(workdir, &target).await?;
    } else {
        tracing::info!(
            latest_commit_epoch,
            build_epoch,
            binary_path = %binary_path.display(),
            "sf-cli binary is fresh enough for music wish worker"
        );
    }

    if !binary_path.is_file() {
        anyhow::bail!(
            "sf-cli release binary still missing after freshness check: {}",
            binary_path.display()
        );
    }
    binary_path
        .canonicalize()
        .with_context(|| format!("failed to canonicalize {}", binary_path.display()))
}

async fn latest_relevant_git_commit_epoch(workdir: &Path, paths: &[&str]) -> Result<i64> {
    let args = ["log", "-1", "--format=%ct", "--"]
        .into_iter()
        .chain(paths.iter().copied())
        .collect::<Vec<_>>();
    let output =
        run_capture_command(workdir, "git", &args, "read latest relevant git commit").await?;
    output
        .trim()
        .parse::<i64>()
        .with_context(|| format!("failed to parse git commit timestamp from `{output}`"))
}

async fn git_has_relevant_changes(workdir: &Path, paths: &[&str]) -> Result<bool> {
    let args = ["status", "--porcelain", "--"]
        .into_iter()
        .chain(paths.iter().copied())
        .collect::<Vec<_>>();
    let output =
        run_capture_command(workdir, "git", &args, "check sf-cli source dirtiness").await?;
    Ok(!output.trim().is_empty())
}

fn binary_build_epoch_seconds(path: &Path) -> Result<Option<i64>> {
    if !path.is_file() {
        return Ok(None);
    }
    let modified = std::fs::metadata(path)
        .with_context(|| format!("read metadata for {}", path.display()))?
        .modified()
        .with_context(|| format!("read mtime for {}", path.display()))?;
    Ok(Some(system_time_to_epoch_seconds(modified)?))
}

fn system_time_to_epoch_seconds(value: SystemTime) -> Result<i64> {
    let duration = value
        .duration_since(UNIX_EPOCH)
        .context("system clock is earlier than unix epoch")?;
    Ok(duration.as_secs() as i64)
}

async fn run_capture_command(
    workdir: &Path,
    program: &str,
    args: &[&str],
    purpose: &str,
) -> Result<String> {
    let output = tokio::process::Command::new(program)
        .args(args)
        .current_dir(workdir)
        .output()
        .await
        .with_context(|| format!("failed to spawn `{program}` while trying to {purpose}"))?;
    ensure_success_status(program, args, &output.status, &output.stderr, purpose)?;
    String::from_utf8(output.stdout)
        .with_context(|| format!("`{program}` stdout was not utf-8 while trying to {purpose}"))
}

async fn build_sf_cli(workdir: &Path, target: &Path) -> Result<()> {
    let args = ["scripts/build_host.sh", "cli", "--release"];
    let output = Command::new("bash")
        .args(args)
        .env("CARGO_TARGET_DIR", target)
        .current_dir(workdir)
        .output()
        .await
        .context("failed to start the shared CLI build for the music wish worker")?;
    ensure_success_status(
        "bash",
        &args,
        &output.status,
        &output.stderr,
        "rebuild sf-cli for music wish worker",
    )
}

fn ensure_success_status(
    program: &str,
    args: &[&str],
    status: &ExitStatus,
    stderr: &[u8],
    purpose: &str,
) -> Result<()> {
    if status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(stderr);
    anyhow::bail!(
        "`{program} {}` failed while trying to {purpose}: status={status} stderr={stderr}",
        args.join(" ")
    );
}

async fn send_done_notification(
    notifier: Option<&Arc<EmailNotifier>>,
    wish: &MusicWishRecord,
    ingested_song_id: Option<&str>,
    reply_markdown: &str,
) {
    let Some(notifier) = notifier else {
        return;
    };
    let Some(requester_email) = wish.requester_email.as_deref() else {
        return;
    };

    let play_url = match (wish.frontend_page_url.as_deref(), ingested_song_id) {
        (Some(frontend_page_url), Some(song_id)) => {
            match build_music_player_url(frontend_page_url, song_id) {
                Ok(url) => Some(url),
                Err(err) => {
                    tracing::warn!(
                        "failed to build play URL for done wish {}: {}",
                        wish.wish_id,
                        err
                    );
                    None
                },
            }
        },
        _ => None,
    };

    let mut done_wish = wish.clone();
    done_wish.status = WISH_STATUS_DONE.to_string();
    done_wish.ingested_song_id = ingested_song_id.map(str::to_string);
    done_wish.ai_reply = Some(reply_markdown.to_string());
    done_wish.requester_email = Some(requester_email.to_string());

    if let Err(err) = notifier
        .send_user_wish_done_notification(&done_wish, play_url.as_deref())
        .await
    {
        tracing::warn!("failed to send done notification email for wish {}: {}", wish.wish_id, err);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn worker_follows_external_and_relative_cargo_targets() -> Result<()> {
        let root = tempfile::tempdir()?;
        let checkout = root.path().join("checkout");
        let external = root.path().join("build artifacts");
        assert_eq!(cli_target_dir(&checkout, Some(&external))?, external);
        assert_eq!(
            cli_target_dir(&checkout, Some(Path::new("local artifacts")))?,
            checkout.join("local artifacts")
        );
        assert_eq!(
            cli_target_dir(&checkout, None)?,
            cli_target_dir(&checkout, Some(Path::new("")))?
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            cli_target_dir(&checkout, None)?,
            env::home_dir()
                .context("expected a home directory on macOS")?
                .join("static-flow-data/cargo-target/static_flow")
        );

        #[cfg(unix)]
        {
            std::fs::create_dir_all(checkout.join("scripts"))?;
            let build = checkout.join("scripts/build_host.sh");
            std::fs::write(
                &build,
                r#"set -eu
[[ "$1" == cli && "$2" == --release && "$#" == 2 ]]
mkdir -p "$CARGO_TARGET_DIR/release-backend"
touch "$CARGO_TARGET_DIR/release-backend/sf-cli"
"#,
            )?;
            build_sf_cli(&checkout, &external).await?;
            assert!(external.join("release-backend/sf-cli").is_file());
            std::fs::write(build, "exit 1")?;
            assert!(build_sf_cli(&checkout, &external).await.is_err());
        }
        Ok(())
    }
}
