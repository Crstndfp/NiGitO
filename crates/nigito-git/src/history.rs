use std::path::Path;

use nigito_core::{CommitOid, CoreError, CoreResult, UndoActionKind, UndoEntry};

use crate::command::{extract_stderr, run_git};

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
            "'{}' is not a valid Git branch name",
            trimmed
        )));
    }
    Ok(trimmed.to_string())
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

    // Consult reflog when available to ensure we only transition along local history states.
    let reflog = run_git(repo_path, &["reflog", "--format=%H", "-n", "256"])?;
    if reflog.status.success() {
        let log_text = String::from_utf8_lossy(&reflog.stdout);
        if !log_text.trim().is_empty()
            && !log_text.lines().any(|line| line.trim() == oid.as_str())
        {
            return Err(CoreError::SecurityBlocked(format!(
                "commit {} is not recorded in local reflog; refusing automatic Undo/Redo",
                oid.short()
            )));
        }
    }

    Ok(())
}

/// Executes a lossless `reflog`-backed Undo transition on disk:
/// - `Commit` / `AmendCommit`: `git reset --soft <before_head>` (keeps committed changes safely in Staged Files!).
/// - `CheckoutBranch`: switches back to `from_branch`.
pub fn execute_undo_on_repo(repo_path: &Path, entry: &UndoEntry) -> CoreResult<()> {
    match &entry.kind {
        UndoActionKind::Commit | UndoActionKind::AmendCommit | UndoActionKind::LocalReset => {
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
            let output = run_git(repo_path, &["stash", "push", "--include-untracked", "-m", stash_message])?;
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
        UndoActionKind::Commit | UndoActionKind::AmendCommit | UndoActionKind::LocalReset => {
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
        UndoActionKind::CheckoutBranch { to_branch, .. } => checkout_branch(repo_path, to_branch),
        UndoActionKind::StashPush { stash_message } => {
            let output = run_git(repo_path, &["stash", "push", "--include-untracked", "-m", stash_message])?;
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

    use nigito_core::{CommitRequest, GitReadPort, GitStagingPort};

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

        // Create second commit.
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

        // Undo moves HEAD back to `base_oid` while keeping `feature.txt` staged!
        execute_undo_on_repo(&dir, &entry).unwrap();
        assert_eq!(reader.list_refs(&dir).unwrap()[0].target, base_oid);
        assert_eq!(reader.read_worktree_status(&dir).unwrap().staged.len(), 1);

        // Redo restores `second_oid` cleanly and leaves staged files empty!
        execute_redo_on_repo(&dir, &entry).unwrap();
        assert_eq!(reader.list_refs(&dir).unwrap()[0].target, second_oid);
        assert!(reader.read_worktree_status(&dir).unwrap().is_clean());

        // Branch creation & checkout validation blocks `-flag` injection.
        assert!(create_and_checkout_branch(&dir, "-evil-flag").is_err());
        create_and_checkout_branch(&dir, "feature/test-branch").unwrap();
        assert_eq!(reader.inspect_repository(&dir).unwrap().active_branch, "feature/test-branch");
        checkout_branch(&dir, "develop").unwrap();
        assert_eq!(reader.inspect_repository(&dir).unwrap().active_branch, "develop");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
