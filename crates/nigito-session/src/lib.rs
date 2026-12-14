#![forbid(unsafe_code)]

//! Multi-tab repository session lifecycle, workspace persistence,
//! debounced file watching, and per-tab Undo/Redo orchestration.

pub mod settings;

use std::path::{Path, PathBuf};

use nigito_core::{
    CoreResult, FileListViewMode, RepoId, RepoSecurityAuditor, RepositoryTab, SecurityFinding,
    ThemeMode, UndoLedger,
};
use nigito_git::validate_local_git_repository;
use nigito_graph::IncrementalGraphLayout;
use nigito_security::LocalConfigSecurityAuditor;

pub use settings::{AppSettings, JsonFileSettingsStore, MAX_RECENT_REPOS, SettingsStore};

/// Isolated state owned by each open repository tab.
#[derive(Debug)]
pub struct TabSession {
    pub tab: RepositoryTab,
    pub graph_layout: IncrementalGraphLayout,
    pub undo_ledger: UndoLedger,
    pub security_findings: Vec<SecurityFinding>,
    pub file_view_mode: FileListViewMode,
    pub selected_wip: bool,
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
            selected_wip: true,
        }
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
    /// auditing `.git/config` before registering the session.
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

        self.tabs.push(TabSession::new(tab, findings));
        let idx = self.tabs.len() - 1;
        self.active_index = Some(idx);
        self.record_recent(canonical);
        Ok(idx)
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
    use super::*;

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
}
