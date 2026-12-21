#![forbid(unsafe_code)]

//! Multi-tab repository session lifecycle, workspace persistence,
//! paginated commit graph caching, staging/diff state, remotes, stashes, and Undo/Redo orchestration.

pub mod commands;
pub mod diff_layout;
pub mod settings;
pub mod tree_view;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nigito_core::{
    BranchRef, ChangedFile, CommitOid, CommitPageRequest, CommitRequest, CommitSummary,
    ConflictFile, ConflictResolutionChoice, CoreResult, DiffSource, DiffViewMode, FileChangeStatus,
    FileDiff, FileListViewMode, GitConflictPort, GitHistoryPort, GitReadPort, GitRemotePort,
    GitStagingPort, GitStashPort, HostedRepo, HostedRepoRef, HostingProviderKind,
    InProgressOperation, PullRequestSummary, PullStrategy, PushMode, RedactedSecret, RefScope,
    RemoteInfo, RepoId, RepoSecurityAuditor, RepositoryTab, ResetMode, SecretStore,
    SecurityFinding, SshKeyInfo, StashEntry, ThemeMode, UndoActionKind, UndoEntry, UndoLedger,
    WorktreeStatus,
};
use nigito_git::{
    GixGitReader, SanitizedGitConflict, SanitizedGitHistory, SanitizedGitRemote,
    SanitizedGitStaging, SanitizedGitStash, checkout_branch, create_and_checkout_branch,
    detect_hosted_repo, execute_redo_on_repo, execute_undo_on_repo, parse_github_owner_repo,
    validate_local_git_repository,
};
use nigito_graph::{GraphRow, IncrementalGraphLayout};
use nigito_security::{LocalConfigSecurityAuditor, OsSecretStore, SshKeyManager};

pub use commands::{
    CommandAction, PaletteCommand, build_palette_commands, filter_palette_commands,
};
pub use diff_layout::{
    InlineDiffRow, SideBySideCell, SideBySideRow, build_inline_rows, build_side_by_side_rows,
    diff_line_stats,
};
pub use settings::{
    AppSettings, DEFAULT_LEFT_PANEL_WIDTH, DEFAULT_RIGHT_PANEL_WIDTH, JsonFileSettingsStore,
    MAX_RECENT_REPOS, SettingsStore,
};
pub use tree_view::{BranchTreeRow, FileTreeRow, build_branch_tree_rows, build_file_tree_rows};

/// Number of commits loaded per page to keep startup instantaneous on large repositories.
pub const DEFAULT_COMMIT_PAGE_SIZE: usize = 500;

/// Isolated state owned by each open repository tab.
#[derive(Debug)]
pub struct TabSession {
    pub tab: RepositoryTab,
    pub graph_layout: IncrementalGraphLayout,
    pub undo_ledger: UndoLedger,
    pub security_findings: Vec<SecurityFinding>,
    pub file_view_mode: FileListViewMode,
    /// `None` selects the `// WIP` virtual row; `Some(i)` selects `commits[i]`.
    pub selected_commit_index: Option<usize>,
    pub refs: Vec<BranchRef>,
    pub remotes: Vec<RemoteInfo>,
    pub stashes: Vec<StashEntry>,
    pub pull_requests: Vec<PullRequestSummary>,
    pub selected_pr_number: Option<u64>,
    pub refs_by_commit: HashMap<CommitOid, Vec<BranchRef>>,
    pub commits: Vec<CommitSummary>,
    pub graph_rows: Vec<GraphRow>,
    pub has_more_commits: bool,
    pub worktree_status: WorktreeStatus,
    pub in_progress_op: Option<InProgressOperation>,
    pub diff_view_mode: DiffViewMode,
    /// `(file_path, source)` currently open in the center Diff viewer (worktree or historical commit).
    pub selected_diff_target: Option<(PathBuf, DiffSource)>,
    pub selected_diff: Option<FileDiff>,
    /// Unmerged file currently open in the center Visual Conflict Resolver (`<<<<<<<` / `=======` / `>>>>>>>`).
    pub selected_conflict: Option<ConflictFile>,
    /// Files changed by the currently selected historical commit (`selected_commit_index = Some(_)`).
    pub selected_commit_files: Vec<ChangedFile>,
    pub commit_summary: String,
    pub commit_description: String,
    pub commit_amend: bool,
    pub pull_strategy: PullStrategy,
    pub push_mode: PushMode,
    pub local_expanded: bool,
    pub remote_expanded: bool,
    pub tags_expanded: bool,
    pub stashes_expanded: bool,
    pub prs_expanded: bool,
    pub collapsed_branch_folders: HashSet<String>,
    pub refs_filter: String,
    pub commit_search_open: bool,
    pub commit_search_query: String,
    pub commit_search_matches: Vec<usize>,
    pub commit_search_cursor: Option<usize>,
    pub graph_error: Option<String>,
}

impl TabSession {
    #[must_use]
    pub fn new(tab: RepositoryTab, security_findings: Vec<SecurityFinding>) -> Self {
        Self {
            tab,
            graph_layout: IncrementalGraphLayout::new(),
            undo_ledger: UndoLedger::new(UndoLedger::DEFAULT_CAPACITY),
            security_findings,
            file_view_mode: FileListViewMode::Path,
            selected_commit_index: None,
            refs: Vec::new(),
            remotes: Vec::new(),
            stashes: Vec::new(),
            pull_requests: Vec::new(),
            selected_pr_number: None,
            refs_by_commit: HashMap::new(),
            commits: Vec::new(),
            graph_rows: Vec::new(),
            has_more_commits: false,
            worktree_status: WorktreeStatus::default(),
            in_progress_op: None,
            diff_view_mode: DiffViewMode::Inline,
            selected_diff_target: None,
            selected_diff: None,
            selected_conflict: None,
            selected_commit_files: Vec::new(),
            commit_summary: String::new(),
            commit_description: String::new(),
            commit_amend: false,
            pull_strategy: PullStrategy::Rebase,
            push_mode: PushMode::SetUpstream,
            local_expanded: true,
            remote_expanded: true,
            tags_expanded: false,
            stashes_expanded: true,
            prs_expanded: true,
            collapsed_branch_folders: HashSet::new(),
            refs_filter: String::new(),
            commit_search_open: false,
            commit_search_query: String::new(),
            commit_search_matches: Vec::new(),
            commit_search_cursor: None,
            graph_error: None,
        }
    }

    /// Loads refs, remotes, stashes, working-tree status, and the first commit page from `reader`.
    pub fn load_initial(&mut self, reader: &dyn GitReadPort, page_size: usize) {
        self.graph_error = None;
        self.graph_layout = IncrementalGraphLayout::new();
        self.commits.clear();
        self.graph_rows.clear();
        self.refs_by_commit.clear();

        match reader.list_refs(&self.tab.root_path) {
            Ok(refs) => {
                if let Some(head_ref) = refs.iter().find(|r| r.is_head) {
                    self.tab.active_branch = head_ref.name.clone();
                }
                for branch in &refs {
                    self.refs_by_commit
                        .entry(branch.target.clone())
                        .or_default()
                        .push(branch.clone());
                }
                self.refs = refs;
            }
            Err(err) => {
                self.graph_error = Some(err.to_string());
            }
        }

        if let Ok(remotes) = reader.list_remotes(&self.tab.root_path) {
            self.tab.has_remote_warning = remotes.iter().any(|r| r.health_warning.is_some());
            self.remotes = remotes;
        }

        if let Ok(stashes) = reader.list_stashes(&self.tab.root_path) {
            self.stashes = stashes;
        }

        let _ = self.refresh_worktree(reader);
        let _ = self.append_commit_page(reader, page_size);
    }

