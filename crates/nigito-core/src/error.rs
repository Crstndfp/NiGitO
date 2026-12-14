use std::path::PathBuf;
use thiserror::Error;

/// Canonical result type across NiGiTo domain and engine layers.
pub type CoreResult<T> = Result<T, CoreError>;

/// Domain-level error taxonomy. Never embed raw credentials or tokens in error messages.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("repository not found at path: {0}")]
    RepositoryNotFound(PathBuf),

    #[error("invalid repository path or state: {0}")]
    InvalidRepository(String),

    #[error("git read operation failed: {0}")]
    GitReadFailed(String),

    #[error("git write operation failed: {0}")]
    GitWriteFailed(String),

    #[error("remote operation failed ({operation}): {reason}")]
    RemoteFailed { operation: String, reason: String },

    #[error("authentication required for remote host '{host}'")]
    AuthenticationRequired { host: String },

    #[error("host key verification required for '{host}' (fingerprint: {fingerprint})")]
    HostKeyVerificationRequired { host: String, fingerprint: String },

    #[error("security policy blocked operation: {0}")]
    SecurityBlocked(String),

    #[error("secret store error: {0}")]
    SecretStore(String),

    #[error("operation cancelled by user")]
    Cancelled,

    #[error("undo blocked by remote safety barrier: {0}")]
    UndoBarrierReached(String),

    #[error("nothing available to {0}")]
    UndoStackEmpty(&'static str),
}
