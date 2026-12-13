//! Shared subprocess and file lifecycle for publishing workers.
//!
//! The worker chooses the command and maps diagnostic chunks to its own store.
//! No spawned pump owns a pipe after the request finishes or is cancelled.

use std::{
    future::Future,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicI32, Ordering},
    time::Duration,
};

use anyhow::{Context, Result};
use serde::Serialize;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader},
    process::Command,
    time::timeout,
};

const MAX_LOG_SEGMENTS: usize = 4096;
const MAX_LOG_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SEGMENT_BYTES: usize = 64 * 1024;
const MAX_RESULT_BYTES: u64 = 8 * 1024 * 1024;

/// Deadline elapsed. A worker may still validate a result already on disk.
#[derive(Debug, thiserror::Error)]
#[error("worker runner timed out")]
pub struct RunnerTimeout;

/// One ordered diagnostic segment, emitted while the process is running.
pub struct RunChunk {
    /// Unique index across stdout and stderr for this run.
    pub batch_index: i32,
    /// Standard output or standard error channel.
    pub stream: &'static str,
    /// UTF-8 text without the line ending.
    pub content: String,
}

/// Exit status, bounded diagnostics and the worker's result location.
#[derive(Debug)]
pub struct RunnerProcessOutput {
    /// The process returned a successful exit code.
    pub success: bool,
    /// Absent if the process was terminated by a signal.
    pub exit_code: Option<i32>,
    /// Captured standard output.
    pub stdout: String,
    /// Captured standard error.
    pub stderr: String,
    /// The caller must validate and consume this file separately.
    pub result_file_path: PathBuf,
}

/// Append a private, per-run JSON file as the last command argument.
/// Poll both pipes and the child under one deadline. Dropping this future kills
/// the child and removes the temporary payload, including on early I/O errors.
pub async fn run<F, Fut, T>(
    mut command: Command,
    payload: &impl Serialize,
    result_file_path: PathBuf,
    deadline: Duration,
    emit: F,
) -> Result<RunnerProcessOutput>
where
    F: Fn(RunChunk) -> Fut + Sync,
    Fut: Future<Output = Result<T>> + Send,
{
    match tokio::fs::remove_file(&result_file_path).await {
        Ok(()) => {},
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {},
        Err(err) => {
            return Err(err)
                .with_context(|| format!("remove stale result {}", result_file_path.display()))
        },
    }
    let payload_file = tempfile::Builder::new()
        .prefix("staticflow-worker-")
        .suffix(".json")
        .tempfile()
        .context("create worker payload")?
        .into_temp_path();
    let json = serde_json::to_vec(payload).context("encode worker payload")?;
    tokio::fs::write(&payload_file, json)
        .await
        .context("write worker payload")?;
    let mut child = command
        .arg(payload_file.as_os_str())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("start worker runner")?;
    let stdout = child.stdout.take().context("missing runner stdout")?;
    let stderr = child.stderr.take().context("missing runner stderr")?;
    let sequence = AtomicI32::new(0);
    let job = async {
        tokio::try_join!(
            async { child.wait().await.context("wait for worker runner") },
            pump(stdout, "stdout", &sequence, &emit),
            pump(stderr, "stderr", &sequence, &emit),
        )
    };
    let (status, stdout, stderr) = match timeout(deadline, job).await {
        Ok(result) => result?,
        Err(_) => {
            let _ = child.kill().await;
            return Err(RunnerTimeout.into());
        },
    };
    Ok(RunnerProcessOutput {
        success: status.success(),
        exit_code: status.code(),
        stdout,
        stderr,
        result_file_path,
    })
}

