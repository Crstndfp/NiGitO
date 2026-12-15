use std::fs::{DirBuilder, Permissions};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nigito_core::{CoreError, CoreResult, RedactedSecret, SecretStore, SshKeyInfo};

use crate::askpass::EphemeralAskpassSession;
use crate::ssh_guard::{RemoteFailureKind, classify_remote_stderr, is_safe_hostname};
use crate::vault::OsSecretStore;

const SSH_KEY_SECRET_HOST: &str = "ssh-key.nigito.local";

/// Validates a user-chosen SSH key filename stem (`[a-zA-Z0-9._-]`, 1..=64 chars, no leading `.` or `-`).
pub fn validate_key_filename(name: &str) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.starts_with('-')
        || trimmed.starts_with('.')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(CoreError::SecurityBlocked(
            "invalid SSH key name (use 1-64 alphanumeric, '_', '-', or '.' characters)".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Shell-safe single-quote escaping for `GIT_SSH_COMMAND` (since Git invokes `GIT_SSH_COMMAND` via `sh -c`).
pub fn build_git_ssh_command(private_key: &Path, interactive_askpass: bool) -> CoreResult<String> {
    let raw = private_key.to_string_lossy();
    if raw.is_empty() || raw.contains(['\0', '\n', '\r']) {
        return Err(CoreError::SecurityBlocked(
            "invalid SSH private key path".to_string(),
        ));
    }
    let escaped = raw.replace('\'', "'\\''");
    if interactive_askpass {
        Ok(format!(
            "ssh -i '{escaped}' -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes"
        ))
    } else {
        Ok(format!(
            "ssh -i '{escaped}' -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=yes"
        ))
    }
}

/// Extracts a safe `user@host` target from either `"github.com"`, `"git@github.com"`,
/// or an SSH remote URL (`"git@github.com:org/repo.git"` / `"ssh://git@host/org/repo"`).
pub fn normalize_ssh_test_target(input: &str) -> CoreResult<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(CoreError::SecurityBlocked(
            "SSH host cannot be empty or start with '-'".to_string(),
        ));
    }

    let authority = if let Some(rest) = trimmed.strip_prefix("ssh://") {
        rest.split('/').next().unwrap_or(rest)
    } else if !trimmed.contains("://") && trimmed.contains(':') {
        trimmed.split(':').next().unwrap_or(trimmed)
    } else {
        trimmed.split('/').next().unwrap_or(trimmed)
    };

    let (user, host_port) = authority
        .split_once('@')
        .unwrap_or(("git", authority));
    let host = host_port.split(':').next().unwrap_or(host_port).trim();

    if user.is_empty()
        || user.starts_with('-')
        || !user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        || !is_safe_hostname(host)
    {
        return Err(CoreError::SecurityBlocked(format!(
            "unsafe SSH target '{trimmed}'"
        )));
    }

    let norm_host = host.to_ascii_lowercase();
    Ok((format!("{user}@{norm_host}"), norm_host))
}

/// Manages NiGiTo's dedicated SSH key directory (`~/.config/nigito/ssh/`, `0700`)
/// alongside read-only discovery of system keys in `~/.ssh/`.
#[derive(Debug, Clone)]
pub struct SshKeyManager {
    managed_dir: PathBuf,
    system_ssh_dir: Option<PathBuf>,
}

impl SshKeyManager {
    #[must_use]
    pub fn new(managed_dir: PathBuf, system_ssh_dir: Option<PathBuf>) -> Self {
        Self {
            managed_dir,
            system_ssh_dir,
        }
    }

