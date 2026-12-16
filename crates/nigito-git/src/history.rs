use std::path::{Path, PathBuf};

use nigito_core::{
    CommitOid, CoreError, CoreResult, GitHistoryPort, InProgressOperation, ResetMode,
    UndoActionKind, UndoEntry,
};

use crate::command::{extract_stderr, run_git, run_git_with_stdin};

/// Resolves the actual `.git` directory (handling worktrees/submodules where `.git` is a pointer file).
#[must_use]
pub fn resolve_git_dir(repo_path: &Path) -> PathBuf {
    let dot_git = repo_path.join(".git");
    if dot_git.is_file()
        && let Ok(pointer) = std::fs::read_to_string(&dot_git)
        && let Some(gitdir) = pointer.strip_prefix("gitdir:")
    {
        return repo_path.join(gitdir.trim());
    }
    dot_git
}

/// Validates a local branch name using `git check-ref-format --branch` and blocks leading `-`.
pub fn validate_branch_name(repo_path: &Path, name: &str) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(CoreError::GitWriteFailed(
            "invalid branch name (cannot be empty or start with '-')".to_string(),
        ));
    }
    let check = run_git(repo_path, &["check-ref-format", "--branch", trimmed])?;
    if !check.status.success() {
        return Err(CoreError::GitWriteFailed(format!(
            "'{trimmed}' is not a valid Git branch name"
        )));
    }
    Ok(trimmed.to_string())
}

/// Validates a tag name via `git check-ref-format refs/tags/<name>` and blocks leading `-`.
pub fn validate_tag_name(repo_path: &Path, name: &str) -> CoreResult<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(CoreError::GitWriteFailed(
            "invalid tag name (cannot be empty or start with '-')".to_string(),
        ));
    }
    let full = format!("refs/tags/{trimmed}");
    let check = run_git(repo_path, &["check-ref-format", &full])?;
    if !check.status.success() {
        return Err(CoreError::GitWriteFailed(format!(
            "'{trimmed}' is not a valid Git tag name"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_ref_or_oid<'a>(value: &'a str, label: &str) -> CoreResult<&'a str> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(CoreError::SecurityBlocked(format!(
            "invalid {label}: cannot be empty or start with '-'"
        )));
    }
    Ok(trimmed)
}

/// Creates a new branch at `HEAD` and checks it out.
pub fn create_and_checkout_branch(repo_path: &Path, branch_name: &str) -> CoreResult<()> {
    let safe_name = validate_branch_name(repo_path, branch_name)?;
    let output = run_git(repo_path, &["checkout", "-b", &safe_name])?;
    if !output.status.success() {
        return Err(CoreError::GitWriteFailed(format!(
            "failed to create branch '{safe_name}': {}",
            extract_stderr(&output)
        )));
    }
    Ok(())
}

/// Switches the checked-out local branch safely.
pub fn checkout_branch(repo_path: &Path, branch_name: &str) -> CoreResult<()> {
    let safe_name = validate_branch_name(repo_path, branch_name)?;
    let output = run_git(repo_path, &["checkout", &safe_name, "--"])?;
    if !output.status.success() {
        return Err(CoreError::GitWriteFailed(format!(
            "failed to switch to branch '{safe_name}': {}",
            extract_stderr(&output)
        )));
    }
    Ok(())
}

/// Verifies that `oid` exists as a valid commit object and is present in local `reflog`
/// before performing any `Undo` / `Redo` HEAD movement.
pub fn verify_oid_in_reflog_or_repo(repo_path: &Path, oid: &CommitOid) -> CoreResult<()> {
    let verify_spec = format!("{}^{{commit}}", oid.as_str());
    let cat = run_git(repo_path, &["rev-parse", "--verify", "--quiet", &verify_spec])?;
    if !cat.status.success() {
        return Err(CoreError::GitWriteFailed(format!(
            "target commit {} is not available locally",
            oid.short()
        )));
    }

    let reflog = run_git(repo_path, &["reflog", "--format=%H", "-n", "256"])?;
    if reflog.status.success() {
        let log_text = String::from_utf8_lossy(&reflog.stdout);
        if !log_text.trim().is_empty() && !log_text.lines().any(|line| line.trim() == oid.as_str())
        {
            return Err(CoreError::SecurityBlocked(format!(
                "commit {} is not recorded in local reflog; refusing automatic Undo/Redo",
                oid.short()
            )));
        }
    }

    Ok(())
}