    /// Refreshes working-tree unstaged/staged status and updates the currently open inline diff if any.
    pub fn refresh_worktree(&mut self, reader: &dyn GitReadPort) -> bool {
        let new_op = SanitizedGitHistory::new().detect_in_progress(&self.tab.root_path);
        let op_changed = new_op != self.in_progress_op;
        self.in_progress_op = new_op;

        let Ok(new_status) = reader.read_worktree_status(&self.tab.root_path) else {
            return op_changed;
        };

        let changed = op_changed || (new_status != self.worktree_status);
        self.tab.wip_count = new_status.total_changes();
        self.worktree_status = new_status;

        if let Some(conflict_path) = self.selected_conflict.as_ref().map(|c| c.path.clone()) {
            let still_conflicted = self
                .worktree_status
                .unstaged
                .iter()
                .any(|f| f.path == conflict_path && f.status == FileChangeStatus::Conflicted);
            if still_conflicted {
                if changed {
                    self.selected_conflict = SanitizedGitConflict::new()
                        .read_conflict_file(&self.tab.root_path, &conflict_path)
                        .ok();
                }
            } else {
                self.selected_conflict = None;
            }
        }

        if let Some((path, source)) = self.selected_diff_target.clone() {
            match source {
                DiffSource::WorktreeStaged | DiffSource::WorktreeUnstaged => {
                    let staged = matches!(source, DiffSource::WorktreeStaged);
                    let still_present = if staged {
                        self.worktree_status.staged.iter().any(|f| f.path == path)
                    } else {
                        self.worktree_status.unstaged.iter().any(|f| f.path == path)
                    };

                    if still_present {
                        if changed {
                            self.selected_diff = reader
                                .read_file_inline_diff(&self.tab.root_path, &path, staged)
                                .ok();
                        }
                    } else {
                        self.selected_diff_target = None;
                        self.selected_diff = None;
                    }
                }
                DiffSource::Commit(_) => {}
            }
        }

        changed
    }

    pub fn open_inline_diff(
        &mut self,
        reader: &dyn GitReadPort,
        file_path: PathBuf,
        staged: bool,
    ) -> CoreResult<()> {
        let diff = reader.read_file_inline_diff(&self.tab.root_path, &file_path, staged)?;
        let source = if staged {
            DiffSource::WorktreeStaged
        } else {
            DiffSource::WorktreeUnstaged
        };
        self.selected_conflict = None;
        self.selected_diff_target = Some((file_path, source));
        self.selected_diff = Some(diff);
        self.selected_commit_index = None;
        Ok(())
    }

    pub fn open_conflict_file(
        &mut self,
        conflict_port: &dyn GitConflictPort,
        file_path: PathBuf,
    ) -> CoreResult<()> {
        let cf = conflict_port.read_conflict_file(&self.tab.root_path, &file_path)?;
        self.selected_diff_target = None;
        self.selected_diff = None;
        self.selected_commit_index = None;
        self.selected_pr_number = None;
        self.selected_conflict = Some(cf);
        Ok(())
    }

    /// Automatically opens the first conflicted file in the Visual Conflict Resolver if any exist.
    pub fn auto_open_first_conflict_if_any(&mut self, conflict_port: &dyn GitConflictPort) {
        if let Some(first_path) = self.worktree_status.first_conflicted_path().cloned() {
            let _ = self.open_conflict_file(conflict_port, first_path);
        }
    }

    pub fn open_commit_file_diff(
        &mut self,
        reader: &dyn GitReadPort,
        oid: CommitOid,
        file_path: PathBuf,
    ) -> CoreResult<()> {
        let diff = reader.read_commit_file_diff(&self.tab.root_path, &oid, &file_path)?;
        self.selected_conflict = None;
        self.selected_diff_target = Some((file_path, DiffSource::Commit(oid)));
        self.selected_diff = Some(diff);
        Ok(())
    }

    pub fn load_selected_commit_files(&mut self, reader: &dyn GitReadPort) {
        let Some(oid) = self.selected_commit().map(|c| c.oid.clone()) else {
            self.selected_commit_files.clear();
            return;
        };
        self.selected_commit_files = reader
            .read_commit_files(&self.tab.root_path, &oid)
            .unwrap_or_default();
    }

    pub fn clear_inline_diff(&mut self) {
        self.selected_diff_target = None;
        self.selected_diff = None;
        self.selected_conflict = None;
    }

    /// Streams the next page of commits and extends `graph_layout` deterministically without jumps.
    pub fn append_commit_page(&mut self, reader: &dyn GitReadPort, page_size: usize) -> usize {
        let request = CommitPageRequest {
            offset: self.commits.len(),
            limit: page_size.max(1),
            filter_query: None,
        };

        match reader.read_commit_page(&self.tab.root_path, &request) {
            Ok(page) => {
                let added = page.commits.len();
                let new_rows = self.graph_layout.push_batch(&page.commits);
                self.commits.extend(page.commits);
                self.graph_rows.extend(new_rows);
                self.has_more_commits = page.has_more;
                if !self.commit_search_query.trim().is_empty() {
                    self.recompute_commit_search_matches();
                }
                added
            }
            Err(err) => {
                self.graph_error = Some(err.to_string());
                0
            }
        }
    }

    #[must_use]
    pub fn filtered_refs(&self, scope: RefScope) -> Vec<&BranchRef> {
        let query = self.refs_filter.trim().to_ascii_lowercase();
        self.refs
            .iter()
            .filter(|r| r.scope == scope)
            .filter(|r| query.is_empty() || r.name.to_ascii_lowercase().contains(&query))
            .collect()
    }

    #[must_use]
    pub fn count_refs(&self, scope: RefScope) -> usize {
        self.refs.iter().filter(|r| r.scope == scope).count()
    }

    #[must_use]
    pub fn find_commit_index(&self, target: &CommitOid) -> Option<usize> {
        self.commits.iter().position(|c| &c.oid == target)
    }

    #[must_use]
    pub fn head_lane(&self) -> usize {
        if let Some(head_ref) = self.refs.iter().find(|r| r.is_head)
            && let Some(idx) = self.find_commit_index(&head_ref.target)
            && let Some(row) = self.graph_rows.get(idx)
        {
            return row.lane;
        }
        self.graph_rows.first().map(|r| r.lane).unwrap_or(0)
    }

    #[must_use]
    pub fn head_color_index(&self) -> usize {
        if let Some(head_ref) = self.refs.iter().find(|r| r.is_head)
            && let Some(idx) = self.find_commit_index(&head_ref.target)
            && let Some(row) = self.graph_rows.get(idx)
        {
            return row.color_index;
        }
        self.graph_rows.first().map(|r| r.color_index).unwrap_or(0)
    }

    #[must_use]
    pub fn selected_commit(&self) -> Option<&CommitSummary> {
        self.selected_commit_index
            .and_then(|idx| self.commits.get(idx))
    }

    #[must_use]
    pub fn max_lanes(&self) -> usize {
        self.graph_layout.max_lanes().max(1)
    }

    #[must_use]
    pub fn current_head_oid(&self) -> Option<CommitOid> {
        self.refs
            .iter()
            .find(|r| r.is_head)
            .map(|r| r.target.clone())
            .or_else(|| self.commits.first().map(|c| c.oid.clone()))
    }

    /// Default remote name (`origin` if configured, otherwise first available remote).
    #[must_use]
    pub fn primary_remote_name(&self) -> Option<String> {
        if self.remotes.iter().any(|r| r.name == "origin") {
            Some("origin".to_string())
        } else {
            self.remotes.first().map(|r| r.name.clone())
        }
    }

    /// Resolves `(provider, owner, repo)` if any remote points to GitHub, GitLab, or Azure DevOps (preferring `origin`).
    #[must_use]
    pub fn hosted_repo(&self) -> Option<HostedRepoRef> {
        if let Some(origin) = self.remotes.iter().find(|r| r.name == "origin")
            && let Some(parsed) = detect_hosted_repo(&origin.fetch_url)
        {
            return Some(parsed);
        }
        self.remotes
            .iter()
            .find_map(|r| detect_hosted_repo(&r.fetch_url))
    }

    /// Resolves `(owner, repo)` if any configured remote points to `github.com` (preferring `origin`).
    #[must_use]
    pub fn github_owner_repo(&self) -> Option<(String, String)> {
        if let Some(origin) = self.remotes.iter().find(|r| r.name == "origin")
            && let Some(parsed) = parse_github_owner_repo(&origin.fetch_url)
        {
            return Some(parsed);
        }
        self.remotes
            .iter()
            .find_map(|r| parse_github_owner_repo(&r.fetch_url))
    }

