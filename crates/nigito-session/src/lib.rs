#![forbid(unsafe_code)]

//! Multi-tab repository session lifecycle, workspace persistence,
//! paginated commit graph caching, and per-tab Undo/Redo orchestration.

pub mod settings;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nigito_core::{
    BranchRef, CommitOid, CommitPageRequest, CommitSummary, CoreResult, FileListViewMode,
    GitReadPort, RefScope, RemoteInfo, RepoId, RepoSecurityAuditor, RepositoryTab,
    SecurityFinding, ThemeMode, UndoLedger,
};
use nigito_git::{GixGitReader, validate_local_git_repository};
use nigito_graph::{GraphRow, IncrementalGraphLayout};
use nigito_security::LocalConfigSecurityAuditor;

pub use settings::{AppSettings, JsonFileSettingsStore, MAX_RECENT_REPOS, SettingsStore};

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
    pub refs_by_commit: HashMap<CommitOid, Vec<BranchRef>>,
    pub commits: Vec<CommitSummary>,
    pub graph_rows: Vec<GraphRow>,
    pub has_more_commits: bool,
    pub local_expanded: bool,
    pub remote_expanded: bool,
    pub tags_expanded: bool,
    pub refs_filter: String,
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
            refs_by_commit: HashMap::new(),
            commits: Vec::new(),
            graph_rows: Vec::new(),
            has_more_commits: false,
            local_expanded: true,
            remote_expanded: true,
            tags_expanded: false,
            refs_filter: String::new(),
            graph_error: None,
        }
    }

    /// Loads refs, remotes, and the first commit page from `reader`, resetting incremental layout.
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

        let _ = self.append_commit_page(reader, page_size);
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
                added
            }
            Err(err) => {
                self.graph_error = Some(err.to_string());
                0
            }
        }
    }

    /// Filters refs by scope (`Local` / `Remote` / `Tag`) and current sidebar query.
    #[must_use]
    pub fn filtered_refs(&self, scope: RefScope) -> Vec<&BranchRef> {
        let query = self.refs_filter.trim().to_ascii_lowercase();
        self.refs
            .iter()
            .filter(|r| r.scope == scope)
            .filter(|r| query.is_empty() || r.name.to_ascii_lowercase().contains(&query))
            .collect()
    }

    /// Counts total refs of a given scope (unfiltered).
    #[must_use]
    pub fn count_refs(&self, scope: RefScope) -> usize {
        self.refs.iter().filter(|r| r.scope == scope).count()
    }

    /// Locates a commit's row index in the currently loaded pages (for sidebar jump-to-ref).
    #[must_use]
    pub fn find_commit_index(&self, target: &CommitOid) -> Option<usize> {
        self.commits.iter().position(|c| &c.oid == target)
    }

    /// Returns the lane index of the checked-out `HEAD` commit so `// WIP` connects cleanly to it.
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

    /// Returns the color index of the checked-out `HEAD` commit for the `// WIP` dashed connector.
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

    /// Returns the currently selected commit summary, or `None` when `// WIP` is selected.
    #[must_use]
    pub fn selected_commit(&self) -> Option<&CommitSummary> {
        self.selected_commit_index
            .and_then(|idx| self.commits.get(idx))
    }

    /// Maximum lane width observed across loaded rows (clamped to at least 1).
    #[must_use]
    pub fn max_lanes(&self) -> usize {
        self.graph_layout.max_lanes().max(1)
    }
}

/// Manages open repository tabs, MRU recent repositories, and global workspace preferences.
#[derive(Debug)]
pub struct WorkspaceManager {
    tabs: Vec<TabSession>,
    active_index: Option<usize>,
    recent_repos: Vec<PathBuf>,
    theme_mode: ThemeMode,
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
        }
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
        };
        self.theme_mode
    }

    /// Restores theme, open repository tabs, active focus, and recent list from persisted settings.
    /// Repositories that no longer exist on disk are skipped without failing startup.
    pub fn restore_from_settings(&mut self, settings: &AppSettings) {
        self.theme_mode = settings.theme_mode;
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

    /// Snapshots current workspace state for atomic XDG settings persistence.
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
        }
    }

    /// Opens a local repository in a new tab (or focuses it if already open),
    /// auditing `.git/config` and loading refs + the initial paginated commit graph via `gix`.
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

    /// Reloads refs and first commit page for the active repository tab.
    pub fn refresh_active(&mut self) {
        if let Some(session) = self.active_tab_mut() {
            let reader = GixGitReader::new();
            session.load_initial(&reader, DEFAULT_COMMIT_PAGE_SIZE);
        }
    }

    /// Loads the next commit page for the active tab (for large-scale repositories).
    pub fn load_more_commits_active(&mut self) -> usize {
        if let Some(session) = self.active_tab_mut() {
            let reader = GixGitReader::new();
            session.append_commit_page(&reader, DEFAULT_COMMIT_PAGE_SIZE)
        } else {
            0
        }
    }

    /// Registers a synthetic/preview tab (useful for unit tests).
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

    /// Records a repository path at the front of the MRU recent list.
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
    use nigito_core::{CommitPage, FileDiff, Signature, StashEntry, WorktreeStatus};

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
}
