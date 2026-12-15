use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::Command;

use nigito_core::{CoreError, CoreResult};

/// Classifies remote stderr failures to distinguish SSH `known_hosts` verification
/// and HTTPS authentication failures from generic Git transport errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteFailureKind {
    HostKeyVerificationRequired { host: String, detail: String },
    AuthenticationFailed { host: String },
    Other(String),
}

/// Validates that a hostname contains only safe DNS/IP characters and never starts with `-`.
#[must_use]
pub fn is_safe_hostname(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

/// Extracts an SSH hostname from URLs like `git@github.com:org/repo.git` or `ssh://git@host/path`.
#[must_use]
pub fn extract_ssh_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let authority = rest.split('/').next()?;
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        let host = host_port.split(':').next()?.trim();
        return is_safe_hostname(host).then(|| host.to_ascii_lowercase());
    }
    if !trimmed.contains("://")
        && let Some((left, _)) = trimmed.split_once(':')
    {
        let host = left.rsplit_once('@').map_or(left, |(_, h)| h).trim();
        return is_safe_hostname(host).then(|| host.to_ascii_lowercase());
    }
    None
}

/// Inspects sanitized `git` remote stderr and classifies SSH host-key or HTTPS auth issues.
#[must_use]
pub fn classify_remote_stderr(stderr: &str, remote_url: Option<&str>) -> RemoteFailureKind {
    let lower = stderr.to_ascii_lowercase();
    let fallback_host = remote_url
        .and_then(|u| crate::vault::extract_https_host(u).or_else(|| extract_ssh_host(u)))
        .unwrap_or_else(|| "remote-host".to_string());

    if lower.contains("host key verification failed")
        || lower.contains("remote host identification has changed")
        || lower.contains("authenticity of host")
    {
        return RemoteFailureKind::HostKeyVerificationRequired {
            host: fallback_host,
            detail: stderr.lines().next().unwrap_or("SSH host key untrusted").to_string(),
        };
    }

    if lower.contains("authentication failed")
        || lower.contains("terminal prompts disabled")
        || lower.contains("could not read username")
        || lower.contains("permission denied (publickey")
        || lower.contains("401")
        || lower.contains("403")
    {
        return RemoteFailureKind::AuthenticationFailed {
            host: fallback_host,
        };
    }

    RemoteFailureKind::Other(stderr.to_string())
}

/// Scans an SSH server's public host keys via `ssh-keyscan` and appends them to `~/.ssh/known_hosts`
/// ONLY when explicitly invoked by user confirmation in the UI.
pub fn trust_and_append_ssh_host_key(host: &str) -> CoreResult<String> {
    if !is_safe_hostname(host) {
        return Err(CoreError::SecurityBlocked(format!(
            "refusing unsafe SSH hostname '{host}'"
        )));
    }

    let scan = Command::new("ssh-keyscan")
        .args(["-T", "5", "--", host])
        .output()
        .map_err(|err| CoreError::SecurityBlocked(format!("failed to run ssh-keyscan: {err}")))?;

    if !scan.status.success() || scan.stdout.is_empty() {
        return Err(CoreError::RemoteFailed {
            operation: "ssh-keyscan".to_string(),
            reason: format!("unable to fetch public host key for '{host}'"),
        });
    }

    let keys_text = String::from_utf8_lossy(&scan.stdout).into_owned();
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| CoreError::SecurityBlocked("HOME directory not set".to_string()))?;
    let ssh_dir = home.join(".ssh");
    std::fs::create_dir_all(&ssh_dir)
        .map_err(|err| CoreError::SecurityBlocked(format!("failed to create ~/.ssh: {err}")))?;

    let known_hosts_path = ssh_dir.join("known_hosts");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&known_hosts_path)
        .map_err(|err| CoreError::SecurityBlocked(format!("failed to open known_hosts: {err}")))?;

    file.write_all(keys_text.as_bytes())
        .map_err(|err| CoreError::SecurityBlocked(format!("failed writing known_hosts: {err}")))?;

    Ok(keys_text.lines().next().unwrap_or(host).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_ssh_hosts_and_blocks_flag_injection() {
        assert_eq!(
            extract_ssh_host("git@github.com:org/repo.git").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            extract_ssh_host("ssh://git@ssh.dev.azure.com/v3/org/proj/repo").as_deref(),
            Some("ssh.dev.azure.com")
        );
        assert!(!is_safe_hostname("-oProxyCommand=evil"));
        assert_eq!(extract_ssh_host("git@-evil.host:org/repo.git"), None);
    }

    #[test]
    fn classifies_host_key_and_auth_errors() {
        let hk = classify_remote_stderr(
            "Host key verification failed.\nfatal: Could not read from remote repository.",
            Some("git@github.com:org/private.git"),
        );
        assert!(matches!(
            hk,
            RemoteFailureKind::HostKeyVerificationRequired { host, .. } if host == "github.com"
        ));

        let auth = classify_remote_stderr(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            Some("https://github.com/org/private.git"),
        );
        assert!(matches!(
            auth,
            RemoteFailureKind::AuthenticationFailed { host } if host == "github.com"
        ));
    }
}
