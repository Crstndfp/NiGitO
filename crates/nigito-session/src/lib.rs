#![forbid(unsafe_code)]

//! Multi-tab repository session lifecycle, debounced file watching,
//! and per-tab Undo/Redo orchestration.

use std::path::Path;

use nigito_core::{
    CoreResult, FileListViewMode, RepoId, RepoSecurityAuditor, RepositoryTab, SecurityFinding,
    ThemeMode, UndoLedger,
};
use nigito_git::validate_local_git_repository;
use nigito_graph::IncrementalGraphLayout;
use nigito_security::LocalConfigSecurityAuditor;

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

/// Manages open repository tabs and global workspace preferences.
#[derive(Debug)]
pub struct WorkspaceManager {
    tabs: Vec<TabSession>,
    active_index: Option<usize>,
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

    /// Opens a local repository in a new tab (or focuses it if already open),
    /// auditing `.git/config` before registering the session.
    pub fn open_local_repository(&mut self, path: &Path) -> CoreResult<usize> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let repo_id = RepoId::from_path(&canonical);

        if let Some(existing_idx) = self.tabs.iter().position(|s| s.tab.id == repo_id) {
            self.active_index = Some(existing_idx);
            return Ok(existing_idx);
        }

        let tab = validate_local_git_repository(&canonical)?;
        let auditor = LocalConfigSecurityAuditor;
        let findings = auditor.audit_repo_config(&canonical)?;

        self.tabs.push(TabSession::new(tab, findings));
        let idx = self.tabs.len() - 1;
        self.active_index = Some(idx);
        Ok(idx)
    }

    /// Registers a synthetic/preview tab (useful for empty-state onboarding and unit tests).
    pub fn push_tab(&mut self, tab: RepositoryTab) -> usize {
        if let Some(existing_idx) = self.tabs.iter().position(|s| s.tab.id == tab.id) {
            self.active_index = Some(existing_idx);
            return existing_idx;
        }
        self.tabs.push(TabSession::new(tab, Vec::new()));
        let idx = self.tabs.len() - 1;
        self.active_index = Some(idx);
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
    use std::path::PathBuf;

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
}
