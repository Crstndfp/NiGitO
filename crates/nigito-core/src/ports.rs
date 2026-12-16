use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::error::CoreResult;
use crate::model::{
    BranchRef, ChangedFile, CommitOid, CommitPage, CommitPageRequest, CommitRequest, ConflictFile,
    ConflictResolutionChoice, CreatePullRequestInput, DiffHunk, FileDiff, HostedRepo,
    InProgressOperation, PullRequestMergeMethod, PullRequestSummary, PullStrategy, PushMode,
    RemoteInfo, RepositoryTab, ResetMode, StashEntry, WorktreeStatus,
};
use crate::security::{RedactedSecret, SecurityFinding};

/// Shared cancellation signal for long-running remote or scan operations.
pub type CancellationToken = Arc<AtomicBool>;

/// Progress update emitted during asynchronous remote transfers (`clone`, `fetch`, `pull`, `push`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteProgress {
    pub phase: String,
    pub completed: u64,
    pub total: Option<u64>,
}

/// Callback invoked incrementally during remote network operations.
pub type ProgressCallback = Arc<dyn Fn(RemoteProgress) + Send + Sync>;

/// High-speed read-only repository operations (backed by `gitoxide` / `gix`).
/// Segregated per ISP so graph/inspector consumers never depend on mutating APIs.
pub trait GitReadPort: Send + Sync {
    fn inspect_repository(&self, repo_path: &Path) -> CoreResult<RepositoryTab>;
    fn list_refs(&self, repo_path: &Path) -> CoreResult<Vec<BranchRef>>;
    fn list_remotes(&self, repo_path: &Path) -> CoreResult<Vec<RemoteInfo>>;
    fn read_commit_page(
        &self,
        repo_path: &Path,
        request: &CommitPageRequest,
    ) -> CoreResult<CommitPage>;
    fn read_worktree_status(&self, repo_path: &Path) -> CoreResult<WorktreeStatus>;
    fn read_file_inline_diff(
        &self,
        repo_path: &Path,
        file_path: &Path,
        staged: bool,
    ) -> CoreResult<FileDiff>;
    fn read_commit_files(&self, repo_path: &Path, oid: &CommitOid) -> CoreResult<Vec<ChangedFile>>;
    fn read_commit_file_diff(
        &self,
        repo_path: &Path,
        oid: &CommitOid,
        file_path: &Path,
    ) -> CoreResult<FileDiff>;
    fn list_stashes(&self, repo_path: &Path) -> CoreResult<Vec<StashEntry>>;
}

/// Whole-file and hunk-level staging and local commit operations.
pub trait GitStagingPort: Send + Sync {
    fn stage_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()>;
    fn stage_all(&self, repo_path: &Path) -> CoreResult<()>;
    fn unstage_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()>;
    fn unstage_all(&self, repo_path: &Path) -> CoreResult<()>;
    fn discard_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()>;
    fn stage_hunk(&self, repo_path: &Path, file_path: &Path, hunk: &DiffHunk) -> CoreResult<()>;
    fn unstage_hunk(&self, repo_path: &Path, file_path: &Path, hunk: &DiffHunk) -> CoreResult<()>;
    fn discard_hunk(&self, repo_path: &Path, file_path: &Path, hunk: &DiffHunk) -> CoreResult<()>;
    fn create_commit(&self, repo_path: &Path, request: &CommitRequest) -> CoreResult<CommitOid>;
}

/// Visual 2-way / `diff3` conflict parsing, per-block atomic resolution, and index staging (ISP).
pub trait GitConflictPort: Send + Sync {
    /// Parses conflict blocks (`<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`) from a working-tree file.
    fn read_conflict_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<ConflictFile>;

    /// Atomically resolves a single conflict block (`conflict_index`) in `file_path` on disk.
    fn resolve_conflict_block(
        &self,
        repo_path: &Path,
        file_path: &Path,
        conflict_index: usize,
        choice: ConflictResolutionChoice,
    ) -> CoreResult<ConflictFile>;

    /// Atomically resolves all conflict blocks in `file_path` on disk using `choice`.
    fn resolve_all_blocks(
        &self,
        repo_path: &Path,
        file_path: &Path,
        choice: ConflictResolutionChoice,
    ) -> CoreResult<ConflictFile>;

    /// Checks out stage-2 (`ours = true`) or stage-3 (`ours = false`) from the Git index
    /// (handling binary and delete/modify conflicts) and stages the resolved path.
    fn checkout_conflict_side(
        &self,
        repo_path: &Path,
        file_path: &Path,
        ours: bool,
    ) -> CoreResult<()>;

