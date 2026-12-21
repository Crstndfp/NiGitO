use nigito_core::{RefScope, ThemeMode};

use crate::WorkspaceManager;

/// Action executed when a user selects an entry from the Linear/Zed Command Palette (`Ctrl+K`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandAction {
    Fetch,
    Pull,
    Push,
    RefreshRepo,
    Undo,
    Redo,
    StashPush,
    StashPopLatest,
    OpenCreateBranch,
    OpenRemotes,
    OpenGitHubWorkspace,
    OpenSshKeys,
    OpenPatVault,
    OpenCloneRepo,
    OpenLocalRepo,
    ToggleTheme,
    SetTheme(ThemeMode),
    OpenCommitSearch,
    OpenNextConflict,
    RefreshPullRequests,
    OpenCreatePullRequest,
    SwitchTab(usize),
    CheckoutBranch(String),
}

/// Single searchable entry rendered in the Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteCommand {
    pub id: String,
    pub title: String,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
    pub action: CommandAction,
}

/// Builds the full list of context-aware Command Palette actions for the current workspace state.
#[must_use]
pub fn build_palette_commands(workspace: &WorkspaceManager) -> Vec<PaletteCommand> {
    let mut commands = Vec::new();
    let active = workspace.active_tab();
    let has_repo = active.is_some();

    if has_repo {
        commands.push(PaletteCommand {
            id: "git.search_commits".to_string(),
            title: "Search Commits in Graph".to_string(),
            category: "Navigation",
            shortcut: Some("Ctrl+F"),
            action: CommandAction::OpenCommitSearch,
        });
        commands.push(PaletteCommand {
            id: "git.fetch".to_string(),
            title: "Fetch from Primary Remote".to_string(),
            category: "Remote",
            shortcut: None,
            action: CommandAction::Fetch,
        });
        commands.push(PaletteCommand {
            id: "git.pull".to_string(),
            title: "Pull Active Branch".to_string(),
            category: "Remote",
            shortcut: None,
            action: CommandAction::Pull,
        });
        commands.push(PaletteCommand {
            id: "git.push".to_string(),
            title: "Push Active Branch".to_string(),
            category: "Remote",
            shortcut: None,
            action: CommandAction::Push,
        });
        commands.push(PaletteCommand {
            id: "git.refresh".to_string(),
            title: "Refresh Active Repository".to_string(),
            category: "Repository",
            shortcut: None,
            action: CommandAction::RefreshRepo,
        });
        commands.push(PaletteCommand {
            id: "git.create_branch".to_string(),
            title: "Create & Checkout Branch".to_string(),
            category: "Branch",
            shortcut: None,
            action: CommandAction::OpenCreateBranch,
        });
        commands.push(PaletteCommand {
            id: "git.remotes".to_string(),
            title: "Manage Remotes & Pull/Push Policies".to_string(),
            category: "Remote",
            shortcut: None,
            action: CommandAction::OpenRemotes,
        });
    }

    if let Some(session) = active {
        let conflict_count = session.worktree_status.conflicted_count();
        if conflict_count > 0 {
            commands.push(PaletteCommand {
                id: "git.resolve_conflict".to_string(),
                title: format!("Resolve Next Merge Conflict ({conflict_count} remaining)"),
                category: "Conflicts",
                shortcut: None,
                action: CommandAction::OpenNextConflict,
            });
        }
        if session.undo_ledger.can_undo() {
            commands.push(PaletteCommand {
                id: "git.undo".to_string(),
                title: "Undo Last Local Git Action".to_string(),
                category: "History",
                shortcut: None,
                action: CommandAction::Undo,
            });
        }
        if session.undo_ledger.can_redo() {
            commands.push(PaletteCommand {
                id: "git.redo".to_string(),
                title: "Redo Undone Git Action".to_string(),
                category: "History",
                shortcut: None,
                action: CommandAction::Redo,
            });
        }
        if !session.worktree_status.is_clean() {
            commands.push(PaletteCommand {
                id: "git.stash_push".to_string(),
                title: "Stash Working Tree Changes".to_string(),
                category: "Stash",
                shortcut: None,
                action: CommandAction::StashPush,
            });
        }
        if !session.stashes.is_empty() {
            commands.push(PaletteCommand {
                id: "git.stash_pop".to_string(),
                title: "Pop Latest Stash (stash@{0})".to_string(),
                category: "Stash",
                shortcut: None,
                action: CommandAction::StashPopLatest,
            });
        }
        if let Some(hosted) = session.hosted_repo() {
            let provider_name = hosted.provider.label();
            commands.push(PaletteCommand {
                id: "hosting.refresh_prs".to_string(),
                title: format!("Refresh {provider_name} Pull / Merge Requests"),
                category: provider_name,
                shortcut: None,
                action: CommandAction::RefreshPullRequests,
            });
            commands.push(PaletteCommand {
                id: "hosting.create_pr".to_string(),
                title: format!("Create {provider_name} Pull / Merge Request"),
                category: provider_name,
                shortcut: None,
                action: CommandAction::OpenCreatePullRequest,
            });
        }
    }

    // Global workspace & security commands
    commands.push(PaletteCommand {
        id: "workspace.hosting".to_string(),
        title: "Hosting Workspaces (GitHub / GitLab / Azure DevOps)".to_string(),
        category: "Workspaces",
        shortcut: None,
        action: CommandAction::OpenGitHubWorkspace,
    });
    commands.push(PaletteCommand {
        id: "security.ssh_keys".to_string(),
        title: "Manage SSH Keys (ed25519)".to_string(),
        category: "Security",
        shortcut: None,
        action: CommandAction::OpenSshKeys,
    });
    commands.push(PaletteCommand {
        id: "security.pat_vault".to_string(),
        title: "Open HTTPS PAT Vault (OS Keyring)".to_string(),
        category: "Security",
        shortcut: None,
        action: CommandAction::OpenPatVault,
    });
    commands.push(PaletteCommand {
        id: "workspace.open_repo".to_string(),
        title: "Open Local Git Repository...".to_string(),
        category: "Workspace",
        shortcut: None,
        action: CommandAction::OpenLocalRepo,
    });
    commands.push(PaletteCommand {
        id: "workspace.clone_repo".to_string(),
        title: "Clone Remote Repository (SSH / HTTPS)...".to_string(),
        category: "Workspace",
        shortcut: None,
        action: CommandAction::OpenCloneRepo,
    });
    commands.push(PaletteCommand {
        id: "ui.toggle_theme".to_string(),
        title: "Cycle Theme (Light / Dark / Monokai Pro)".to_string(),
        category: "Appearance",
        shortcut: None,
        action: CommandAction::ToggleTheme,
    });
    for &preset in ThemeMode::all_presets() {
        commands.push(PaletteCommand {
            id: format!("ui.theme.{}", preset.label().to_ascii_lowercase().replace(' ', "_")),
            title: format!("Theme: {}", preset.label()),
            category: "Appearance",
            shortcut: None,
            action: CommandAction::SetTheme(preset),
        });
    }

    // Dynamic tab switching commands
    let active_idx = workspace.active_index();
    for (idx, tab_session) in workspace.tabs().iter().enumerate() {
        if Some(idx) != active_idx {
            commands.push(PaletteCommand {
                id: format!("tab.switch.{idx}"),
                title: format!("Switch Tab: {}", tab_session.tab.display_name),
                category: "Tab",
                shortcut: None,
                action: CommandAction::SwitchTab(idx),
            });
        }
    }

    // Dynamic local branch checkout commands
    if let Some(session) = active {
        for branch in session
            .refs
            .iter()
            .filter(|r| r.scope == RefScope::Local && !r.is_head)
        {
            commands.push(PaletteCommand {
                id: format!("branch.checkout.{}", branch.name),
                title: format!("Checkout Branch: {}", branch.name),
                category: "Branch",
                shortcut: None,
                action: CommandAction::CheckoutBranch(branch.name.clone()),
            });
        }
    }

    commands
}

