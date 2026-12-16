use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use nigito_core::{
    CancellationToken, CoreError, CoreResult, GitRemotePort, ProgressCallback, PullStrategy,
    PushMode, RemoteProgress, RepositoryTab,
};
use nigito_security::{
    EphemeralAskpassSession, OsSecretStore, RemoteFailureKind, SshKeyManager,
    build_git_ssh_command, classify_remote_stderr, extract_https_host, redact_url_credentials,
};

use crate::command::{extract_stderr, run_git};
use crate::validate_local_git_repository;

/// Validates a Git remote alias or ref name to block leading `-` flag injection.
fn validate_safe_token<'a>(value: &'a str, label: &str) -> CoreResult<&'a str> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(CoreError::SecurityBlocked(format!(
            "invalid {label}: cannot be empty or start with '-'"
        )));
    }
    Ok(trimmed)
}

/// Validates a remote URL: blocks leading `-` and rejects plaintext credentials embedded in HTTPS URLs.
fn validate_remote_url(url: &str) -> CoreResult<&str> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(CoreError::SecurityBlocked(
            "invalid remote URL (cannot be empty or start with '-')".to_string(),
        ));
    }
    if let Some(rest) = trimmed.strip_prefix("https://") {
        let authority = rest.split('/').next().unwrap_or_default();
        if let Some((userinfo, _)) = authority.split_once('@')
            && userinfo.contains(':')
        {
            return Err(CoreError::SecurityBlocked(
                "refusing HTTPS URL with embedded password/token; store PAT in NiGiTo Keyring instead"
                    .to_string(),
            ));
        }
    }
    Ok(trimmed)
}

