use std::fs::DirBuilder;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nigito_core::{CoreError, CoreResult, RedactedSecret};
use zeroize::Zeroizing;

pub const ENV_ASKPASS_SOCK: &str = "NIGITO_ASKPASS_SOCK";
pub const ENV_ASKPASS_NONCE: &str = "NIGITO_ASKPASS_NONCE";

/// Fast entrypoint hook called at the very start of `apps/nigito/src/main.rs`.
/// When `git` invokes `GIT_ASKPASS`, `NiGiTo` acts as a <1ms IPC client over the
/// owner-only Unix domain socket, prints the credential to stdout, zeroizes buffers, and exits.
#[must_use]
pub fn try_handle_askpass_invocation() -> Option<i32> {
    let sock_path = std::env::var_os(ENV_ASKPASS_SOCK)?;
    let nonce = Zeroizing::new(std::env::var(ENV_ASKPASS_NONCE).ok()?);
    let prompt = std::env::args().nth(1).unwrap_or_default();

    match query_askpass_socket(Path::new(&sock_path), &nonce, &prompt) {
        Ok(secret_line) => {
            println!("{}", secret_line.as_str());
            let _ = std::io::stdout().flush();
            Some(0)
        }
        Err(_) => Some(1),
    }
}

/// Connects to an active `EphemeralAskpassSession` Unix socket and retrieves a single credential line.
pub fn query_askpass_socket(
    sock_path: &Path,
    nonce: &str,
    prompt: &str,
) -> CoreResult<Zeroizing<String>> {
    let mut stream = UnixStream::connect(sock_path)
        .map_err(|err| CoreError::SecretStore(format!("askpass socket connect failed: {err}")))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));

    let sanitized_prompt = prompt.replace('\n', " ");
    stream
        .write_all(format!("{nonce}\n{sanitized_prompt}\n").as_bytes())
        .map_err(|err| CoreError::SecretStore(format!("askpass socket write failed: {err}")))?;
    stream
        .flush()
        .map_err(|err| CoreError::SecretStore(format!("askpass socket flush failed: {err}")))?;

    let mut reader = BufReader::new(stream);
    let mut response = Zeroizing::new(String::new());
    reader
        .read_line(&mut response)
        .map_err(|err| CoreError::SecretStore(format!("askpass socket read failed: {err}")))?;

    while response.ends_with('\n') || response.ends_with('\r') {
        response.pop();
    }

    if response.is_empty() {
        return Err(CoreError::SecretStore(
            "askpass server rejected credential request".to_string(),
        ));
    }

    Ok(response)
}

/// Single-operation ephemeral `GIT_ASKPASS` Unix socket server.
/// - Socket lives inside a `0700` owner-only directory in `$XDG_RUNTIME_DIR` (RAM tmpfs) or temp_dir.
/// - Requires a 128-bit cryptographic capability nonce per connection.
/// - Zeroizes secrets and removes socket + directory immediately on `Drop`.
pub struct EphemeralAskpassSession {
    dir_path: PathBuf,
    sock_path: PathBuf,
    askpass_exe: PathBuf,
    nonce: Zeroizing<String>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl EphemeralAskpassSession {
    pub fn start(
        askpass_exe: PathBuf,
        username: String,
        token: RedactedSecret,
    ) -> CoreResult<Self> {
        let random_id: u128 = rand::random();
        let nonce_val: u128 = rand::random();
        let nonce = Zeroizing::new(format!("{nonce_val:032x}"));

        let base_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);

        let dir_path = base_dir.join(format!("nigito-askpass-{random_id:032x}"));
        let mut builder = DirBuilder::new();
        builder.mode(0o700);
        builder.create(&dir_path).map_err(|err| {
            CoreError::SecretStore(format!("failed to create 0700 askpass dir: {err}"))
        })?;

        let sock_path = dir_path.join("askpass.sock");
        let listener = UnixListener::bind(&sock_path).map_err(|err| {
            let _ = std::fs::remove_dir_all(&dir_path);
            CoreError::SecretStore(format!("failed to bind askpass Unix socket: {err}"))
        })?;
        listener.set_nonblocking(true).map_err(|err| {
            let _ = std::fs::remove_dir_all(&dir_path);
            CoreError::SecretStore(format!("failed to configure askpass socket: {err}"))
        })?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop_flag);
        let expected_nonce = nonce.clone();
        let effective_user = if username.trim().is_empty() {
            "x-access-token".to_string()
        } else {
            username.trim().to_string()
        };

