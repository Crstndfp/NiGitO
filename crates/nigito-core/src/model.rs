use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Stable unique identifier for an open repository tab/session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RepoId(pub String);

impl RepoId {
    #[must_use]
    pub fn from_path(path: &std::path::Path) -> Self {
        Self(path.to_string_lossy().into_owned())
    }
}

/// Strongly typed Git object identifier (SHA-1 or SHA-256 hex string).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CommitOid(String);

impl CommitOid {
    /// Creates a validated hex commit OID (40 chars SHA-1 or 64 chars SHA-256).
    pub fn new(hex: impl Into<String>) -> Result<Self, &'static str> {
        let value = hex.into();
        let valid_len = value.len() == 40 || value.len() == 64;
        if valid_len && value.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self(value.to_ascii_lowercase()))
        } else {
            Err("commit OID must be a 40-char SHA-1 or 64-char SHA-256 hex string")
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn short(&self) -> &str {
        let len = self.0.len().min(7);
        &self.0[..len]
    }
}

impl fmt::Display for CommitOid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Author or committer identity metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub name: String,
    pub email: String,
    pub timestamp_unix: i64,
}

/// Compact commit representation used for high-scale paginated DAG streaming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitSummary {
    pub oid: CommitOid,
    pub parents: Vec<CommitOid>,
    pub subject: String,
    pub body_preview: Option<String>,
    pub author: Signature,
}

/// Scope of a Git reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RefScope {
    Local,
    Remote,
    Tag,
}

/// Branch or tag pointer displayed in the left sidebar and on graph pills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRef {
    pub name: String,
    pub full_name: String,
    pub scope: RefScope,
    pub target: CommitOid,
    pub is_head: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
}

/// Transport protocol detected for a configured remote URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteTransport {
    Ssh,
    Https,
    LocalPath,
    Unknown,
}

impl RemoteTransport {
    /// Classifies a Git remote URL without leaking credentials.
    #[must_use]
    pub fn detect(url: &str) -> Self {
        let trimmed = url.trim();
        if trimmed.starts_with("https://") {
            Self::Https
        } else if trimmed.starts_with("ssh://")
            || trimmed.starts_with("git@")
            || (trimmed.contains(':') && !trimmed.contains("://") && !trimmed.starts_with('/'))
        {
            Self::Ssh
        } else if trimmed.starts_with('/') || trimmed.starts_with("file://") {
            Self::LocalPath
        } else {
            Self::Unknown
        }
    }
}

/// Remote endpoint configuration attached to a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: String,
    pub push_url: Option<String>,
    pub transport: RemoteTransport,
    pub health_warning: Option<String>,
}

/// Status of an individual working-tree or index file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

/// Single file entry in Unstaged or Staged lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    pub status: FileChangeStatus,
    pub is_binary: bool,
}

/// Snapshot of the `// WIP` working directory and staging index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeStatus {
    pub unstaged: Vec<ChangedFile>,
    pub staged: Vec<ChangedFile>,
}

impl WorktreeStatus {
    #[must_use]
    pub fn total_changes(&self) -> usize {
        self.unstaged.len() + self.staged.len()
    }

    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.unstaged.is_empty() && self.staged.is_empty()
    }
}

/// Line classification for Phase 1 inline diff rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffLineKind {
    Context,
    Addition,
    Deletion,
    HunkHeader,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_lineno: Option<u32>,
    pub new_lineno: Option<u32>,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

/// Inline diff payload for a selected file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: PathBuf,
    pub is_binary: bool,
    pub hunks: Vec<DiffHunk>,
}

/// Git stash record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StashEntry {
    pub index: usize,
    pub oid: CommitOid,
    pub message: String,
}

/// Paginated request for large-scale repository graph streaming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPageRequest {
    pub offset: usize,
    pub limit: usize,
    pub filter_query: Option<String>,
}

impl Default for CommitPageRequest {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: 1_000,
            filter_query: None,
        }
    }
}

/// Paginated chunk of commits returned by `GitReadPort`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPage {
    pub commits: Vec<CommitSummary>,
    pub has_more: bool,
}

/// High-level metadata displayed for an open repository tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryTab {
    pub id: RepoId,
    pub display_name: String,
    pub root_path: PathBuf,
    pub active_branch: String,
    pub wip_count: usize,
    pub has_remote_warning: bool,
}