/// Resolves a remote's configured fetch URL for HTTPS PAT / SSH host-key diagnostics.
fn lookup_remote_url(repo_path: &Path, remote_name: &str) -> Option<String> {
    let out = run_git(repo_path, &["remote", "get-url", "--", remote_name]).ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Remote Git operations adapter backed by sanitized `git` subprocesses,
/// supporting SSH (`ssh-agent` + `StrictHostKeyChecking=yes`), HTTPS PATs via
/// ephemeral `0700` Unix-socket `GIT_ASKPASS`, progress streaming, and live cancellation.
#[derive(Debug, Clone)]
pub struct SanitizedGitRemote {
    secret_store: Arc<OsSecretStore>,
    askpass_exe: PathBuf,
    ssh_identity_file: Option<PathBuf>,
}

impl Default for SanitizedGitRemote {
    fn default() -> Self {
        Self::new(Arc::new(OsSecretStore::new()))
    }
}

impl SanitizedGitRemote {
    #[must_use]
    pub fn new(secret_store: Arc<OsSecretStore>) -> Self {
        let askpass_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("nigito"));
        Self {
            secret_store,
            askpass_exe,
            ssh_identity_file: None,
        }
    }

    #[must_use]
    pub fn with_askpass_executable(mut self, exe: PathBuf) -> Self {
        self.askpass_exe = exe;
        self
    }

    #[must_use]
    pub fn with_ssh_identity_file(mut self, identity_file: Option<PathBuf>) -> Self {
        self.ssh_identity_file = identity_file.filter(|p| p.is_file());
        self
    }

    #[must_use]
    pub fn secret_store(&self) -> &Arc<OsSecretStore> {
        &self.secret_store
    }

    fn prepare_auth_and_ssh(
        &self,
        remote_url: Option<&str>,
    ) -> CoreResult<(Option<EphemeralAskpassSession>, Option<String>)> {
        if let Some(url) = remote_url
            && let Some(host) = extract_https_host(url)
        {
            if let Some((username, pat)) = self.secret_store.retrieve_host_credentials(&host)? {
                let session =
                    EphemeralAskpassSession::start(self.askpass_exe.clone(), username, pat)?;
                return Ok((Some(session), None));
            }
            return Ok((None, None));
        }

        // SSH or local remote: check if an explicit SSH identity key is bound.
        if let Some(ref key_path) = self.ssh_identity_file {
            if let Some(passphrase) =
                SshKeyManager::retrieve_key_passphrase(&self.secret_store, key_path)?
            {
                let session = EphemeralAskpassSession::start(
                    self.askpass_exe.clone(),
                    String::new(),
                    passphrase,
                )?;
                let ssh_cmd = build_git_ssh_command(key_path, true)?;
                return Ok((Some(session), Some(ssh_cmd)));
            }
            let ssh_cmd = build_git_ssh_command(key_path, false)?;
            return Ok((None, Some(ssh_cmd)));
        }

        Ok((None, None))
    }

    fn run_cancellable_remote(
        &self,
        working_dir: Option<&Path>,
        operation: &str,
        remote_url: Option<&str>,
        args: &[&str],
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }

        // Hold ephemeral askpass session alive strictly for the duration of this child process.
        let (askpass_guard, custom_ssh_cmd) = self.prepare_auth_and_ssh(remote_url)?;

        let mut cmd = Command::new("git");
        if let Some(dir) = working_dir {
            cmd.current_dir(dir);
        }

        cmd.env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never");

        if let Some(ssh_cmd) = custom_ssh_cmd {
            cmd.env("GIT_SSH_COMMAND", ssh_cmd);
        } else if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            cmd.env(
                "GIT_SSH_COMMAND",
                "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes",
            );
        }

        if let Some(ref session) = askpass_guard {
            for (k, v) in session.git_env_pairs() {
                cmd.env(k, v);
            }
        }

        cmd.args(["-c", "core.quotepath=false", "-c", "color.ui=never"])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|err| CoreError::RemoteFailed {
            operation: operation.to_string(),
            reason: format!("failed to spawn git: {err}"),
        })?;

        let stderr_pipe = child.stderr.take();
        let progress_cb = on_progress.clone();
        let stderr_collector = thread::spawn(move || {
            let mut collected = String::new();
            let Some(pipe) = stderr_pipe else {
                return collected;
            };
            let mut reader = BufReader::new(pipe);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                // Git progress lines terminate with '\r' or '\n'.
                let bytes = match read_until_cr_or_lf(&mut reader, &mut buf) {
                    Ok(n) => n,
                    Err(_) => break,
                };
                if bytes == 0 {
                    break;
                }
                let line = redact_url_credentials(String::from_utf8_lossy(&buf).trim());
                if line.is_empty() {
                    continue;
                }
                if let Some(ref cb) = progress_cb {
                    cb(RemoteProgress {
                        phase: line.clone(),
                        completed: 0,
                        total: None,
                    });
                }
                if !collected.is_empty() {
                    collected.push('\n');
                }
                collected.push_str(&line);
            }
            collected
        });

        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stderr_collector.join();
                return Err(CoreError::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(exit)) => break exit,
                Ok(None) => thread::sleep(Duration::from_millis(35)),
                Err(err) => {
                    let _ = child.kill();
                    let _ = stderr_collector.join();
                    return Err(CoreError::RemoteFailed {
                        operation: operation.to_string(),
                        reason: format!("process wait failed: {err}"),
                    });
                }
            }
        };

        let stderr_text = stderr_collector.join().unwrap_or_default();
        drop(askpass_guard);

        if status.success() {
            return Ok(());
        }

        match classify_remote_stderr(&stderr_text, remote_url) {
            RemoteFailureKind::HostKeyVerificationRequired { host, detail } => {
                Err(CoreError::HostKeyVerificationRequired {
                    host,
                    fingerprint: detail,
                })
            }
            RemoteFailureKind::AuthenticationFailed { host } => {
                Err(CoreError::AuthenticationRequired { host })
            }
            RemoteFailureKind::Other(reason) => Err(CoreError::RemoteFailed {
                operation: operation.to_string(),
                reason: if reason.is_empty() {
                    format!("git {operation} exited with status {status}")
                } else {
                    reason
                },
            }),
        }
    }
}