    /// Returns the currently selected pull request in this tab, if still present.
    #[must_use]
    pub fn selected_pull_request(&self) -> Option<&PullRequestSummary> {
        let number = self.selected_pr_number?;
        self.pull_requests.iter().find(|pr| pr.number == number)
    }

    /// Updates the DAG commit search query and returns the first matching commit index (if any).
    pub fn update_commit_search(&mut self, query: String) -> Option<usize> {
        self.commit_search_query = query;
        self.recompute_commit_search_matches();
        self.commit_search_cursor
            .and_then(|c| self.commit_search_matches.get(c).copied())
    }

    /// Recomputes matching commit indices against `subject`, `author.name`, `author.email`, and `oid`.
    pub fn recompute_commit_search_matches(&mut self) {
        let needle = self.commit_search_query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            self.commit_search_matches.clear();
            self.commit_search_cursor = None;
            return;
        }
        self.commit_search_matches = self
            .commits
            .iter()
            .enumerate()
            .filter_map(|(idx, commit)| {
                let matches = commit.subject.to_ascii_lowercase().contains(&needle)
                    || commit.author.name.to_ascii_lowercase().contains(&needle)
                    || commit.author.email.to_ascii_lowercase().contains(&needle)
                    || commit.oid.as_str().to_ascii_lowercase().starts_with(&needle);
                matches.then_some(idx)
            })
            .collect();

        if self.commit_search_matches.is_empty() {
            self.commit_search_cursor = None;
        } else {
            let next_cursor = self
                .commit_search_cursor
                .map(|c| c.min(self.commit_search_matches.len() - 1))
                .unwrap_or(0);
            self.commit_search_cursor = Some(next_cursor);
        }
    }

    /// Steps forward (`forward = true`) or backward (`forward = false`) through commit search matches.
    pub fn step_commit_search(&mut self, forward: bool) -> Option<usize> {
        let len = self.commit_search_matches.len();
        if len == 0 {
            self.commit_search_cursor = None;
            return None;
        }
        let next = match self.commit_search_cursor {
            Some(cur) if forward => (cur + 1) % len,
            Some(cur) => (cur + len - 1) % len,
            None => 0,
        };
        self.commit_search_cursor = Some(next);
        self.commit_search_matches.get(next).copied()
    }

    pub fn clear_commit_search(&mut self) {
        self.commit_search_open = false;
        self.commit_search_query.clear();
        self.commit_search_matches.clear();
        self.commit_search_cursor = None;
    }

    #[must_use]
    pub fn is_commit_search_match(&self, commit_idx: usize) -> bool {
        self.commit_search_matches.binary_search(&commit_idx).is_ok()
    }
}

/// Manages open repository tabs, OS secret vault, MRU recent repositories, and workspace preferences.
#[derive(Debug)]
pub struct WorkspaceManager {
    tabs: Vec<TabSession>,
    active_index: Option<usize>,
    recent_repos: Vec<PathBuf>,
    theme_mode: ThemeMode,
    secret_store: Arc<OsSecretStore>,
    ssh_key_manager: SshKeyManager,
    default_ssh_key: Option<PathBuf>,
    repo_ssh_keys: HashMap<PathBuf, PathBuf>,
    workspace_provider: HostingProviderKind,
    github_workspace_repos: Vec<HostedRepo>,
    left_panel_width: u16,
    right_panel_width: u16,
}

