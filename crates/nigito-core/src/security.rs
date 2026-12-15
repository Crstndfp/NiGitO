use std::fmt;

use serde::{Deserialize, Serialize};

/// Wrapper around sensitive strings (such as HTTPS Personal Access Tokens)
/// that prevents accidental leakage via `Debug`/`Display` and clears memory on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct RedactedSecret {
    inner: Vec<u8>,
}

impl RedactedSecret {
    #[must_use]
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            inner: secret.into().into_bytes(),
        }
    }

    /// Exposes the raw secret only at explicit security boundaries (e.g., OS keyring or ephemeral askpass).
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        std::str::from_utf8(&self.inner).unwrap_or_default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

impl Drop for RedactedSecret {
    fn drop(&mut self) {
        self.inner.fill(0);
        self.inner.clear();
    }
}

impl fmt::Debug for RedactedSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RedactedSecret([REDACTED])")
    }
}

impl fmt::Display for RedactedSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Risk level identified when auditing `.git/config` before executing commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigRiskLevel {
    Warning,
    High,
}

/// Finding emitted by `RepoSecurityAuditor` for potentially dangerous local Git config keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityFinding {
    pub config_key: String,
    pub risk_level: ConfigRiskLevel,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_secret_never_formats_plaintext() {
        let token = RedactedSecret::new("ghp_super_secret_token_12345");
        assert_eq!(format!("{token}"), "[REDACTED]");
        assert_eq!(format!("{token:?}"), "RedactedSecret([REDACTED])");
        assert!(!format!("{token:?}").contains("ghp_"));
        assert_eq!(token.expose_secret(), "ghp_super_secret_token_12345");
    }
}