    /// Verifies no unresolved textual conflict markers remain and stages `file_path` as resolved.
    fn mark_conflict_resolved(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()>;
}

/// Stash management operations (`Stash` / `Pop` / `Apply` / `Drop`).
pub trait GitStashPort: Send + Sync {
    fn stash_push(
        &self,
        repo_path: &Path,
        message: Option<&str>,
        include_untracked: bool,
    ) -> CoreResult<()>;
    fn stash_pop(&self, repo_path: &Path, index: usize) -> CoreResult<()>;
    fn stash_apply(&self, repo_path: &Path, index: usize) -> CoreResult<()>;
    fn stash_drop(&self, repo_path: &Path, index: usize) -> CoreResult<()>;
}

/// Interactive Commit DAG mutations (Branch, Tag, Merge, Rebase, Cherry-Pick, Revert, Reset, Sequencer).
pub trait GitHistoryPort: Send + Sync {
    fn detect_in_progress(&self, repo_path: &Path) -> Option<InProgressOperation>;
    fn create_branch_at(
        &self,
        repo_path: &Path,
        branch_name: &str,
        target: &CommitOid,
        checkout: bool,
    ) -> CoreResult<()>;
    fn delete_local_branch(&self, repo_path: &Path, branch_name: &str, force: bool) -> CoreResult<()>;
    fn rename_local_branch(
        &self,
        repo_path: &Path,
        old_name: &str,
        new_name: &str,
    ) -> CoreResult<()>;
    fn checkout_remote_branch(&self, repo_path: &Path, remote_branch: &str) -> CoreResult<String>;
    fn create_tag_at(
        &self,
        repo_path: &Path,
        tag_name: &str,
        target: &CommitOid,
        message: Option<&str>,
    ) -> CoreResult<()>;
    fn delete_tag(&self, repo_path: &Path, tag_name: &str) -> CoreResult<()>;
    fn merge_into_head(&self, repo_path: &Path, source_ref_or_oid: &str) -> CoreResult<()>;
    fn rebase_head_onto(&self, repo_path: &Path, onto_ref_or_oid: &str) -> CoreResult<()>;
    fn cherry_pick_commit(&self, repo_path: &Path, target: &CommitOid) -> CoreResult<()>;
    fn revert_commit(&self, repo_path: &Path, target: &CommitOid) -> CoreResult<()>;
    fn reset_head_to(&self, repo_path: &Path, target: &CommitOid, mode: ResetMode) -> CoreResult<()>;
    fn abort_in_progress(&self, repo_path: &Path, op: InProgressOperation) -> CoreResult<()>;
    fn continue_in_progress(&self, repo_path: &Path, op: InProgressOperation) -> CoreResult<()>;
}

/// Remote network operations executed via sanitized `git` CLI subprocesses.
pub trait GitRemotePort: Send + Sync {
    fn clone_repo(
        &self,
        url: &str,
        destination: &Path,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<RepositoryTab>;

    fn fetch(
        &self,
        repo_path: &Path,
        remote: Option<&str>,
        prune: bool,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()>;

    fn pull(
        &self,
        repo_path: &Path,
        remote: &str,
        branch: &str,
        strategy: PullStrategy,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()>;

    fn push(
        &self,
        repo_path: &Path,
        remote: &str,
        branch: &str,
        mode: PushMode,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()>;

    fn add_remote(&self, repo_path: &Path, name: &str, url: &str) -> CoreResult<()>;
    fn remove_remote(&self, repo_path: &Path, name: &str) -> CoreResult<()>;
    fn delete_remote_branch(
        &self,
        repo_path: &Path,
        remote: &str,
        branch: &str,
        cancel: CancellationToken,
        on_progress: Option<ProgressCallback>,
    ) -> CoreResult<()>;
}

/// Platform-agnostic secure credential storage (KWallet / Secret Service on Linux, Keychain on macOS).
pub trait SecretStore: Send + Sync {
    fn store_pat(&self, host: &str, username: &str, token: &RedactedSecret) -> CoreResult<()>;
    fn retrieve_pat(&self, host: &str, username: &str) -> CoreResult<Option<RedactedSecret>>;
    fn delete_pat(&self, host: &str, username: &str) -> CoreResult<()>;
}

/// Inspects local repository configuration before opening to guard against untrusted hooks/commands.
pub trait RepoSecurityAuditor: Send + Sync {
    fn audit_repo_config(&self, repo_path: &Path) -> CoreResult<Vec<SecurityFinding>>;
}

/// Provider-agnostic extension port (OCP) for hosting providers (GitHub, Azure DevOps, GitLab).
/// Enables Workspace Sync & Pull Requests without coupling core or UI crates to a single vendor.
pub trait HostingProviderPort: Send + Sync {
    fn provider_name(&self) -> &'static str;

    fn list_workspace_repos(&self, token: &RedactedSecret) -> CoreResult<Vec<HostedRepo>>;

    fn list_pull_requests(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
    ) -> CoreResult<Vec<PullRequestSummary>>;

    fn create_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        input: &CreatePullRequestInput,
    ) -> CoreResult<PullRequestSummary>;

    fn merge_pull_request(
        &self,
        token: &RedactedSecret,
        owner: &str,
        repo: &str,
        number: u64,
        method: PullRequestMergeMethod,
    ) -> CoreResult<()>;
}