impl Default for WorkspaceManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active_index: None,
            recent_repos: Vec::new(),
            theme_mode: ThemeMode::Dark,
            secret_store: Arc::new(OsSecretStore::new()),
            ssh_key_manager: SshKeyManager::for_default_locations(),
            default_ssh_key: None,
            repo_ssh_keys: HashMap::new(),
            workspace_provider: HostingProviderKind::GitHub,
            github_workspace_repos: Vec::new(),
            left_panel_width: DEFAULT_LEFT_PANEL_WIDTH,
            right_panel_width: DEFAULT_RIGHT_PANEL_WIDTH,
        }
    }

    #[must_use]
    pub fn left_panel_width(&self) -> f32 {
        f32::from(self.left_panel_width)
    }

    #[must_use]
    pub fn right_panel_width(&self) -> f32 {
        f32::from(self.right_panel_width)
    }

    pub fn set_left_panel_width(&mut self, width: f32) {
        self.left_panel_width = width.round().clamp(180.0, 480.0) as u16;
    }

    pub fn set_right_panel_width(&mut self, width: f32) {
        self.right_panel_width = width.round().clamp(260.0, 620.0) as u16;
    }

    #[must_use]
    pub fn workspace_provider(&self) -> HostingProviderKind {
        self.workspace_provider
    }

    #[must_use]
    pub fn github_workspace_repos(&self) -> &[HostedRepo] {
        &self.github_workspace_repos
    }

    pub fn set_github_workspace_repos(&mut self, repos: Vec<HostedRepo>) {
        self.github_workspace_repos = repos;
    }

    pub fn set_hosting_workspace_repos(
        &mut self,
        provider: HostingProviderKind,
        repos: Vec<HostedRepo>,
    ) {
        self.workspace_provider = provider;
        self.github_workspace_repos = repos;
    }

    /// Retrieves the stored Personal Access Token for `provider` from the OS keyring, if any.
    pub fn provider_pat(&self, provider: HostingProviderKind) -> CoreResult<Option<RedactedSecret>> {
        Ok(self
            .secret_store
            .retrieve_host_credentials(provider.host())?
            .map(|(_, secret)| secret))
    }

    /// Retrieves the stored GitHub Personal Access Token from the OS keyring, if any.
    pub fn github_pat(&self) -> CoreResult<Option<RedactedSecret>> {
        self.provider_pat(HostingProviderKind::GitHub)
    }

    /// Updates cached pull requests for the active tab, clearing selection if the selected PR disappeared.
    pub fn set_active_pull_requests(&mut self, prs: Vec<PullRequestSummary>) {
        if let Some(session) = self.active_tab_mut() {
            session.pull_requests = prs;
            if let Some(sel) = session.selected_pr_number
                && !session.pull_requests.iter().any(|pr| pr.number == sel)
            {
                session.selected_pr_number = None;
            }
        }
    }

    /// Resolves the effective SSH identity file for `repo_path` (per-repo override -> global default -> None = system ssh-agent).
    #[must_use]
    pub fn effective_ssh_key_for_repo(&self, repo_path: Option<&Path>) -> Option<PathBuf> {
        if let Some(path) = repo_path
            && let Some(bound) = self.repo_ssh_keys.get(path)
            && bound.is_file()
        {
            return Some(bound.clone());
        }
        self.default_ssh_key.clone().filter(|p| p.is_file())
    }

    #[must_use]
    pub fn active_repo_ssh_binding(&self) -> Option<&PathBuf> {
        self.active_tab()
            .and_then(|s| self.repo_ssh_keys.get(&s.tab.root_path))
    }

    #[must_use]
    pub fn default_ssh_key(&self) -> Option<&PathBuf> {
        self.default_ssh_key.as_ref()
    }

    pub fn set_default_ssh_key(&mut self, key_path: Option<PathBuf>) {
        self.default_ssh_key = key_path;
    }

    pub fn set_active_repo_ssh_key(&mut self, key_path: Option<PathBuf>) {
        let Some(repo_root) = self.active_tab().map(|s| s.tab.root_path.clone()) else {
            return;
        };
        match key_path {
            Some(path) => {
                self.repo_ssh_keys.insert(repo_root, path);
            }
            None => {
                self.repo_ssh_keys.remove(&repo_root);
            }
        }
    }

    #[must_use]
    pub fn list_ssh_keys(&self) -> Vec<SshKeyInfo> {
        self.ssh_key_manager.list_keys(Some(&self.secret_store))
    }

    pub fn generate_ed25519_ssh_key(
        &self,
        name: &str,
        comment: &str,
        passphrase: &str,
    ) -> CoreResult<SshKeyInfo> {
        let pass_opt = (!passphrase.is_empty()).then(|| RedactedSecret::new(passphrase));
        self.ssh_key_manager.generate_ed25519_key(
            name,
            comment,
            pass_opt.as_ref(),
            Some(&self.secret_store),
            None,
        )
    }

    pub fn delete_managed_ssh_key(&mut self, key_name: &str) -> CoreResult<()> {
        let target_path = self.ssh_key_manager.managed_dir().join(key_name.trim());
        self.ssh_key_manager
            .delete_managed_key(key_name, Some(&self.secret_store))?;
        if self.default_ssh_key.as_deref() == Some(target_path.as_path()) {
            self.default_ssh_key = None;
        }
        self.repo_ssh_keys.retain(|_, v| v != &target_path);
        Ok(())
    }

    #[must_use]
    pub fn remote_adapter(&self) -> SanitizedGitRemote {
        let active_root = self.active_tab().map(|s| s.tab.root_path.as_path());
        let ssh_key = self.effective_ssh_key_for_repo(active_root);
        SanitizedGitRemote::new(Arc::clone(&self.secret_store)).with_ssh_identity_file(ssh_key)
    }

    #[must_use]
    pub fn secret_store(&self) -> &Arc<OsSecretStore> {
        &self.secret_store
    }

    pub fn store_https_pat(&self, host: &str, username: &str, token: &str) -> CoreResult<()> {
        let secret = RedactedSecret::new(token.trim());
        if secret.is_empty() {
            return Err(nigito_core::CoreError::SecretStore(
                "Personal Access Token cannot be empty".to_string(),
            ));
        }
        self.secret_store.store_pat(host, username, &secret)
    }

    pub fn delete_https_pat(&self, host: &str, username: &str) -> CoreResult<()> {
        self.secret_store.delete_pat(host, username)
    }

    #[must_use]
    pub fn theme_mode(&self) -> ThemeMode {
        self.theme_mode
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme_mode = mode;
    }

    pub fn toggle_light_dark(&mut self) -> ThemeMode {
        self.theme_mode = match self.theme_mode {
            ThemeMode::Dark | ThemeMode::System => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            other => other.next_preset(),
        };
        self.theme_mode
    }

    pub fn cycle_theme_preset(&mut self) -> ThemeMode {
        self.theme_mode = self.theme_mode.next_preset();
        self.theme_mode
    }

    pub fn restore_from_settings(&mut self, settings: &AppSettings) {
        self.theme_mode = settings.theme_mode;
        self.default_ssh_key = settings.default_ssh_key.clone();
        self.repo_ssh_keys = settings.repo_ssh_keys.clone();
        self.left_panel_width = settings.left_panel_width.clamp(180, 480);
        self.right_panel_width = settings.right_panel_width.clamp(260, 620);
        self.recent_repos = settings
            .recent_repos
            .iter()
            .take(MAX_RECENT_REPOS)
            .cloned()
            .collect();

        for path in &settings.open_repos {
            let _ = self.open_local_repository(path);
        }

        if let Some(active_path) = &settings.active_repo {
            let canonical = active_path
                .canonicalize()
                .unwrap_or_else(|_| active_path.clone());
            let target_id = RepoId::from_path(&canonical);
            if let Some(idx) = self.tabs.iter().position(|s| s.tab.id == target_id) {
                self.active_index = Some(idx);
            }
        }
    }

    #[must_use]
    pub fn to_settings(&self) -> AppSettings {
        AppSettings {
            theme_mode: self.theme_mode,
            open_repos: self
                .tabs
                .iter()
                .map(|s| s.tab.root_path.clone())
                .collect(),
            active_repo: self.active_tab().map(|s| s.tab.root_path.clone()),
            recent_repos: self.recent_repos.clone(),
            default_ssh_key: self.default_ssh_key.clone(),
            repo_ssh_keys: self.repo_ssh_keys.clone(),
            left_panel_width: self.left_panel_width,
            right_panel_width: self.right_panel_width,
        }
    }

    pub fn open_local_repository(&mut self, path: &Path) -> CoreResult<usize> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let repo_id = RepoId::from_path(&canonical);

        if let Some(existing_idx) = self.tabs.iter().position(|s| s.tab.id == repo_id) {
            self.active_index = Some(existing_idx);
            self.record_recent(canonical);
            return Ok(existing_idx);
        }

        let tab = validate_local_git_repository(&canonical)?;
        let auditor = LocalConfigSecurityAuditor;
        let findings = auditor.audit_repo_config(&canonical)?;

        let mut session = TabSession::new(tab, findings);
        let reader = GixGitReader::new();
        session.load_initial(&reader, DEFAULT_COMMIT_PAGE_SIZE);

        self.tabs.push(session);
        let idx = self.tabs.len() - 1;
        self.active_index = Some(idx);
        self.record_recent(canonical);
        Ok(idx)
    }

    pub fn refresh_active(&mut self) {
        if let Some(session) = self.active_tab_mut() {
            let reader = GixGitReader::new();
            session.load_initial(&reader, DEFAULT_COMMIT_PAGE_SIZE);
        }
    }

    pub fn poll_active_worktree_if_unlocked(&mut self) -> bool {
        let Some(session) = self.active_tab_mut() else {
            return false;
        };
        if session.tab.root_path.join(".git").join("index.lock").exists() {
            return false;
        }
        let reader = GixGitReader::new();
        session.refresh_worktree(&reader)
    }

    pub fn load_more_commits_active(&mut self) -> usize {
        if let Some(session) = self.active_tab_mut() {
            let reader = GixGitReader::new();
            session.append_commit_page(&reader, DEFAULT_COMMIT_PAGE_SIZE)
        } else {
            0
        }
    }

    pub fn stage_file_active(&mut self, file_path: &Path) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let is_conflicted = session
            .worktree_status
            .unstaged
            .iter()
            .any(|f| f.path == file_path && f.status == FileChangeStatus::Conflicted);
        if is_conflicted {
            SanitizedGitConflict::new().mark_conflict_resolved(&session.tab.root_path, file_path)?;
        } else {
            SanitizedGitStaging::new().stage_file(&session.tab.root_path, file_path)?;
        }
        session.refresh_worktree(&GixGitReader::new());
        Ok(())
    }

    pub fn stage_all_active(&mut self) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitStaging::new().stage_all(&session.tab.root_path)?;
        session.refresh_worktree(&GixGitReader::new());
        Ok(())
    }

    pub fn unstage_file_active(&mut self, file_path: &Path) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitStaging::new().unstage_file(&session.tab.root_path, file_path)?;
        session.refresh_worktree(&GixGitReader::new());
        Ok(())
    }

    pub fn unstage_all_active(&mut self) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitStaging::new().unstage_all(&session.tab.root_path)?;
        session.refresh_worktree(&GixGitReader::new());
        Ok(())
    }

    pub fn discard_file_active(&mut self, file_path: &Path) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitStaging::new().discard_file(&session.tab.root_path, file_path)?;
        session.refresh_worktree(&GixGitReader::new());
        Ok(())
    }

    pub fn commit_active(&mut self) -> CoreResult<CommitOid> {
        let Some(session) = self.active_tab_mut() else {
            return Err(nigito_core::CoreError::InvalidRepository(
                "no active repository tab".to_string(),
            ));
        };

        let before_head = session.current_head_oid();
        let request = CommitRequest {
            summary: session.commit_summary.clone(),
            description: if session.commit_description.trim().is_empty() {
                None
            } else {
                Some(session.commit_description.clone())
            },
            amend: session.commit_amend,
        };

        let new_oid = SanitizedGitStaging::new().create_commit(&session.tab.root_path, &request)?;
        session.undo_ledger.record(UndoEntry {
            description: request.summary.trim().to_string(),
            kind: if request.amend {
                UndoActionKind::AmendCommit
            } else {
                UndoActionKind::Commit
            },
            before_head,
            after_head: Some(new_oid.clone()),
        });

        session.commit_summary.clear();
        session.commit_description.clear();
        session.commit_amend = false;
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(new_oid)
    }

    // --- Hito 4: Stash / Pop, Branch, Remotes & Reflog Undo / Redo ---

    pub fn stash_push_active(&mut self, message: Option<&str>) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let label = message
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .unwrap_or("NiGiTo WIP stash")
            .to_string();
        let head = session.current_head_oid();
        SanitizedGitStash::new().stash_push(&session.tab.root_path, Some(&label), true)?;
        session.undo_ledger.record(UndoEntry {
            description: format!("Stash: {label}"),
            kind: UndoActionKind::StashPush {
                stash_message: label,
            },
            before_head: head.clone(),
            after_head: head,
        });
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn stash_pop_active(&mut self, index: usize) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let msg = session
            .stashes
            .iter()
            .find(|s| s.index == index)
            .map(|s| s.message.clone())
            .unwrap_or_else(|| "popped stash".to_string());
        let head = session.current_head_oid();
        let pop_res = SanitizedGitStash::new().stash_pop(&session.tab.root_path, index);
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        if let Err(err) = pop_res {
            session.auto_open_first_conflict_if_any(&SanitizedGitConflict::new());
            return Err(err);
        }
        session.undo_ledger.record(UndoEntry {
            description: format!("Pop stash@{{{index}}}"),
            kind: UndoActionKind::StashPop { stash_message: msg },
            before_head: head.clone(),
            after_head: head,
        });
        Ok(())
    }

    pub fn stash_drop_active(&mut self, index: usize) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitStash::new().stash_drop(&session.tab.root_path, index)?;
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn create_branch_active(&mut self, branch_name: &str) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let prev_branch = session.tab.active_branch.clone();
        let head = session.current_head_oid();
        create_and_checkout_branch(&session.tab.root_path, branch_name)?;
        let clean_name = branch_name.trim().to_string();
        session.undo_ledger.record(UndoEntry {
            description: format!("Create & checkout {clean_name}"),
            kind: UndoActionKind::CheckoutBranch {
                from_branch: prev_branch,
                to_branch: clean_name,
            },
            before_head: head.clone(),
            after_head: head,
        });
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn checkout_branch_active(&mut self, branch_name: &str) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let prev_branch = session.tab.active_branch.clone();
        if prev_branch == branch_name.trim() {
            return Ok(());
        }
        let before_head = session.current_head_oid();
        checkout_branch(&session.tab.root_path, branch_name)?;
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        let after_head = session.current_head_oid();
        session.undo_ledger.record(UndoEntry {
            description: format!("Checkout {}", branch_name.trim()),
            kind: UndoActionKind::CheckoutBranch {
                from_branch: prev_branch,
                to_branch: branch_name.trim().to_string(),
            },
            before_head,
            after_head,
        });
        Ok(())
    }

    pub fn add_remote_active(&mut self, name: &str, url: &str) -> CoreResult<()> {
        let adapter = self.remote_adapter();
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        adapter.add_remote(&session.tab.root_path, name, url)?;
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn remove_remote_active(&mut self, name: &str) -> CoreResult<()> {
        let adapter = self.remote_adapter();
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        adapter.remove_remote(&session.tab.root_path, name)?;
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn record_remote_push_barrier_active(&mut self, operation: impl Into<String>) {
        if let Some(session) = self.active_tab_mut() {
            let head = session.current_head_oid();
            session.undo_ledger.record_remote_barrier(operation, head);
        }
    }

    pub fn undo_active(&mut self) -> CoreResult<String> {
        let Some(session) = self.active_tab_mut() else {
            return Err(nigito_core::CoreError::UndoStackEmpty("undo"));
        };
        let outcome = session.undo_ledger.pop_undo()?;
        if let Err(err) = execute_undo_on_repo(&session.tab.root_path, &outcome.entry) {
            // Roll back ledger state if the Git disk operation failed.
            let _ = session.undo_ledger.pop_redo();
            session.undo_ledger.record(outcome.entry);
            return Err(err);
        }
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(outcome.entry.description)
    }

    pub fn redo_active(&mut self) -> CoreResult<String> {
        let Some(session) = self.active_tab_mut() else {
            return Err(nigito_core::CoreError::UndoStackEmpty("redo"));
        };
        let outcome = session.undo_ledger.pop_redo()?;
        execute_redo_on_repo(&session.tab.root_path, &outcome.entry)?;
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(outcome.entry.description)
    }

    pub fn select_diff_file_active(&mut self, path: PathBuf, staged: bool) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        if !staged
            && session
                .worktree_status
                .unstaged
                .iter()
                .any(|f| f.path == path && f.status == FileChangeStatus::Conflicted)
        {
            return session.open_conflict_file(&SanitizedGitConflict::new(), path);
        }
        session.open_inline_diff(&GixGitReader::new(), path, staged)
    }

    pub fn open_next_conflict_active(&mut self) -> CoreResult<Option<PathBuf>> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(None);
        };
        let Some(next_path) = session.worktree_status.first_conflicted_path().cloned() else {
            return Ok(None);
        };
        session.open_conflict_file(&SanitizedGitConflict::new(), next_path.clone())?;
        Ok(Some(next_path))
    }

    pub fn resolve_conflict_block_active(
        &mut self,
        conflict_index: usize,
        choice: ConflictResolutionChoice,
    ) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let Some(path) = session.selected_conflict.as_ref().map(|c| c.path.clone()) else {
            return Ok(());
        };
        let updated = SanitizedGitConflict::new().resolve_conflict_block(
            &session.tab.root_path,
            &path,
            conflict_index,
            choice,
        )?;
        session.selected_conflict = Some(updated);
        Ok(())
    }

    pub fn resolve_all_conflict_blocks_active(
        &mut self,
        choice: ConflictResolutionChoice,
    ) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let Some(path) = session.selected_conflict.as_ref().map(|c| c.path.clone()) else {
            return Ok(());
        };
        let updated = SanitizedGitConflict::new().resolve_all_blocks(
            &session.tab.root_path,
            &path,
            choice,
        )?;
        session.selected_conflict = Some(updated);
        Ok(())
    }

    pub fn checkout_conflict_side_active(&mut self, ours: bool) -> CoreResult<Option<PathBuf>> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(None);
        };
        let Some(path) = session.selected_conflict.as_ref().map(|c| c.path.clone()) else {
            return Ok(None);
        };
        let conflict_adapter = SanitizedGitConflict::new();
        conflict_adapter.checkout_conflict_side(&session.tab.root_path, &path, ours)?;
        session.refresh_worktree(&GixGitReader::new());
        if let Some(next_path) = session.worktree_status.first_conflicted_path().cloned() {
            session.open_conflict_file(&conflict_adapter, next_path.clone())?;
            Ok(Some(next_path))
        } else {
            session.selected_conflict = None;
            Ok(None)
        }
    }

    pub fn mark_conflict_resolved_active(&mut self) -> CoreResult<Option<PathBuf>> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(None);
        };
        let Some(path) = session.selected_conflict.as_ref().map(|c| c.path.clone()) else {
            return Ok(None);
        };
        let conflict_adapter = SanitizedGitConflict::new();
        conflict_adapter.mark_conflict_resolved(&session.tab.root_path, &path)?;
        session.refresh_worktree(&GixGitReader::new());
        if let Some(next_path) = session.worktree_status.first_conflicted_path().cloned() {
            session.open_conflict_file(&conflict_adapter, next_path.clone())?;
            Ok(Some(next_path))
        } else {
            session.selected_conflict = None;
            Ok(None)
        }
    }

    pub fn select_commit_active(&mut self, commit_idx: usize) {
        if let Some(session) = self.active_tab_mut() {
            session.clear_inline_diff();
            session.selected_commit_index = Some(commit_idx);
            session.load_selected_commit_files(&GixGitReader::new());
        }
    }

    pub fn select_commit_diff_file_active(&mut self, path: PathBuf) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let Some(oid) = session.selected_commit().map(|c| c.oid.clone()) else {
            return Ok(());
        };
        session.open_commit_file_diff(&GixGitReader::new(), oid, path)
    }

    pub fn stage_hunk_active(&mut self, hunk_index: usize) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let (Some((path, DiffSource::WorktreeUnstaged)), Some(diff)) =
            (session.selected_diff_target.clone(), session.selected_diff.as_ref())
        else {
            return Ok(());
        };
        let Some(hunk) = diff.hunks.get(hunk_index).cloned() else {
            return Ok(());
        };
        SanitizedGitStaging::new().stage_hunk(&session.tab.root_path, &path, &hunk)?;
        let reader = GixGitReader::new();
        session.refresh_worktree(&reader);
        // Re-read the active diff immediately so remaining hunks update in place.
        if session.worktree_status.unstaged.iter().any(|f| f.path == path) {
            session.selected_diff = reader
                .read_file_inline_diff(&session.tab.root_path, &path, false)
                .ok();
        }
        Ok(())
    }

    pub fn unstage_hunk_active(&mut self, hunk_index: usize) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let (Some((path, DiffSource::WorktreeStaged)), Some(diff)) =
            (session.selected_diff_target.clone(), session.selected_diff.as_ref())
        else {
            return Ok(());
        };
        let Some(hunk) = diff.hunks.get(hunk_index).cloned() else {
            return Ok(());
        };
        SanitizedGitStaging::new().unstage_hunk(&session.tab.root_path, &path, &hunk)?;
        let reader = GixGitReader::new();
        session.refresh_worktree(&reader);
        if session.worktree_status.staged.iter().any(|f| f.path == path) {
            session.selected_diff = reader
                .read_file_inline_diff(&session.tab.root_path, &path, true)
                .ok();
        }
        Ok(())
    }

    pub fn discard_hunk_active(&mut self, hunk_index: usize) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let (Some((path, DiffSource::WorktreeUnstaged)), Some(diff)) =
            (session.selected_diff_target.clone(), session.selected_diff.as_ref())
        else {
            return Ok(());
        };
        let Some(hunk) = diff.hunks.get(hunk_index).cloned() else {
            return Ok(());
        };
        SanitizedGitStaging::new().discard_hunk(&session.tab.root_path, &path, &hunk)?;
        let reader = GixGitReader::new();
        session.refresh_worktree(&reader);
        if session.worktree_status.unstaged.iter().any(|f| f.path == path) {
            session.selected_diff = reader
                .read_file_inline_diff(&session.tab.root_path, &path, false)
                .ok();
        }
        Ok(())
    }

    pub fn clear_diff_active(&mut self) {
        if let Some(session) = self.active_tab_mut() {
            session.clear_inline_diff();
        }
    }

    // --- Hito 2.2: Interactive Commit DAG Mutations ---

    pub fn create_branch_at_active(
        &mut self,
        branch_name: &str,
        target: &CommitOid,
        checkout: bool,
    ) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let prev_branch = session.tab.active_branch.clone();
        let before_head = session.current_head_oid();
        SanitizedGitHistory::new().create_branch_at(
            &session.tab.root_path,
            branch_name,
            target,
            checkout,
        )?;
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        if checkout {
            let after_head = session.current_head_oid();
            session.undo_ledger.record(UndoEntry {
                description: format!("Create & checkout {}", branch_name.trim()),
                kind: UndoActionKind::CheckoutBranch {
                    from_branch: prev_branch,
                    to_branch: branch_name.trim().to_string(),
                },
                before_head,
                after_head,
            });
        }
        Ok(())
    }

    pub fn delete_local_branch_active(&mut self, branch_name: &str) -> CoreResult<()> {
        self.delete_local_branch_with_force_active(branch_name, false)
    }

    pub fn delete_local_branch_with_force_active(
        &mut self,
        branch_name: &str,
        force: bool,
    ) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitHistory::new().delete_local_branch(&session.tab.root_path, branch_name, force)?;
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn rename_local_branch_active(&mut self, old_name: &str, new_name: &str) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitHistory::new().rename_local_branch(
            &session.tab.root_path,
            old_name,
            new_name,
        )?;
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn checkout_remote_branch_active(&mut self, remote_branch: &str) -> CoreResult<String> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(String::new());
        };
        let prev_branch = session.tab.active_branch.clone();
        let before_head = session.current_head_oid();
        let local_name = SanitizedGitHistory::new()
            .checkout_remote_branch(&session.tab.root_path, remote_branch)?;
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        let after_head = session.current_head_oid();
        session.undo_ledger.record(UndoEntry {
            description: format!("Checkout remote '{remote_branch}'"),
            kind: UndoActionKind::CheckoutBranch {
                from_branch: prev_branch,
                to_branch: local_name.clone(),
            },
            before_head,
            after_head,
        });
        Ok(local_name)
    }

    pub fn create_tag_at_active(
        &mut self,
        tag_name: &str,
        target: &CommitOid,
        message: Option<&str>,
    ) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let head = session.current_head_oid();
        SanitizedGitHistory::new().create_tag_at(
            &session.tab.root_path,
            tag_name,
            target,
            message,
        )?;
        let clean_tag = tag_name.trim().to_string();
        session.undo_ledger.record(UndoEntry {
            description: format!("Create tag {clean_tag}"),
            kind: UndoActionKind::CreateTag {
                tag_name: clean_tag,
                target: target.clone(),
            },
            before_head: head.clone(),
            after_head: head,
        });
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn delete_tag_active(&mut self, tag_name: &str) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        SanitizedGitHistory::new().delete_tag(&session.tab.root_path, tag_name)?;
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn merge_into_head_active(&mut self, source_ref_or_oid: &str) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let before_head = session.current_head_oid();
        let res = SanitizedGitHistory::new().merge_into_head(&session.tab.root_path, source_ref_or_oid);
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        if let Err(err) = res {
            session.auto_open_first_conflict_if_any(&SanitizedGitConflict::new());
            return Err(err);
        }
        let after_head = session.current_head_oid();
        session.undo_ledger.record(UndoEntry {
            description: format!("Merge '{source_ref_or_oid}'"),
            kind: UndoActionKind::HistoryMutation {
                operation: format!("merge {source_ref_or_oid}"),
            },
            before_head,
            after_head,
        });
        Ok(())
    }

    pub fn rebase_head_onto_active(&mut self, onto_ref_or_oid: &str) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let before_head = session.current_head_oid();
        let res = SanitizedGitHistory::new().rebase_head_onto(&session.tab.root_path, onto_ref_or_oid);
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        if let Err(err) = res {
            session.auto_open_first_conflict_if_any(&SanitizedGitConflict::new());
            return Err(err);
        }
        let after_head = session.current_head_oid();
        session.undo_ledger.record(UndoEntry {
            description: format!("Rebase onto '{onto_ref_or_oid}'"),
            kind: UndoActionKind::HistoryMutation {
                operation: format!("rebase {onto_ref_or_oid}"),
            },
            before_head,
            after_head,
        });
        Ok(())
    }

    pub fn cherry_pick_active(&mut self, target: &CommitOid) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let before_head = session.current_head_oid();
        let res = SanitizedGitHistory::new().cherry_pick_commit(&session.tab.root_path, target);
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        if let Err(err) = res {
            session.auto_open_first_conflict_if_any(&SanitizedGitConflict::new());
            return Err(err);
        }
        let after_head = session.current_head_oid();
        session.undo_ledger.record(UndoEntry {
            description: format!("Cherry-pick {}", target.short()),
            kind: UndoActionKind::HistoryMutation {
                operation: format!("cherry-pick {}", target.short()),
            },
            before_head,
            after_head,
        });
        Ok(())
    }

    pub fn revert_commit_active(&mut self, target: &CommitOid) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let before_head = session.current_head_oid();
        let res = SanitizedGitHistory::new().revert_commit(&session.tab.root_path, target);
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        if let Err(err) = res {
            session.auto_open_first_conflict_if_any(&SanitizedGitConflict::new());
            return Err(err);
        }
        let after_head = session.current_head_oid();
        session.undo_ledger.record(UndoEntry {
            description: format!("Revert {}", target.short()),
            kind: UndoActionKind::HistoryMutation {
                operation: format!("revert {}", target.short()),
            },
            before_head,
            after_head,
        });
        Ok(())
    }

    pub fn reset_head_to_active(&mut self, target: &CommitOid, mode: ResetMode) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let before_head = session.current_head_oid();
        SanitizedGitHistory::new().reset_head_to(&session.tab.root_path, target, mode)?;
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        let after_head = session.current_head_oid();
        session.undo_ledger.record(UndoEntry {
            description: format!("Reset ({mode:?}) to {}", target.short()),
            kind: UndoActionKind::LocalReset,
            before_head,
            after_head,
        });
        Ok(())
    }

    pub fn abort_in_progress_active(&mut self) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let Some(op) = session.in_progress_op else {
            return Ok(());
        };
        SanitizedGitHistory::new().abort_in_progress(&session.tab.root_path, op)?;
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        Ok(())
    }

    pub fn continue_in_progress_active(&mut self) -> CoreResult<()> {
        let Some(session) = self.active_tab_mut() else {
            return Ok(());
        };
        let Some(op) = session.in_progress_op else {
            return Ok(());
        };
        let res = SanitizedGitHistory::new().continue_in_progress(&session.tab.root_path, op);
        session.clear_inline_diff();
        session.load_initial(&GixGitReader::new(), DEFAULT_COMMIT_PAGE_SIZE);
        if res.is_err() {
            session.auto_open_first_conflict_if_any(&SanitizedGitConflict::new());
        }
        res
    }

    pub fn push_tab(&mut self, tab: RepositoryTab) -> usize {
        if let Some(existing_idx) = self.tabs.iter().position(|s| s.tab.id == tab.id) {
            self.active_index = Some(existing_idx);
            return existing_idx;
        }
        let path = tab.root_path.clone();
        self.tabs.push(TabSession::new(tab, Vec::new()));
        let idx = self.tabs.len() - 1;
        self.active_index = Some(idx);
        self.record_recent(path);
        idx
    }

    pub fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active_index = Some(index);
        }
    }

    pub fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.active_index = None;
        } else if let Some(active) = self.active_index {
            if active >= self.tabs.len() {
                self.active_index = Some(self.tabs.len() - 1);
            } else if index < active {
                self.active_index = Some(active - 1);
            }
        }
    }

    pub fn record_recent(&mut self, path: PathBuf) {
        self.recent_repos.retain(|existing| existing != &path);
        self.recent_repos.insert(0, path);
        self.recent_repos.truncate(MAX_RECENT_REPOS);
    }

    #[must_use]
    pub fn recent_repos(&self) -> &[PathBuf] {
        &self.recent_repos
    }

    #[must_use]
    pub fn tabs(&self) -> &[TabSession] {
        &self.tabs
    }

    #[must_use]
    pub fn active_index(&self) -> Option<usize> {
        self.active_index
    }

    #[must_use]
    pub fn active_tab(&self) -> Option<&TabSession> {
        self.active_index.and_then(|i| self.tabs.get(i))
    }

    #[must_use]
    pub fn active_tab_mut(&mut self) -> Option<&mut TabSession> {
        self.active_index.and_then(|i| self.tabs.get_mut(i))
    }
}