async fn pump<F, Fut, T>(
    reader: impl AsyncRead + Unpin,
    stream: &'static str,
    sequence: &AtomicI32,
    emit: &F,
) -> Result<String>
where
    F: Fn(RunChunk) -> Fut,
    Fut: Future<Output = Result<T>>,
{
    // Limit bytes before splitting into lines. A child can write arbitrarily
    // long lines or split a UTF-8 sequence at the diagnostic cutoff.
    let mut reader = BufReader::new(reader.take(MAX_LOG_BYTES + 1));
    let mut collected = String::new();
    let mut buffer = Vec::new();
    let mut emitted = 0;
    loop {
        buffer.clear();
        if reader
            .read_until(b'\n', &mut buffer)
            .await
            .context("read worker pipe")?
            == 0
        {
            break;
        }
        if reader.get_ref().limit() == 0 {
            // Results come from a separate file. Drain excess diagnostics so
            // the runner can make progress even with a full pipe.
            let mut tail = reader.into_inner().into_inner();
            tokio::io::copy(&mut tail, &mut tokio::io::sink()).await?;
            collected.push_str("\n[worker log truncated]");
            tracing::warn!(stream, "worker diagnostic limit reached");
            break;
        }
        let text = std::str::from_utf8(&buffer).context("worker log is not UTF-8")?;
        let line = text.trim_end_matches(['\r', '\n']);
        if stream == "stderr" && line.contains("state db missing rollout path for thread") {
            continue;
        }
        if !collected.is_empty() {
            collected.push('\n');
        }
        collected.push_str(line);
        if emitted >= MAX_LOG_SEGMENTS {
            continue;
        }
        emitted += 1;
        let content = if line.len() > MAX_SEGMENT_BYTES {
            format!("{}…", &line[..line.floor_char_boundary(MAX_SEGMENT_BYTES)])
        } else {
            line.to_owned()
        };
        let chunk = RunChunk {
            batch_index: sequence.fetch_add(1, Ordering::Relaxed),
            stream,
            content,
        };
        if let Err(error) = emit(chunk).await {
            tracing::warn!(stream, %error, "failed to append worker log");
        }
    }
    Ok(collected)
}

/// Require a nonempty UTF-8 result. Check the stream itself so a concurrent
/// writer cannot defeat a size check by extending the file after opening.
pub async fn read_result(path: &Path) -> Result<String> {
    let file = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("open result {}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_RESULT_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .with_context(|| format!("read result {}", path.display()))?;
    anyhow::ensure!(
        bytes.len() as u64 <= MAX_RESULT_BYTES,
        "worker result exceeds {MAX_RESULT_BYTES} bytes"
    );
    let result = String::from_utf8(bytes).context("worker result is not UTF-8")?;
    anyhow::ensure!(!result.trim().is_empty(), "empty worker result at {}", path.display());
    Ok(result)
}

/// Read a size-limited JSON result for domain validation by the caller.
pub async fn read_result_json(path: &Path) -> Result<serde_json::Value> {
    serde_json::from_str(&read_result(path).await?)
        .with_context(|| format!("invalid JSON result at {}", path.display()))
}

/// Preserve the existing on-disk identifier format for worker results.
pub fn sanitize_id_for_path(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "unknown".to_string()
    } else {
        out
    }
}

/// Accept the boolean values used by the worker environment flags.
pub fn parse_bool_env(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "y" | "on")
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[tokio::test]
    async fn worker_lifecycle_isolates_payloads_pipes_and_stale_results() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let result = dir.path().join("result.json");
        tokio::fs::write(&result, b"stale").await?;
        let chunks = Mutex::new(Vec::new());
        let mut command = Command::new("sh");
        command
            .args([
                "-c",
                r#"test -s "$1" || exit 1
            printf '%s\n' "$1"
            printf 'diagnostic\n' >&2
            cat "$1" > "$RESULT""#,
                "worker",
            ])
            .env("RESULT", &result);
        let payload = serde_json::json!({"id": 1});
        let output = run(command, &payload, result.clone(), Duration::from_secs(5), |chunk| {
            chunks.lock().expect("chunk buffer").push(chunk.batch_index);
            std::future::ready(Ok(()))
        })
        .await?;
        assert!(output.success && !output.stdout.is_empty());
        assert!(!Path::new(&output.stdout).exists());
        assert_eq!(output.stderr, "diagnostic");
        assert_eq!(chunks.into_inner().expect("chunk buffer"), [0, 1]);
        assert_eq!(read_result_json(&result).await?, payload);

        let mut slow = Command::new("sh");
        slow.args(["-c", "exec sleep 5", "worker"]);
        let error = run(slow, &payload, result.clone(), Duration::from_millis(100), |_| {
            std::future::ready(Ok(()))
        })
        .await
        .expect_err("deadline");
        assert!(error.is::<RunnerTimeout>());
        assert!(!result.exists());
        let oversized = tokio::fs::File::create(&result).await?;
        oversized.set_len(MAX_RESULT_BYTES + 1).await?;
        assert!(read_result(&result).await.is_err());
        Ok(())
    }
}