/// Filters palette commands using multi-token case-insensitive matching across title & category.
#[must_use]
pub fn filter_palette_commands<'a>(
    commands: &'a [PaletteCommand],
    query: &str,
) -> Vec<&'a PaletteCommand> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();

    if tokens.is_empty() {
        return commands.iter().collect();
    }

    commands
        .iter()
        .filter(|cmd| {
            let haystack = format!("{} {}", cmd.category, cmd.title).to_ascii_lowercase();
            tokens.iter().all(|tok| haystack.contains(tok))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use nigito_core::{BranchRef, CommitOid, RepoId, RepositoryTab};

    use super::*;

    fn sample_tab(name: &str) -> RepositoryTab {
        RepositoryTab {
            id: RepoId(format!("/repos/{name}")),
            display_name: name.to_string(),
            root_path: PathBuf::from(format!("/repos/{name}")),
            active_branch: "develop".to_string(),
            wip_count: 0,
            has_remote_warning: false,
        }
    }

    #[test]
    fn builds_and_filters_context_aware_palette_commands() {
        let mut manager = WorkspaceManager::new();
        manager.push_tab(sample_tab("Alpha"));
        manager.push_tab(sample_tab("Beta"));
        if let Some(session) = manager.active_tab_mut() {
            session.refs.push(BranchRef {
                name: "feature/palette".to_string(),
                full_name: "refs/heads/feature/palette".to_string(),
                scope: RefScope::Local,
                target: CommitOid::new("a".repeat(40)).expect("oid"),
                is_head: false,
                upstream: None,
                ahead: 0,
                behind: 0,
            });
        }

        let all = build_palette_commands(&manager);
        assert!(all.iter().any(|c| c.action == CommandAction::Fetch));
        assert!(all.iter().any(|c| c.action == CommandAction::SwitchTab(0)));
        assert!(
            all.iter()
                .any(|c| c.action == CommandAction::CheckoutBranch("feature/palette".to_string()))
        );

        let filtered = filter_palette_commands(&all, "branch palette");
        assert_eq!(filtered.len(), 1);
        assert_eq!(
            filtered[0].action,
            CommandAction::CheckoutBranch("feature/palette".to_string())
        );

        let theme_matches = filter_palette_commands(&all, "monokai octagon");
        assert_eq!(theme_matches.len(), 1);
        assert_eq!(
            theme_matches[0].action,
            CommandAction::SetTheme(ThemeMode::MonokaiOctagon)
        );
    }
}