#[cfg(test)]
mod tests {
    use nigito_core::{CommitPage, Signature};

    use super::*;

    fn oid(n: u64) -> CommitOid {
        CommitOid::new(format!("{n:040x}")).expect("valid oid")
    }

    struct StubGitReader {
        commits: Vec<CommitSummary>,
        refs: Vec<BranchRef>,
    }

    impl GitReadPort for StubGitReader {
        fn inspect_repository(&self, repo_path: &Path) -> CoreResult<RepositoryTab> {
            Ok(sample_tab(&repo_path.display().to_string()))
        }

        fn list_refs(&self, _repo_path: &Path) -> CoreResult<Vec<BranchRef>> {
            Ok(self.refs.clone())
        }

        fn list_remotes(&self, _repo_path: &Path) -> CoreResult<Vec<RemoteInfo>> {
            Ok(Vec::new())
        }

        fn read_commit_page(
            &self,
            _repo_path: &Path,
            request: &CommitPageRequest,
        ) -> CoreResult<CommitPage> {
            let start = request.offset.min(self.commits.len());
            let end = (start + request.limit).min(self.commits.len());
            Ok(CommitPage {
                commits: self.commits[start..end].to_vec(),
                has_more: end < self.commits.len(),
            })
        }

        fn read_worktree_status(&self, _repo_path: &Path) -> CoreResult<WorktreeStatus> {
            Ok(WorktreeStatus::default())
        }