    #[must_use]
    pub fn for_default_locations() -> Self {
        let managed = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            PathBuf::from(xdg).join("nigito").join("ssh")
        } else if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(home).join(".config").join("nigito").join("ssh")
        } else {
            PathBuf::from("nigito-ssh")
        };

        let system = std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(".ssh"));

        Self::new(managed, system)
    }

    #[must_use]
    pub fn managed_dir(&self) -> &Path {
        &self.managed_dir
    }

    fn ensure_managed_dir(&self) -> CoreResult<()> {
        if !self.managed_dir.exists() {
            if let Some(parent) = self.managed_dir.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).map_err(|err| {
                    CoreError::SecurityBlocked(format!("failed to create parent config dir: {err}"))
                })?;
            }
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            builder.create(&self.managed_dir).map_err(|err| {
                CoreError::SecurityBlocked(format!("failed to create 0700 ssh dir: {err}"))
            })?;
        } else {
            std::fs::set_permissions(&self.managed_dir, Permissions::from_mode(0o700)).map_err(
                |err| {
                    CoreError::SecurityBlocked(format!(
                        "failed to enforce 0700 on ssh dir: {err}"
                    ))
                },
            )?;
        }
        Ok(())
    }

    fn secret_key_id(private_key: &Path) -> String {
        private_key
            .canonicalize()
            .unwrap_or_else(|_| private_key.to_path_buf())
            .to_string_lossy()
            .into_owned()
    }

    /// Saves an optional SSH key passphrase in the OS Keyring (`oo7` KWallet / Secret Service).
    pub fn store_key_passphrase(
        secret_store: &OsSecretStore,
        private_key: &Path,
        passphrase: &RedactedSecret,
    ) -> CoreResult<()> {
        let key_id = Self::secret_key_id(private_key);
        if passphrase.is_empty() {
            secret_store.delete_pat(SSH_KEY_SECRET_HOST, &key_id)
        } else {
            secret_store.store_pat(SSH_KEY_SECRET_HOST, &key_id, passphrase)
        }
    }

    /// Retrieves a stored SSH key passphrase from the OS Keyring, if any.
    pub fn retrieve_key_passphrase(
        secret_store: &OsSecretStore,
        private_key: &Path,
    ) -> CoreResult<Option<RedactedSecret>> {
        let key_id = Self::secret_key_id(private_key);
        secret_store.retrieve_pat(SSH_KEY_SECRET_HOST, &key_id)
    }

    /// Discovers SSH keypairs in both `~/.config/nigito/ssh/` (`is_managed = true`)
    /// and `~/.ssh/` (`is_managed = false`).
    pub fn list_keys(&self, secret_store: Option<&OsSecretStore>) -> Vec<SshKeyInfo> {
        let mut out = Vec::new();
        self.scan_dir(&self.managed_dir, true, secret_store, &mut out);
        if let Some(ref sys_dir) = self.system_ssh_dir
            && sys_dir != &self.managed_dir
        {
            self.scan_dir(sys_dir, false, secret_store, &mut out);
        }
        out.sort_by(|a, b| {
            b.is_managed
                .cmp(&a.is_managed)
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    fn scan_dir(
        &self,
        dir: &Path,
        is_managed: bool,
        secret_store: Option<&OsSecretStore>,
        out: &mut Vec<SshKeyInfo>,
    ) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension() else {
                continue;
            };
            if ext != "pub" {
                continue;
            }

            let priv_path = path.with_extension("");
            if !priv_path.is_file() {
                continue;
            }
            let Some(name) = priv_path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };

            let Ok(pub_raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let public_key_openssh = pub_raw.trim().to_string();
            let (fingerprint, algorithm) = Self::read_pubkey_fingerprint(&path);
            let has_stored_passphrase = secret_store
                .and_then(|s| Self::retrieve_key_passphrase(s, &priv_path).ok().flatten())
                .is_some();

            out.push(SshKeyInfo {
                name,
                private_key_path: priv_path,
                public_key_path: path,
                public_key_openssh,
                fingerprint,
                algorithm,
                is_managed,
                has_stored_passphrase,
            });
        }
    }

    fn read_pubkey_fingerprint(pub_path: &Path) -> (String, String) {
        let pub_str = pub_path.to_string_lossy();
        let Ok(output) = Command::new("ssh-keygen")
            .args(["-l", "-f", &pub_str])
            .output()
        else {
            return ("(unknown fingerprint)".to_string(), "SSH".to_string());
        };
        if !output.status.success() {
            return ("(invalid public key)".to_string(), "SSH".to_string());
        }

        let line = String::from_utf8_lossy(&output.stdout).trim().to_string();
        // Format: `256 SHA256:xxxx comment (ED25519)`
        let mut parts = line.split_whitespace();
        let _bits = parts.next();
        let fp = parts.next().unwrap_or(&line).to_string();
        let algo = line
            .rsplit_once('(')
            .and_then(|(_, r)| r.strip_suffix(')'))
            .unwrap_or("SSH")
            .to_string();
        (fp, algo)
    }

    /// Generates a new `ed25519` SSH keypair inside `managed_dir` (`0700` dir, `0600` private key).
    /// If `passphrase` is non-empty, encrypts the key in-place via `EphemeralAskpassSession`
    /// (`SSH_ASKPASS_REQUIRE=force` over `0700` Unix socket — zero passphrase in `argv`!)
    /// and stores the passphrase in `OsSecretStore`.
    pub fn generate_ed25519_key(
        &self,
        key_name: &str,
        comment: &str,
        passphrase: Option<&RedactedSecret>,
        secret_store: Option<&OsSecretStore>,
        askpass_exe: Option<&Path>,
    ) -> CoreResult<SshKeyInfo> {
        let safe_name = validate_key_filename(key_name)?;
        self.ensure_managed_dir()?;

        let priv_path = self.managed_dir.join(&safe_name);
        let pub_path = self.managed_dir.join(format!("{safe_name}.pub"));
        if priv_path.exists() || pub_path.exists() {
            return Err(CoreError::GitWriteFailed(format!(
                "SSH key '{safe_name}' already exists"
            )));
        }

        let clean_comment = comment.trim().replace(['\n', '\r', '\0'], " ");
        let priv_str = priv_path.to_string_lossy();

        // Step 1: Generate ed25519 keypair with empty passphrase (`-N ""` -> zero secret in argv).
        let keygen_out = Command::new("ssh-keygen")
            .args([
                "-q",
                "-t",
                "ed25519",
                "-a",
                "64",
                "-C",
                &clean_comment,
                "-f",
                &priv_str,
                "-N",
                "",
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|err| {
                CoreError::SecurityBlocked(format!("failed to invoke ssh-keygen: {err}"))
            })?;

        if !keygen_out.status.success() {
            let err_msg = String::from_utf8_lossy(&keygen_out.stderr).trim().to_string();
            return Err(CoreError::SecurityBlocked(format!(
                "ssh-keygen failed: {err_msg}"
            )));
        }

        std::fs::set_permissions(&priv_path, Permissions::from_mode(0o600)).map_err(|err| {
            CoreError::SecurityBlocked(format!("failed to enforce 0600 on private key: {err}"))
        })?;

        // Step 2: If a non-empty passphrase was provided, encrypt via `0700` Unix-socket SSH_ASKPASS.
        if let Some(secret) = passphrase
            && !secret.is_empty()
        {
            let exe = askpass_exe
                .map(Path::to_path_buf)
                .or_else(|| std::env::current_exe().ok())
                .ok_or_else(|| {
                    CoreError::SecretStore("unable to resolve askpass executable".to_string())
                })?;

            let session =
                EphemeralAskpassSession::start(exe, String::new(), secret.clone())?;
            let mut encrypt_cmd = Command::new("ssh-keygen");
            encrypt_cmd
                .args(["-q", "-p", "-P", "", "-a", "64", "-f", &priv_str])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            for (k, v) in session.git_env_pairs() {
                encrypt_cmd.env(k, v);
            }

            let enc_out = encrypt_cmd.output().map_err(|err| {
                let _ = std::fs::remove_file(&priv_path);
                let _ = std::fs::remove_file(&pub_path);
                CoreError::SecurityBlocked(format!("failed to encrypt SSH key: {err}"))
            })?;
            drop(session);

            if !enc_out.status.success() {
                let _ = std::fs::remove_file(&priv_path);
                let _ = std::fs::remove_file(&pub_path);
                let err_msg = String::from_utf8_lossy(&enc_out.stderr).trim().to_string();
                return Err(CoreError::SecurityBlocked(format!(
                    "failed to set SSH key passphrase via askpass: {err_msg}"
                )));
            }

            if let Some(store) = secret_store {
                Self::store_key_passphrase(store, &priv_path, secret)?;
            }
        }

        let public_key_openssh = std::fs::read_to_string(&pub_path)
            .unwrap_or_default()
            .trim()
            .to_string();
        let (fingerprint, algorithm) = Self::read_pubkey_fingerprint(&pub_path);
        let has_stored_passphrase = passphrase.is_some_and(|p| !p.is_empty());

        Ok(SshKeyInfo {
            name: safe_name,
            private_key_path: priv_path,
            public_key_path: pub_path,
            public_key_openssh,
            fingerprint,
            algorithm,
            is_managed: true,
            has_stored_passphrase,
        })
    }

    /// Deletes a NiGiTo-managed SSH keypair (refuses to delete unmanaged keys outside `managed_dir`).
    pub fn delete_managed_key(
        &self,
        key_name: &str,
        secret_store: Option<&OsSecretStore>,
    ) -> CoreResult<()> {
        let safe_name = validate_key_filename(key_name)?;
        let priv_path = self.managed_dir.join(&safe_name);
        let pub_path = self.managed_dir.join(format!("{safe_name}.pub"));

        if let Some(store) = secret_store {
            let _ = Self::store_key_passphrase(store, &priv_path, &RedactedSecret::new(""));
        }
        if priv_path.exists() {
            std::fs::remove_file(&priv_path).map_err(|err| {
                CoreError::GitWriteFailed(format!("failed to delete private key: {err}"))
            })?;
        }
        if pub_path.exists() {
            std::fs::remove_file(&pub_path).map_err(|err| {
                CoreError::GitWriteFailed(format!("failed to delete public key: {err}"))
            })?;
        }
        Ok(())
    }

    /// Tests SSH authentication against `target` (e.g., `"github.com"` or `"git@github.com"`),
    /// using `private_key` (`IdentitiesOnly=yes`) if specified, or system `ssh-agent` if `None`.
    pub fn test_ssh_connection(
        target: &str,
        private_key: Option<&Path>,
        secret_store: Option<&OsSecretStore>,
        askpass_exe: Option<&Path>,
    ) -> CoreResult<String> {
        let (user_at_host, norm_host) = normalize_ssh_test_target(target)?;

        let stored_pass = match (private_key, secret_store) {
            (Some(key_path), Some(store)) => Self::retrieve_key_passphrase(store, key_path)?,
            _ => None,
        };

        let askpass_guard = if let Some(pass) = stored_pass {
            let exe = askpass_exe
                .map(Path::to_path_buf)
                .or_else(|| std::env::current_exe().ok())
                .ok_or_else(|| {
                    CoreError::SecretStore("unable to resolve askpass executable".to_string())
                })?;
            Some(EphemeralAskpassSession::start(exe, String::new(), pass)?)
        } else {
            None
        };

        let mut cmd = Command::new("ssh");
        cmd.args([
            "-T",
            "-o",
            "ConnectTimeout=8",
            "-o",
            "StrictHostKeyChecking=yes",
        ]);

        if let Some(key_path) = private_key {
            cmd.arg("-i")
                .arg(key_path)
                .args(["-o", "IdentitiesOnly=yes"]);
        }

        if let Some(ref session) = askpass_guard {
            for (k, v) in session.git_env_pairs() {
                cmd.env(k, v);
            }
        } else {
            cmd.args(["-o", "BatchMode=yes"]);
        }

        cmd.args(["--", &user_at_host])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let output = cmd.output().map_err(|err| CoreError::RemoteFailed {
            operation: "ssh test".to_string(),
            reason: format!("failed to run ssh: {err}"),
        })?;
        drop(askpass_guard);

        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .trim()
        .to_string();
        let lower = combined.to_ascii_lowercase();

        // GitHub, GitLab, Bitbucket, and Azure DevOps often exit with code 1 on `ssh -T`
        // after printing their authenticated greeting banner!
        if output.status.success()
            || lower.contains("successfully authenticated")
            || lower.contains("welcome to gitlab")
            || lower.contains("shell access is not supported")
            || lower.contains("authenticated via ssh key")
        {
            let first_line = combined
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("SSH authentication succeeded");
            return Ok(first_line.to_string());
        }

        match classify_remote_stderr(&combined, Some(&format!("ssh://{user_at_host}"))) {
            RemoteFailureKind::HostKeyVerificationRequired { host, detail } => {
                Err(CoreError::HostKeyVerificationRequired {
                    host,
                    fingerprint: detail,
                })
            }
            RemoteFailureKind::AuthenticationFailed { .. } => {
                Err(CoreError::AuthenticationRequired { host: norm_host })
            }
            RemoteFailureKind::Other(reason) => Err(CoreError::RemoteFailed {
                operation: "ssh test".to_string(),
                reason: if reason.is_empty() {
                    format!("SSH connection to {user_at_host} failed")
                } else {
                    reason
                },
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_ssh_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir()
            .join(format!("nigito-sshkeys-test-{tag}-{nanos}"))
            .join("ssh")
    }

    #[test]
    fn validates_key_names_targets_and_escapes_git_ssh_command() {
        assert!(validate_key_filename("nigito_ed25519").is_ok());
        assert!(validate_key_filename("-oProxyCommand").is_err());
        assert!(validate_key_filename("../escape").is_err());
        assert!(validate_key_filename(".hidden").is_err());

        assert_eq!(
            normalize_ssh_test_target("github.com").unwrap(),
            ("git@github.com".to_string(), "github.com".to_string())
        );
        assert_eq!(
            normalize_ssh_test_target("git@ssh.dev.azure.com:v3/org/proj/repo").unwrap(),
            (
                "git@ssh.dev.azure.com".to_string(),
                "ssh.dev.azure.com".to_string()
            )
        );
        assert!(normalize_ssh_test_target("-oProxyCommand=evil").is_err());

        let cmd = build_git_ssh_command(Path::new("/home/dev/my 'key'/id_ed25519"), false).unwrap();
        assert_eq!(
            cmd,
            "ssh -i '/home/dev/my '\\''key'\\''/id_ed25519' -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=yes"
        );
    }

    #[test]
    fn generates_discovers_verifies_permissions_and_deletes_ed25519_keys() {
        let dir = temp_ssh_dir("lifecycle");
        let mgr = SshKeyManager::new(dir.clone(), None);

        let key = mgr
            .generate_ed25519_key("work_github", "dev@nigito.local", None, None, None)
            .expect("generate ed25519 key");

        assert_eq!(key.name, "work_github");
        assert!(key.is_managed);
        assert!(key.public_key_openssh.starts_with("ssh-ed25519 "));
        assert!(key.fingerprint.starts_with("SHA256:"));
        assert_eq!(key.algorithm, "ED25519");

        // Verify strict 0700 directory and 0600 private key permissions!
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let key_mode = std::fs::metadata(&key.private_key_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(key_mode, 0o600);

        let listed = mgr.list_keys(None);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].fingerprint, key.fingerprint);

        mgr.delete_managed_key("work_github", None).unwrap();
        assert!(mgr.list_keys(None).is_empty());

        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