/// Concrete `GitHistoryPort` implementation for interactive DAG operations.
#[derive(Debug, Default, Clone, Copy)]
pub struct SanitizedGitHistory;

impl SanitizedGitHistory {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl GitHistoryPort for SanitizedGitHistory {
    fn detect_in_progress(&self, repo_path: &Path) -> Option<InProgressOperation> {
        let git_dir = resolve_git_dir(repo_path);
        if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
            Some(InProgressOperation::Rebasing)
        } else if git_dir.join("MERGE_HEAD").exists() {
            Some(InProgressOperation::Merging)
        } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
            Some(InProgressOperation::CherryPicking)
        } else if git_dir.join("REVERT_HEAD").exists() {
            Some(InProgressOperation::Reverting)
        } else {
            None
        }
    }

    fn create_branch_at(
        &self,
        repo_path: &Path,
        branch_name: &str,
        target: &CommitOid,
        checkout: bool,
    ) -> CoreResult<()> {
        let safe_name = validate_branch_name(repo_path, branch_name)?;
        let output = if checkout {
            run_git(repo_path, &["checkout", "-b", &safe_name, target.as_str()])?
        } else {
            run_git(repo_path, &["branch", "--", &safe_name, target.as_str()])?
        };
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to create branch '{safe_name}' at {}: {}",
                target.short(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn delete_local_branch(&self, repo_path: &Path, branch_name: &str, force: bool) -> CoreResult<()> {
        let safe_name = validate_branch_name(repo_path, branch_name)?;
        let flag = if force { "-D" } else { "-d" };
        let output = run_git(repo_path, &["branch", flag, "--", &safe_name])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to delete branch '{safe_name}': {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn rename_local_branch(
        &self,
        repo_path: &Path,
        old_name: &str,
        new_name: &str,
    ) -> CoreResult<()> {
        let safe_old = validate_branch_name(repo_path, old_name)?;
        let safe_new = validate_branch_name(repo_path, new_name)?;
        let output = run_git(repo_path, &["branch", "-m", "--", &safe_old, &safe_new])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to rename branch '{safe_old}' to '{safe_new}': {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn checkout_remote_branch(&self, repo_path: &Path, remote_branch: &str) -> CoreResult<String> {
        let safe_remote_ref = validate_ref_or_oid(remote_branch, "remote branch")?;
        let (_, local_name) = safe_remote_ref.split_once('/').ok_or_else(|| {
            CoreError::GitWriteFailed(format!(
                "invalid remote branch '{safe_remote_ref}' (expected '<remote>/<branch>')"
            ))
        })?;
        let safe_local = validate_branch_name(repo_path, local_name)?;

        // If a local branch with the same name already exists, switch to it; otherwise track the remote branch.
        let local_ref = format!("refs/heads/{safe_local}");
        let exists = run_git(repo_path, &["show-ref", "--verify", "--quiet", &local_ref])
            .map(|o| o.status.success())
            .unwrap_or(false);

        let output = if exists {
            run_git(repo_path, &["checkout", &safe_local, "--"])?
        } else {
            run_git(repo_path, &["checkout", "--track", safe_remote_ref])?
        };
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to checkout remote branch '{safe_remote_ref}': {}",
                extract_stderr(&output)
            )));
        }
        Ok(safe_local)
    }

    fn create_tag_at(
        &self,
        repo_path: &Path,
        tag_name: &str,
        target: &CommitOid,
        message: Option<&str>,
    ) -> CoreResult<()> {
        let safe_tag = validate_tag_name(repo_path, tag_name)?;
        let output = match message.map(str::trim).filter(|m| !m.is_empty()) {
            Some(msg) => run_git_with_stdin(
                repo_path,
                &["tag", "-a", "-F", "-", "--", &safe_tag, target.as_str()],
                &format!("{msg}\n"),
            )?,
            None => run_git(repo_path, &["tag", "--", &safe_tag, target.as_str()])?,
        };
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to create tag '{safe_tag}': {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn delete_tag(&self, repo_path: &Path, tag_name: &str) -> CoreResult<()> {
        let safe_tag = validate_tag_name(repo_path, tag_name)?;
        let output = run_git(repo_path, &["tag", "-d", "--", &safe_tag])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to delete tag '{safe_tag}': {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn merge_into_head(&self, repo_path: &Path, source_ref_or_oid: &str) -> CoreResult<()> {
        let safe_source = validate_ref_or_oid(source_ref_or_oid, "merge source")?;
        let output = run_git(repo_path, &["merge", "--no-edit", "--", safe_source])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git merge '{safe_source}' stopped: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn rebase_head_onto(&self, repo_path: &Path, onto_ref_or_oid: &str) -> CoreResult<()> {
        let safe_onto = validate_ref_or_oid(onto_ref_or_oid, "rebase target")?;
        let output = run_git(repo_path, &["rebase", "--", safe_onto])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git rebase onto '{safe_onto}' stopped: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn cherry_pick_commit(&self, repo_path: &Path, target: &CommitOid) -> CoreResult<()> {
        let output = run_git(repo_path, &["cherry-pick", target.as_str()])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git cherry-pick {} stopped: {}",
                target.short(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn revert_commit(&self, repo_path: &Path, target: &CommitOid) -> CoreResult<()> {
        let output = run_git(repo_path, &["revert", "--no-edit", target.as_str()])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git revert {} stopped: {}",
                target.short(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn reset_head_to(&self, repo_path: &Path, target: &CommitOid, mode: ResetMode) -> CoreResult<()> {
        let mode_flag = match mode {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        };
        let output = run_git(repo_path, &["reset", mode_flag, target.as_str()])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git reset {mode_flag} {} failed: {}",
                target.short(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn abort_in_progress(&self, repo_path: &Path, op: InProgressOperation) -> CoreResult<()> {
        let subcmd = match op {
            InProgressOperation::Merging => "merge",
            InProgressOperation::Rebasing => "rebase",
            InProgressOperation::CherryPicking => "cherry-pick",
            InProgressOperation::Reverting => "revert",
        };
        let output = run_git(repo_path, &[subcmd, "--abort"])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git {subcmd} --abort failed: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn continue_in_progress(&self, repo_path: &Path, op: InProgressOperation) -> CoreResult<()> {
        let subcmd = match op {
            InProgressOperation::Merging => "merge",
            InProgressOperation::Rebasing => "rebase",
            InProgressOperation::CherryPicking => "cherry-pick",
            InProgressOperation::Reverting => "revert",
        };
        let output = run_git(repo_path, &[subcmd, "--continue"])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git {subcmd} --continue failed: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }
}

/// Executes a lossless `reflog`-backed Undo transition on disk:
/// - `Commit` / `AmendCommit`: `git reset --soft <before_head>` (keeps committed changes safely in Staged Files!).
/// - `HistoryMutation` / `LocalReset`: `git reset --keep <before_head>` (restores HEAD & tracked files cleanly, aborting safely if uncommitted edits would be clobbered).
pub fn execute_undo_on_repo(repo_path: &Path, entry: &UndoEntry) -> CoreResult<()> {
    match &entry.kind {
        UndoActionKind::Commit | UndoActionKind::AmendCommit => {
            let target = entry.before_head.as_ref().ok_or_else(|| {
                CoreError::GitWriteFailed(
                    "cannot undo initial root commit without parent HEAD".to_string(),
                )
            })?;
            verify_oid_in_reflog_or_repo(repo_path, target)?;
            let output = run_git(repo_path, &["reset", "--soft", target.as_str()])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "git reset --soft failed during Undo: {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::LocalReset | UndoActionKind::HistoryMutation { .. } => {
            let target = entry.before_head.as_ref().ok_or_else(|| {
                CoreError::GitWriteFailed("missing previous HEAD for Undo".to_string())
            })?;
            verify_oid_in_reflog_or_repo(repo_path, target)?;
            let output = run_git(repo_path, &["reset", "--keep", target.as_str()])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "git reset --keep failed during Undo (clean working tree first): {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::CreateTag { tag_name, .. } => {
            SanitizedGitHistory::new().delete_tag(repo_path, tag_name)
        }
        UndoActionKind::CheckoutBranch { from_branch, .. } => {
            checkout_branch(repo_path, from_branch)
        }
        UndoActionKind::StashPush { .. } => {
            let output = run_git(repo_path, &["stash", "pop"])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "failed to pop stash during Undo: {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::StashPop { stash_message } => {
            let output = run_git(
                repo_path,
                &["stash", "push", "--include-untracked", "-m", stash_message],
            )?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "failed to re-stash during Undo: {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::RemoteSafetyBarrier { operation } => Err(CoreError::UndoBarrierReached(
            format!("cannot undo past remote operation '{operation}'"),
        )),
    }
}

/// Executes a `reflog`-backed Redo transition on disk.
pub fn execute_redo_on_repo(repo_path: &Path, entry: &UndoEntry) -> CoreResult<()> {
    match &entry.kind {
        UndoActionKind::Commit | UndoActionKind::AmendCommit => {
            let target = entry.after_head.as_ref().ok_or_else(|| {
                CoreError::GitWriteFailed("missing target HEAD for Redo".to_string())
            })?;
            verify_oid_in_reflog_or_repo(repo_path, target)?;
            let output = run_git(repo_path, &["reset", "--soft", target.as_str()])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "git reset --soft failed during Redo: {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::LocalReset | UndoActionKind::HistoryMutation { .. } => {
            let target = entry.after_head.as_ref().ok_or_else(|| {
                CoreError::GitWriteFailed("missing target HEAD for Redo".to_string())
            })?;
            verify_oid_in_reflog_or_repo(repo_path, target)?;
            let output = run_git(repo_path, &["reset", "--keep", target.as_str()])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "git reset --keep failed during Redo: {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::CreateTag { tag_name, target } => {
            SanitizedGitHistory::new().create_tag_at(repo_path, tag_name, target, None)
        }
        UndoActionKind::CheckoutBranch { to_branch, .. } => checkout_branch(repo_path, to_branch),
        UndoActionKind::StashPush { stash_message } => {
            let output = run_git(
                repo_path,
                &["stash", "push", "--include-untracked", "-m", stash_message],
            )?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "failed to stash during Redo: {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::StashPop { .. } => {
            let output = run_git(repo_path, &["stash", "pop"])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "failed to pop stash during Redo: {}",
                    extract_stderr(&output)
                )));
            }
            Ok(())
        }
        UndoActionKind::RemoteSafetyBarrier { .. } => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use nigito_core::{CommitRequest, GitReadPort, GitStagingPort, RefScope};

    use super::*;
    use crate::{GixGitReader, SanitizedGitStaging};

    fn make_repo(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("nigito-history-test-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        run(&["init", "-b", "develop"]);
        run(&["config", "user.name", "Tester"]);
        run(&["config", "user.email", "tester@nigito.dev"]);
        std::fs::write(dir.join("base.txt"), "base\n").unwrap();
        run(&["add", "base.txt"]);
        run(&["commit", "-m", "chore: base"]);
        dir
    }

    #[test]
    fn lossless_reflog_undo_and_redo_commit_and_branch_checkout() {
        let dir = make_repo("undo-redo");
        let reader = GixGitReader::new();
        let staging = SanitizedGitStaging::new();

        let base_oid = reader.list_refs(&dir).unwrap()[0].target.clone();

        std::fs::write(dir.join("feature.txt"), "new work\n").unwrap();
        staging.stage_all(&dir).unwrap();
        let second_oid = staging
            .create_commit(
                &dir,
                &CommitRequest {
                    summary: "feat: add work".to_string(),
                    description: None,
                    amend: false,
                },
            )
            .unwrap();

        let entry = UndoEntry {
            description: "feat: add work".to_string(),
            kind: UndoActionKind::Commit,
            before_head: Some(base_oid.clone()),
            after_head: Some(second_oid.clone()),
        };

        execute_undo_on_repo(&dir, &entry).unwrap();
        assert_eq!(reader.list_refs(&dir).unwrap()[0].target, base_oid);
        assert_eq!(reader.read_worktree_status(&dir).unwrap().staged.len(), 1);

        execute_redo_on_repo(&dir, &entry).unwrap();
        assert_eq!(reader.list_refs(&dir).unwrap()[0].target, second_oid);
        assert!(reader.read_worktree_status(&dir).unwrap().is_clean());

        assert!(create_and_checkout_branch(&dir, "-evil-flag").is_err());
        create_and_checkout_branch(&dir, "feature/test-branch").unwrap();
        assert_eq!(
            reader.inspect_repository(&dir).unwrap().active_branch,
            "feature/test-branch"
        );
        checkout_branch(&dir, "develop").unwrap();
        assert_eq!(
            reader.inspect_repository(&dir).unwrap().active_branch,
            "develop"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn executes_dag_mutations_merge_cherry_pick_revert_tag_reset_and_conflict_abort() {
        let dir = make_repo("dag-mutations");
        let reader = GixGitReader::new();
        let staging = SanitizedGitStaging::new();
        let history = SanitizedGitHistory::new();

        let base_oid = reader.list_refs(&dir).unwrap()[0].target.clone();

        // Create tag v0.1.0 at base_oid
        history
            .create_tag_at(&dir, "v0.1.0", &base_oid, Some("Release 0.1.0"))
            .unwrap();
        assert!(
            reader
                .list_refs(&dir)
                .unwrap()
                .iter()
                .any(|r| r.scope == RefScope::Tag && r.name == "v0.1.0")
        );

        // Create branch `feature/alpha` at base_oid, add a commit
        history
            .create_branch_at(&dir, "feature/alpha", &base_oid, true)
            .unwrap();
        std::fs::write(dir.join("alpha.txt"), "alpha content\n").unwrap();
        staging.stage_all(&dir).unwrap();
        let alpha_oid = staging
            .create_commit(
                &dir,
                &CommitRequest {
                    summary: "feat: alpha".to_string(),
                    description: None,
                    amend: false,
                },
            )
            .unwrap();

        // Switch back to develop, cherry-pick alpha_oid, then revert it, then reset --hard to base_oid, then merge feature/alpha!
        checkout_branch(&dir, "develop").unwrap();
        history.cherry_pick_commit(&dir, &alpha_oid).unwrap();
        assert!(dir.join("alpha.txt").exists());

        let cherry_head = reader.list_refs(&dir).unwrap()[0].target.clone();
        history.revert_commit(&dir, &cherry_head).unwrap();
        assert!(!dir.join("alpha.txt").exists());

        history
            .reset_head_to(&dir, &base_oid, ResetMode::Hard)
            .unwrap();
        assert_eq!(reader.list_refs(&dir).unwrap()[0].target, base_oid);

        history.merge_into_head(&dir, "feature/alpha").unwrap();
        assert!(dir.join("alpha.txt").exists());

        // Provoke a merge conflict and verify `detect_in_progress` + `abort_in_progress`!
        history
            .create_branch_at(&dir, "feature/conflict", &base_oid, true)
            .unwrap();
        std::fs::write(dir.join("base.txt"), "conflict branch line\n").unwrap();
        staging.stage_all(&dir).unwrap();
        staging
            .create_commit(
                &dir,
                &CommitRequest {
                    summary: "feat: conflict a".to_string(),
                    description: None,
                    amend: false,
                },
            )
            .unwrap();

        checkout_branch(&dir, "develop").unwrap();
        std::fs::write(dir.join("base.txt"), "develop conflicting line\n").unwrap();
        staging.stage_all(&dir).unwrap();
        staging
            .create_commit(
                &dir,
                &CommitRequest {
                    summary: "feat: conflict b".to_string(),
                    description: None,
                    amend: false,
                },
            )
            .unwrap();

        assert!(history.merge_into_head(&dir, "feature/conflict").is_err());
        assert_eq!(
            history.detect_in_progress(&dir),
            Some(InProgressOperation::Merging)
        );
        history
            .abort_in_progress(&dir, InProgressOperation::Merging)
            .unwrap();
        assert_eq!(history.detect_in_progress(&dir), None);

        // Rename & force-delete an unmerged local branch
        history
            .rename_local_branch(&dir, "feature/conflict", "feature/renamed-conflict")
            .unwrap();
        assert!(
            history
                .delete_local_branch(&dir, "feature/renamed-conflict", false)
                .is_err()
        );
        history
            .delete_local_branch(&dir, "feature/renamed-conflict", true)
            .unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }
}