        fn read_file_inline_diff(
            &self,
            _repo_path: &Path,
            file_path: &Path,
            _staged: bool,
        ) -> CoreResult<FileDiff> {
            Ok(FileDiff {
                path: file_path.to_path_buf(),
                is_binary: false,
                hunks: Vec::new(),
            })
        }

        fn read_commit_files(
            &self,
            _repo_path: &Path,
            _oid: &CommitOid,
        ) -> CoreResult<Vec<ChangedFile>> {
            Ok(Vec::new())
        }

        fn read_commit_file_diff(
            &self,
            _repo_path: &Path,
            _oid: &CommitOid,
            file_path: &Path,
        ) -> CoreResult<FileDiff> {
            Ok(FileDiff {
                path: file_path.to_path_buf(),
                is_binary: false,
                hunks: Vec::new(),
            })
        }

        fn list_stashes(&self, _repo_path: &Path) -> CoreResult<Vec<StashEntry>> {
            Ok(Vec::new())
        }
    }

    fn sample_tab(name: &str) -> RepositoryTab {
        RepositoryTab {
            id: RepoId(format!("/repos/{name}")),
            display_name: name.to_string(),
            root_path: PathBuf::from(format!("/repos/{name}")),
            active_branch: "develop".to_string(),
            wip_count: 2,
            has_remote_warning: false,
        }
    }