fn read_until_cr_or_lf<R: BufRead>(reader: &mut R, out: &mut Vec<u8>) -> std::io::Result<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\r' || b == b'\n') {
            out.extend_from_slice(&available[..=pos]);
            let consumed = pos + 1;
            reader.consume(consumed);
            total += consumed;
            return Ok(total);
        }
        let len = available.len();
        out.extend_from_slice(available);
        reader.consume(len);
        total += len;
    }
}

impl GitRemotePort for SanitizedGitRemote {
    fn clone_repo(
        &self,
        url: &str,
        destination: &Path,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<RepositoryTab> {
        let safe_url = validate_remote_url(url)?;
        let dest_str = destination.to_string_lossy();
        let args = ["clone", "--progress", "--", safe_url, &dest_str];

        self.run_cancellable_remote(None, "clone", Some(safe_url), &args, cancel, on_progress)?;
        validate_local_git_repository(destination)
    }

    fn fetch(
        &self,
        repo_path: &Path,
        remote: Option<&str>,
        prune: bool,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()> {
        let mut args = vec!["fetch", "--progress"];
        if prune {
            args.push("--prune");
        }
        let remote_url = if let Some(name) = remote {
            let safe_remote = validate_safe_token(name, "remote name")?;
            args.push("--");
            args.push(safe_remote);
            lookup_remote_url(repo_path, safe_remote)
        } else {
            args.push("--all");
            lookup_remote_url(repo_path, "origin")
        };

        self.run_cancellable_remote(
            Some(repo_path),
            "fetch",
            remote_url.as_deref(),
            &args,
            cancel,
            on_progress,
        )
    }

    fn pull(
        &self,
        repo_path: &Path,
        remote: &str,
        branch: &str,
        strategy: PullStrategy,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()> {
        let safe_remote = validate_safe_token(remote, "remote name")?;
        let safe_branch = validate_safe_token(branch, "branch name")?;
        let strategy_flag = match strategy {
            PullStrategy::Merge => "--no-rebase",
            PullStrategy::Rebase => "--rebase",
            PullStrategy::FastForwardOnly => "--ff-only",
        };
        let remote_url = lookup_remote_url(repo_path, safe_remote);
        let args = [
            "pull",
            "--progress",
            strategy_flag,
            "--",
            safe_remote,
            safe_branch,
        ];

        self.run_cancellable_remote(
            Some(repo_path),
            "pull",
            remote_url.as_deref(),
            &args,
            cancel,
            on_progress,
        )
    }

    fn push(
        &self,
        repo_path: &Path,
        remote: &str,
        branch: &str,
        mode: PushMode,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()> {
        let safe_remote = validate_safe_token(remote, "remote name")?;
        let safe_branch = validate_safe_token(branch, "branch name")?;
        let remote_url = lookup_remote_url(repo_path, safe_remote);

        let mut args = vec!["push", "--progress"];
        match mode {
            PushMode::Normal => {}
            PushMode::SetUpstream => args.push("--set-upstream"),
            PushMode::ForceWithLease => args.push("--force-with-lease"),
        }
        args.extend_from_slice(&["--", safe_remote, safe_branch]);

        self.run_cancellable_remote(
            Some(repo_path),
            "push",
            remote_url.as_deref(),
            &args,
            cancel,
            on_progress,
        )
    }

    fn add_remote(&self, repo_path: &Path, name: &str, url: &str) -> CoreResult<()> {
        let safe_name = validate_safe_token(name, "remote name")?;
        let safe_url = validate_remote_url(url)?;
        let output = run_git(repo_path, &["remote", "add", "--", safe_name, safe_url])?;
        if !output.status.success() {
            return Err(CoreError::RemoteFailed {
                operation: "remote add".to_string(),
                reason: redact_url_credentials(&extract_stderr(&output)),
            });
        }
        Ok(())
    }

    fn remove_remote(&self, repo_path: &Path, name: &str) -> CoreResult<()> {
        let safe_name = validate_safe_token(name, "remote name")?;
        let output = run_git(repo_path, &["remote", "remove", "--", safe_name])?;
        if !output.status.success() {
            return Err(CoreError::RemoteFailed {
                operation: "remote remove".to_string(),
                reason: redact_url_credentials(&extract_stderr(&output)),
            });
        }
        Ok(())
    }

    fn delete_remote_branch(
        &self,
        repo_path: &Path,
        remote: &str,
        branch: &str,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()> {
        let safe_remote = validate_safe_token(remote, "remote name")?;
        let safe_branch = validate_safe_token(branch, "branch name")?;
        let remote_url = lookup_remote_url(repo_path, safe_remote);
        let args = [
            "push",
            "--progress",
            "--delete",
            "--",
            safe_remote,
            safe_branch,
        ];

        self.run_cancellable_remote(
            Some(repo_path),
            "delete remote branch",
            remote_url.as_deref(),
            &args,
            cancel,
            on_progress,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("nigito-remote-test-{tag}-{nanos}"))
    }

    #[test]
    fn blocks_flag_injection_and_embedded_https_tokens() {
        let adapter = SanitizedGitRemote::default();
        let dummy = Path::new("/tmp");
        assert!(adapter.add_remote(dummy, "-oProxy", "https://github.com/a/b.git").is_err());
        assert!(adapter.add_remote(dummy, "origin", "--upload-pack=evil").is_err());
        assert!(
            adapter
                .add_remote(
                    dummy,
                    "origin",
                    "https://user:ghp_leaked_token@github.com/org/repo.git"
                )
                .is_err()
        );
    }

    #[test]
    fn clones_pushes_fetches_pulls_and_manages_remotes_end_to_end() {
        let root = temp_dir("e2e");
        let bare = root.join("remote.git");
        let seed = root.join("seed");
        let cloned = root.join("cloned");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::create_dir_all(&seed).unwrap();

        assert!(
            Command::new("git")
                .current_dir(&bare)
                .args(["init", "--bare", "-b", "develop"])
                .status()
                .unwrap()
                .success()
        );

        let run_seed = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .current_dir(&seed)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        run_seed(&["init", "-b", "develop"]);
        run_seed(&["config", "user.name", "Seed"]);
        run_seed(&["config", "user.email", "seed@nigito.dev"]);
        std::fs::write(seed.join("hello.txt"), "v1\n").unwrap();
        run_seed(&["add", "hello.txt"]);
        run_seed(&["commit", "-m", "chore: seed"]);

        let adapter = SanitizedGitRemote::default();
        let bare_url = bare.to_string_lossy().into_owned();
        adapter.add_remote(&seed, "origin", &bare_url).unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        adapter
            .push(
                &seed,
                "origin",
                "develop",
                PushMode::SetUpstream,
                Arc::clone(&cancel),
                None,
            )
            .unwrap();

        // Clone into a second working copy.
        let tab = adapter
            .clone_repo(&bare_url, &cloned, Arc::clone(&cancel), None)
            .unwrap();
        assert_eq!(tab.display_name, "cloned");
        assert_eq!(
            std::fs::read_to_string(cloned.join("hello.txt")).unwrap(),
            "v1\n"
        );

        // Push a new commit from `seed` and fetch + pull it into `cloned`.
        std::fs::write(seed.join("hello.txt"), "v2\n").unwrap();
        run_seed(&["add", "hello.txt"]);
        run_seed(&["commit", "-m", "feat: v2"]);
        adapter
            .push(
                &seed,
                "origin",
                "develop",
                PushMode::Normal,
                Arc::clone(&cancel),
                None,
            )
            .unwrap();

        adapter
            .fetch(&cloned, Some("origin"), true, Arc::clone(&cancel), None)
            .unwrap();
        adapter
            .pull(
                &cloned,
                "origin",
                "develop",
                PullStrategy::FastForwardOnly,
                Arc::clone(&cancel),
                None,
            )
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(cloned.join("hello.txt")).unwrap(),
            "v2\n"
        );

        // Pre-cancelled token aborts immediately.
        let cancelled = Arc::new(AtomicBool::new(true));
        assert!(matches!(
            adapter.fetch(&cloned, Some("origin"), false, cancelled, None),
            Err(CoreError::Cancelled)
        ));

        let _ = std::fs::remove_dir_all(&root);
    }
}