        let worker = thread::spawn(move || {
            let mut served = 0usize;
            while !worker_stop.load(Ordering::Relaxed) && served < 4 {
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        Self::handle_client(stream, &expected_nonce, &effective_user, &token);
                        served += 1;
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            dir_path,
            sock_path,
            askpass_exe,
            nonce,
            stop_flag,
            worker: Some(worker),
        })
    }

    fn handle_client(
        stream: UnixStream,
        expected_nonce: &str,
        username: &str,
        token: &RedactedSecret,
    ) {
        let mut reader = BufReader::new(&stream);
        let mut client_nonce = Zeroizing::new(String::new());
        let mut prompt = String::new();

        if reader.read_line(&mut client_nonce).is_err() || reader.read_line(&mut prompt).is_err() {
            return;
        }

        if client_nonce.trim() != expected_nonce {
            return;
        }

        let prompt_lower = prompt.to_ascii_lowercase();
        let reply = if prompt_lower.contains("username") {
            username
        } else {
            token.expose_secret()
        };

        let mut writer = &stream;
        let _ = writer.write_all(reply.as_bytes());
        let _ = writer.write_all(b"\n");
        let _ = writer.flush();
    }

    #[must_use]
    pub fn socket_path(&self) -> &Path {
        &self.sock_path
    }

    #[must_use]
    pub fn dir_path(&self) -> &Path {
        &self.dir_path
    }

    /// Environment variable overrides injected into a child `git` or `ssh` process.
    /// Supports both HTTPS (`GIT_ASKPASS`) and passphrase-protected SSH keys (`SSH_ASKPASS`).
    /// Notice: NO secret value is present in these environment variables!
    #[must_use]
    pub fn git_env_pairs(&self) -> Vec<(&'static str, String)> {
        let exe = self.askpass_exe.to_string_lossy().into_owned();
        vec![
            ("GIT_ASKPASS", exe.clone()),
            ("SSH_ASKPASS", exe),
            ("SSH_ASKPASS_REQUIRE", "force".to_string()),
            ("GIT_TERMINAL_PROMPT", "0".to_string()),
            ("GCM_INTERACTIVE", "never".to_string()),
            (ENV_ASKPASS_SOCK, self.sock_path.to_string_lossy().into_owned()),
            (ENV_ASKPASS_NONCE, self.nonce.as_str().to_string()),
        ]
    }
}

impl Drop for EphemeralAskpassSession {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.sock_path);
        let _ = std::fs::remove_dir_all(&self.dir_path);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn ephemeral_askpass_serves_credentials_with_0700_perms_and_cleans_up() {
        let pat = RedactedSecret::new("ghp_ephemeral_secret_xyz");
        let session = EphemeralAskpassSession::start(
            PathBuf::from("/usr/bin/true"),
            String::new(),
            pat,
        )
        .expect("start askpass session");

        let dir_path = session.dir_path().to_path_buf();
        let sock_path = session.socket_path().to_path_buf();
        let mode = std::fs::metadata(&dir_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700, "askpass directory must be owner-only 0700");

        // Ensure environment pairs never contain the raw token.
        let envs = session.git_env_pairs();
        assert!(
            envs.iter()
                .all(|(_, val)| !val.contains("ghp_ephemeral_secret_xyz"))
        );
        let nonce = envs
            .iter()
            .find(|(k, _)| *k == ENV_ASKPASS_NONCE)
            .unwrap()
            .1
            .clone();

        // Wrong nonce must be rejected.
        assert!(query_askpass_socket(&sock_path, "wrong-nonce", "Password:").is_err());

        // Valid nonce returns username & PAT cleanly.
        let user = query_askpass_socket(
            &sock_path,
            &nonce,
            "Username for 'https://github.com': ",
        )
        .expect("username query");
        assert_eq!(user.as_str(), "x-access-token");

        let pass = query_askpass_socket(
            &sock_path,
            &nonce,
            "Password for 'https://x-access-token@github.com': ",
        )
        .expect("password query");
        assert_eq!(pass.as_str(), "ghp_ephemeral_secret_xyz");

        drop(session);
        assert!(!sock_path.exists(), "socket must be unlinked on drop");
        assert!(!dir_path.exists(), "0700 dir must be deleted on drop");
    }
}