    #[test]
    fn manages_multi_repo_tabs_and_deduplicates() {
        let mut manager = WorkspaceManager::new();
        let idx0 = manager.push_tab(sample_tab("ShopCart"));
        let idx1 = manager.push_tab(sample_tab("NiGiTo"));
        let dup = manager.push_tab(sample_tab("ShopCart"));

        assert_eq!(idx0, 0);
        assert_eq!(idx1, 1);
        assert_eq!(dup, 0);
        assert_eq!(manager.tabs().len(), 2);
        assert_eq!(manager.active_index(), Some(0));

        manager.close_tab(0);
        assert_eq!(manager.tabs().len(), 1);
        assert_eq!(manager.active_tab().unwrap().tab.display_name, "NiGiTo");
    }

    #[test]
    fn toggles_light_and_dark_themes() {
        let mut manager = WorkspaceManager::new();
        assert_eq!(manager.theme_mode(), ThemeMode::Dark);
        assert_eq!(manager.toggle_light_dark(), ThemeMode::Light);
        assert_eq!(manager.toggle_light_dark(), ThemeMode::Dark);
    }

    #[test]
    fn caps_and_deduplicates_recent_repositories_mru() {
        let mut manager = WorkspaceManager::new();
        for i in 0..15 {
            manager.record_recent(PathBuf::from(format!("/repos/r{i}")));
        }
        assert_eq!(manager.recent_repos().len(), MAX_RECENT_REPOS);
        assert_eq!(manager.recent_repos()[0], PathBuf::from("/repos/r14"));

        manager.record_recent(PathBuf::from("/repos/r10"));
        assert_eq!(manager.recent_repos()[0], PathBuf::from("/repos/r10"));
        assert_eq!(manager.recent_repos().len(), MAX_RECENT_REPOS);
    }

    #[test]
    fn snapshots_settings_for_persistence() {
        let mut manager = WorkspaceManager::new();
        manager.set_theme_mode(ThemeMode::Light);
        manager.push_tab(sample_tab("Alpha"));
        manager.push_tab(sample_tab("Beta"));

        let snapshot = manager.to_settings();
        assert_eq!(snapshot.theme_mode, ThemeMode::Light);
        assert_eq!(snapshot.open_repos.len(), 2);
        assert_eq!(snapshot.active_repo, Some(PathBuf::from("/repos/Beta")));
    }

