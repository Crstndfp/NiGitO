#![forbid(unsafe_code)]

//! Hybrid Git Engine adapter:
//! - Fast lock-free reads via `gitoxide` (`gix`) (`GixGitReader`).
//! - Sanitized system `git` CLI subprocesses (never via shell) for remote/write ops (Hito 3–4).

pub mod command;
pub mod conflict;
pub mod diff;
pub mod github;
pub mod history;
pub mod hosting;
pub mod reader;
pub mod remote;
pub mod staging;
pub mod stash;

use std::path::Path;

use nigito_core::{CoreError, CoreResult, RepoId, RepositoryTab};

pub use conflict::{SanitizedGitConflict, parse_conflict_text};
pub use github::{GitHubProvider, checkout_github_pr, parse_github_owner_repo};
pub use hosting::{
    AzureDevOpsProvider, GitLabProvider, checkout_hosted_pr, detect_hosted_repo,
    parse_azure_devops_owner_repo, parse_gitlab_owner_repo, provider_for,
};

pub use history::{
    SanitizedGitHistory, checkout_branch, create_and_checkout_branch, execute_redo_on_repo,
    execute_undo_on_repo, validate_branch_name, validate_tag_name,
};
pub use reader::GixGitReader;
pub use remote::SanitizedGitRemote;
pub use staging::SanitizedGitStaging;
pub use stash::SanitizedGitStash;

/// Verifies that a directory contains a Git repository without invoking external shells.
pub fn validate_local_git_repository(path: &Path) -> CoreResult<RepositoryTab> {
    if !path.exists() {
        return Err(CoreError::RepositoryNotFound(path.to_path_buf()));
    }

    let git_marker = path.join(".git");
    if !git_marker.exists() {
        return Err(CoreError::InvalidRepository(format!(
            "'{}' is not a Git working tree (missing .git)",
            path.display()
        )));
    }

    let display_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.display().to_string());

    let active_branch = read_head_branch_name(&git_marker).unwrap_or_else(|| "HEAD".to_string());

    Ok(RepositoryTab {
        id: RepoId::from_path(path),
        display_name,
        root_path: path.to_path_buf(),
        active_branch,
        wip_count: 0,
        has_remote_warning: false,
    })
}

/// Fast lock-free read of `.git/HEAD` to resolve the checked-out branch name for tab headers.
fn read_head_branch_name(git_marker: &Path) -> Option<String> {
    let head_path = if git_marker.is_dir() {
        git_marker.join("HEAD")
    } else {
        // Worktree or submodule `.git` file pointing to `gitdir: ...`
        let pointer = std::fs::read_to_string(git_marker).ok()?;
        let gitdir = pointer.strip_prefix("gitdir:")?.trim();
        let resolved = git_marker.parent()?.join(gitdir);
        resolved.join("HEAD")
    };

    let content = std::fs::read_to_string(head_path).ok()?;
    let trimmed = content.trim();
    if let Some(ref_name) = trimmed.strip_prefix("ref: refs/heads/") {
        Some(ref_name.to_string())
    } else if trimmed.len() >= 7 {
        Some(trimmed[..7].to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_existent_repository_path() {
        let missing = Path::new("/tmp/nigito-definitely-does-not-exist-repo");
        let err = validate_local_git_repository(missing).expect_err("must fail for missing path");
        assert!(matches!(err, CoreError::RepositoryNotFound(_)));
    }
}