/// Pull merge strategy options for remote actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullStrategy {
    Merge,
    Rebase,
    FastForwardOnly,
}

/// Push mode options enforcing safe defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushMode {
    Normal,
    SetUpstream,
    ForceWithLease,
}

/// Commit creation request from the right-hand commit composer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitRequest {
    pub summary: String,
    pub description: Option<String>,
    pub amend: bool,
}

/// File listing mode in the Staging panel (`Path` flat list vs `Tree` hierarchy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileListViewMode {
    Path,
    Tree,
}

/// Diff viewer presentation mode (`Inline` unified vs `SideBySide` split columns).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DiffViewMode {
    #[default]
    Inline,
    SideBySide,
}

/// Origin of the file diff currently displayed in the center Diff Viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiffSource {
    WorktreeUnstaged,
    WorktreeStaged,
    Commit(CommitOid),
}

/// Reset modes exposed in the Commit DAG context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

/// Active multi-step Git sequencer or merge state detected inside `.git/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InProgressOperation {
    Merging,
    Rebasing,
    CherryPicking,
    Reverting,
}

impl InProgressOperation {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Merging => "Merge",
            Self::Rebasing => "Rebase",
            Self::CherryPicking => "Cherry-Pick",
            Self::Reverting => "Revert",
        }
    }
}

/// Metadata for a discovered (`~/.ssh/`) or NiGiTo-managed (`~/.config/nigito/ssh/`) SSH keypair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshKeyInfo {
    pub name: String,
    pub private_key_path: PathBuf,
    pub public_key_path: PathBuf,
    pub public_key_openssh: String,
    pub fingerprint: String,
    pub algorithm: String,
    pub is_managed: bool,
    pub has_stored_passphrase: bool,
}

/// Remote repository discovered via a `HostingProviderPort` (GitHub, Azure DevOps, GitLab).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedRepo {
    pub full_name: String,
    pub name: String,
    pub owner: String,
    pub description: Option<String>,
    pub default_branch: String,
    pub ssh_url: String,
    pub https_url: String,
    pub is_private: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullRequestState {
    Open,
    Closed,
    Merged,
}

/// Provider-agnostic Pull Request summary displayed in the sidebar and inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestSummary {
    pub number: u64,
    pub title: String,
    pub body: Option<String>,
    pub state: PullRequestState,
    pub author: String,
    pub head_branch: String,
    pub base_branch: String,
    pub is_draft: bool,
    pub html_url: String,
}

/// Input payload for creating a new Pull Request on a remote hosting provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatePullRequestInput {
    pub title: String,
    pub body: Option<String>,
    pub head_branch: String,
    pub base_branch: String,
    pub draft: bool,
}

/// Merge strategy when merging a Pull Request via a hosting provider API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullRequestMergeMethod {
    Squash,
    Merge,
    Rebase,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_oid_validates_sha1_and_sha256() {
        let sha1 = "a".repeat(40);
        let oid = CommitOid::new(sha1.to_uppercase()).expect("valid sha1");
        assert_eq!(oid.as_str(), sha1);
        assert_eq!(oid.short(), "aaaaaaa");

        let sha256 = "0123456789abcdef".repeat(4);
        assert!(CommitOid::new(sha256).is_ok());
        assert!(CommitOid::new("not-a-hash").is_err());
        assert!(CommitOid::new("g".repeat(40)).is_err());
    }

    #[test]
    fn remote_transport_detects_ssh_https_and_local() {
        assert_eq!(
            RemoteTransport::detect("https://github.com/org/repo.git"),
            RemoteTransport::Https
        );
        assert_eq!(
            RemoteTransport::detect("git@github.com:org/repo.git"),
            RemoteTransport::Ssh
        );
        assert_eq!(
            RemoteTransport::detect("ssh://git@ssh.dev.azure.com/v3/org/proj/repo"),
            RemoteTransport::Ssh
        );
        assert_eq!(
            RemoteTransport::detect("/srv/git/repo.git"),
            RemoteTransport::LocalPath
        );
    }

    #[test]
    fn worktree_status_counts_total_changes() {
        let mut status = WorktreeStatus::default();
        assert!(status.is_clean());

        status.unstaged.push(ChangedFile {
            path: PathBuf::from("src/main.rs"),
            old_path: None,
            status: FileChangeStatus::Modified,
            is_binary: false,
        });
        assert!(!status.is_clean());
        assert_eq!(status.total_changes(), 1);
    }
}