    #[test]
    fn tab_session_streams_pages_and_indexes_refs_by_commit() {
        let commits: Vec<CommitSummary> = (1..=5)
            .rev()
            .map(|n| CommitSummary {
                oid: oid(n),
                parents: if n > 1 { vec![oid(n - 1)] } else { vec![] },
                subject: format!("commit {n}"),
                body_preview: None,
                author: Signature {
                    name: "Dev".to_string(),
                    email: "dev@nigito.dev".to_string(),
                    timestamp_unix: 1_700_000_000 + n as i64,
                },
            })
            .collect();

        let refs = vec![
            BranchRef {
                name: "develop".to_string(),
                full_name: "refs/heads/develop".to_string(),
                scope: RefScope::Local,
                target: oid(5),
                is_head: true,
                upstream: None,
                ahead: 0,
                behind: 0,
            },
            BranchRef {
                name: "origin/develop".to_string(),
                full_name: "refs/remotes/origin/develop".to_string(),
                scope: RefScope::Remote,
                target: oid(4),
                is_head: false,
                upstream: None,
                ahead: 0,
                behind: 0,
            },
        ];

        let reader = StubGitReader { commits, refs };
        let mut session = TabSession::new(sample_tab("Demo"), Vec::new());

        session.load_initial(&reader, 2);
        assert_eq!(session.commits.len(), 2);
        assert_eq!(session.graph_rows.len(), 2);
        assert!(session.has_more_commits);
        assert_eq!(session.refs_by_commit.get(&oid(5)).map(Vec::len), Some(1));
        assert_eq!(session.find_commit_index(&oid(4)), Some(1));

        let added = session.append_commit_page(&reader, 10);
        assert_eq!(added, 3);
        assert_eq!(session.commits.len(), 5);
        assert_eq!(session.graph_rows.len(), 5);
        assert!(!session.has_more_commits);

        session.refs_filter = "origin".to_string();
        assert_eq!(session.filtered_refs(RefScope::Local).len(), 0);
        assert_eq!(session.filtered_refs(RefScope::Remote).len(), 1);
    }

    #[test]
    fn detects_github_owner_repo_and_tracks_selected_pull_request() {
        let mut manager = WorkspaceManager::new();
        manager.push_tab(sample_tab("NiGiTo"));

        {
            let session = manager.active_tab_mut().expect("active tab");
            session.remotes = vec![
                RemoteInfo {
                    name: "upstream".to_string(),
                    fetch_url: "https://github.com/org-a/upstream-repo.git".to_string(),
                    push_url: Some("https://github.com/org-a/upstream-repo.git".to_string()),
                    transport: nigito_core::RemoteTransport::Https,
                    health_warning: None,
                },
                RemoteInfo {
                    name: "origin".to_string(),
                    fetch_url: "git@github.com:cflores/NiGiTo.git".to_string(),
                    push_url: Some("git@github.com:cflores/NiGiTo.git".to_string()),
                    transport: nigito_core::RemoteTransport::Ssh,
                    health_warning: None,
                },
            ];
            assert_eq!(
                session.github_owner_repo(),
                Some(("cflores".to_string(), "NiGiTo".to_string()))
            );
            session.selected_pr_number = Some(42);
        }

        let pr = PullRequestSummary {
            number: 42,
            title: "Add GitHub Workspace sync".to_string(),
            body: Some("Implements HostingProviderPort".to_string()),
            state: nigito_core::PullRequestState::Open,
            is_draft: false,
            author: "cflores".to_string(),
            head_branch: "feature/002-phase2-core".to_string(),
            base_branch: "develop".to_string(),
            html_url: "https://github.com/cflores/NiGiTo/pull/42".to_string(),
        };
        manager.set_active_pull_requests(vec![pr]);
        assert_eq!(
            manager
                .active_tab()
                .and_then(TabSession::selected_pull_request)
                .map(|p| p.number),
            Some(42)
        );

        // Clearing PR list automatically clears stale selection.
        manager.set_active_pull_requests(Vec::new());
        assert!(
            manager
                .active_tab()
                .and_then(TabSession::selected_pull_request)
                .is_none()
        );
    }

    #[test]
    fn searches_and_steps_through_dag_commits_by_subject_author_and_sha() {
        let commits = vec![
            CommitSummary {
                oid: oid(101),
                parents: vec![oid(100)],
                subject: "feat: add command palette".to_string(),
                body_preview: None,
                author: Signature {
                    name: "Alice".to_string(),
                    email: "alice@nigito.dev".to_string(),
                    timestamp_unix: 1_700_000_101,
                },
            },
            CommitSummary {
                oid: oid(100),
                parents: vec![oid(99)],
                subject: "fix: graph lane wrap".to_string(),
                body_preview: None,
                author: Signature {
                    name: "Bob".to_string(),
                    email: "bob@nigito.dev".to_string(),
                    timestamp_unix: 1_700_000_100,
                },
            },
            CommitSummary {
                oid: oid(99),
                parents: vec![],
                subject: "feat: initial palette icons".to_string(),
                body_preview: None,
                author: Signature {
                    name: "Alice".to_string(),
                    email: "alice@nigito.dev".to_string(),
                    timestamp_unix: 1_700_000_099,
                },
            },
        ];

        let reader = StubGitReader {
            commits,
            refs: Vec::new(),
        };
        let mut session = TabSession::new(sample_tab("SearchRepo"), Vec::new());
        session.load_initial(&reader, 10);

        let first = session.update_commit_search("palette".to_string());
        assert_eq!(first, Some(0));
        assert_eq!(session.commit_search_matches, vec![0, 2]);
        assert!(session.is_commit_search_match(0));
        assert!(!session.is_commit_search_match(1));
        assert!(session.is_commit_search_match(2));

        assert_eq!(session.step_commit_search(true), Some(2));
        assert_eq!(session.step_commit_search(true), Some(0));
        assert_eq!(session.step_commit_search(false), Some(2));

        // Search by author name
        assert_eq!(session.update_commit_search("bob".to_string()), Some(1));
        assert_eq!(session.commit_search_matches, vec![1]);

        session.clear_commit_search();
        assert!(session.commit_search_matches.is_empty());
        assert_eq!(session.commit_search_cursor, None);
    }

    struct StubConflictReader;

    impl GitConflictPort for StubConflictReader {
        fn read_conflict_file(
            &self,
            _repo_path: &Path,
            file_path: &Path,
        ) -> CoreResult<ConflictFile> {
            Ok(nigito_git::parse_conflict_text(
                file_path,
                "<<<<<<< HEAD\nlet x = 1;\n=======\nlet x = 2;\n>>>>>>> feature/x\n",
            ))
        }

        fn resolve_conflict_block(
            &self,
            _repo_path: &Path,
            file_path: &Path,
            _conflict_index: usize,
            _choice: ConflictResolutionChoice,
        ) -> CoreResult<ConflictFile> {
            Ok(nigito_git::parse_conflict_text(file_path, "let x = 2;\n"))
        }

        fn resolve_all_blocks(
            &self,
            _repo_path: &Path,
            file_path: &Path,
            _choice: ConflictResolutionChoice,
        ) -> CoreResult<ConflictFile> {
            Ok(nigito_git::parse_conflict_text(file_path, "let x = 2;\n"))
        }

        fn checkout_conflict_side(
            &self,
            _repo_path: &Path,
            _file_path: &Path,
            _ours: bool,
        ) -> CoreResult<()> {
            Ok(())
        }

        fn mark_conflict_resolved(
            &self,
            _repo_path: &Path,
            _file_path: &Path,
        ) -> CoreResult<()> {
            Ok(())
        }
    }

    #[test]
    fn opening_conflict_file_clears_diff_selection_and_exposes_palette_command() {
        let mut manager = WorkspaceManager::new();
        manager.push_tab(sample_tab("ConflictRepo"));

        {
            let session = manager.active_tab_mut().expect("active tab");
            session.selected_commit_index = Some(0);
            session.worktree_status.unstaged.push(ChangedFile {
                path: PathBuf::from("src/lib.rs"),
                old_path: None,
                status: FileChangeStatus::Conflicted,
                is_binary: false,
            });
            session
                .open_conflict_file(&StubConflictReader, PathBuf::from("src/lib.rs"))
                .expect("open conflict");
            assert_eq!(session.selected_commit_index, None);
            assert!(session.selected_diff.is_none());
            assert_eq!(
                session
                    .selected_conflict
                    .as_ref()
                    .map(ConflictFile::conflict_count),
                Some(1)
            );
        }

        let cmds = build_palette_commands(&manager);
        assert!(
            cmds.iter()
                .any(|c| c.action == CommandAction::OpenNextConflict)
        );
    }
}
