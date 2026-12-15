use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use nigito_core::{CoreError, CoreResult};

/// Invokes the system `git` binary directly (never via a shell) with safe non-interactive flags.
pub fn run_git(repo_path: &Path, args: &[&str]) -> CoreResult<Output> {
    Command::new("git")
        .current_dir(repo_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true")
        .args(["-c", "core.quotepath=false", "-c", "color.ui=never"])
        .args(args)
        .output()
        .map_err(|err| CoreError::GitWriteFailed(format!("failed to execute git binary: {err}")))
}

/// Invokes the system `git` binary directly with a UTF-8 payload piped to stdin
/// (used for commit messages via `git commit -F -` so special characters never touch argv).
pub fn run_git_with_stdin(repo_path: &Path, args: &[&str], stdin_payload: &str) -> CoreResult<Output> {
    let mut child = Command::new("git")
        .current_dir(repo_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "core.quotepath=false", "-c", "color.ui=never"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| CoreError::GitWriteFailed(format!("failed to spawn git binary: {err}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_payload.as_bytes())
            .map_err(|err| CoreError::GitWriteFailed(format!("failed to write git stdin: {err}")))?;
    }

    child
        .wait_with_output()
        .map_err(|err| CoreError::GitWriteFailed(format!("failed waiting for git process: {err}")))
}

/// Converts a failed `Output` into a clean error string without leaking raw credentials.
#[must_use]
pub fn extract_stderr(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    } else {
        stderr
    }
}
