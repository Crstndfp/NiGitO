use std::path::Path;

use nigito_core::{CommitOid, CommitRequest, CoreError, CoreResult, DiffHunk, GitStagingPort};

use crate::command::{extract_stderr, run_git, run_git_with_stdin};
use crate::diff::build_single_hunk_patch;

/// Whole-file staging, discard, and commit adapter backed by sanitized `git` CLI invocations.
#[derive(Debug, Default, Clone, Copy)]
pub struct SanitizedGitStaging;

impl SanitizedGitStaging {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    fn resolve_head_oid(repo_path: &Path) -> CoreResult<CommitOid> {
        let output = run_git(repo_path, &["rev-parse", "HEAD"])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to resolve HEAD after commit: {}",
                extract_stderr(&output)
            )));
        }
        let hex = String::from_utf8_lossy(&output.stdout).trim().to_string();
        CommitOid::new(hex)
            .map_err(|err| CoreError::GitWriteFailed(format!("invalid HEAD oid: {err}")))
    }

    fn is_tracked(repo_path: &Path, file_path: &Path) -> bool {
        let path_str = file_path.to_string_lossy();
        run_git(repo_path, &["ls-files", "--error-unmatch", "--", &path_str])
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

impl GitStagingPort for SanitizedGitStaging {
    fn stage_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()> {
        let path_str = file_path.to_string_lossy();
        let output = run_git(repo_path, &["add", "--", &path_str])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to stage '{}': {}",
                file_path.display(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn stage_all(&self, repo_path: &Path) -> CoreResult<()> {
        let output = run_git(repo_path, &["add", "-A"])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to stage all changes: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn unstage_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()> {
        let path_str = file_path.to_string_lossy();
        let output = run_git(repo_path, &["reset", "HEAD", "--", &path_str])?;
        if output.status.success() {
            return Ok(());
        }

        // Unborn HEAD (initial commit before any commit exists): fallback to `git rm --cached`.
        let fallback = run_git(repo_path, &["rm", "--cached", "-f", "--", &path_str])?;
        if !fallback.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to unstage '{}': {}",
                file_path.display(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn unstage_all(&self, repo_path: &Path) -> CoreResult<()> {
        let output = run_git(repo_path, &["reset", "HEAD"])?;
        if output.status.success() {
            return Ok(());
        }

        let fallback = run_git(repo_path, &["rm", "-r", "--cached", "-f", "."])?;
        if !fallback.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to unstage all files: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn discard_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()> {
        if Self::is_tracked(repo_path, file_path) {
            let path_str = file_path.to_string_lossy();
            let output = run_git(repo_path, &["checkout", "--", &path_str])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "failed to discard '{}': {}",
                    file_path.display(),
                    extract_stderr(&output)
                )));
            }
            return Ok(());
        }

        // Untracked file: verify strict path containment inside `repo_path` before removing.
        let canonical_root = repo_path.canonicalize().map_err(|err| {
            CoreError::SecurityBlocked(format!("unable to canonicalize repo root: {err}"))
        })?;
        let candidate = repo_path.join(file_path);
        let canonical_target = candidate.canonicalize().map_err(|err| {
            CoreError::GitWriteFailed(format!(
                "untracked file '{}' not found: {err}",
                file_path.display()
            ))
        })?;

        if !canonical_target.starts_with(&canonical_root) {
            return Err(CoreError::SecurityBlocked(
                "refusing to remove path outside repository root".to_string(),
            ));
        }

        if canonical_target.is_dir() {
            std::fs::remove_dir_all(&canonical_target)
        } else {
            std::fs::remove_file(&canonical_target)
        }
        .map_err(|err| {
            CoreError::GitWriteFailed(format!(
                "failed to remove untracked '{}': {err}",
                file_path.display()
            ))
        })
    }

    fn stage_hunk(&self, repo_path: &Path, file_path: &Path, hunk: &DiffHunk) -> CoreResult<()> {
        if hunk.header.contains("(untracked file)") {
            return self.stage_file(repo_path, file_path);
        }
        let patch = build_single_hunk_patch(file_path, hunk);
        let output =
            run_git_with_stdin(repo_path, &["apply", "--cached", "--whitespace=nowarn", "-"], &patch)?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to stage hunk in '{}': {}",
                file_path.display(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn unstage_hunk(&self, repo_path: &Path, file_path: &Path, hunk: &DiffHunk) -> CoreResult<()> {
        let patch = build_single_hunk_patch(file_path, hunk);
        let output = run_git_with_stdin(
            repo_path,
            &["apply", "--cached", "--reverse", "--whitespace=nowarn", "-"],
            &patch,
        )?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to unstage hunk in '{}': {}",
                file_path.display(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn discard_hunk(&self, repo_path: &Path, file_path: &Path, hunk: &DiffHunk) -> CoreResult<()> {
        if hunk.header.contains("(untracked file)") {
            return self.discard_file(repo_path, file_path);
        }
        let patch = build_single_hunk_patch(file_path, hunk);
        let output = run_git_with_stdin(
            repo_path,
            &["apply", "--reverse", "--whitespace=nowarn", "-"],
            &patch,
        )?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "failed to discard hunk in '{}': {}",
                file_path.display(),
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn create_commit(&self, repo_path: &Path, request: &CommitRequest) -> CoreResult<CommitOid> {
        let summary = request.summary.trim();
        if summary.is_empty() {
            return Err(CoreError::GitWriteFailed(
                "commit summary cannot be empty".to_string(),
            ));
        }

        let message = match request
            .description
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            Some(desc) => format!("{summary}\n\n{desc}\n"),
            None => format!("{summary}\n"),
        };

        let args: Vec<&str> = if request.amend {
            vec!["commit", "--amend", "-F", "-"]
        } else {
            vec!["commit", "-F", "-"]
        };

        let output = run_git_with_stdin(repo_path, &args, &message)?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git commit failed: {}",
                extract_stderr(&output)
            )));
        }

        Self::resolve_head_oid(repo_path)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use nigito_core::GitReadPort;

    use super::*;
    use crate::GixGitReader;

    fn make_repo(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("nigito-staging-test-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();

        let run = |args: &[&str]| {
            let status = Command::new("git")
                .current_dir(&dir)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "-b", "develop"]);
        run(&["config", "user.name", "NiGiTo Tester"]);
        run(&["config", "user.email", "test@nigito.dev"]);

        std::fs::write(dir.join("app.rs"), "fn main() {}\n").unwrap();
        run(&["add", "app.rs"]);
        run(&["commit", "-m", "chore: init"]);
        dir
    }

    #[test]
    fn stages_unstages_diffs_discards_and_commits_cleanly() {
        let dir = make_repo("flow");
        let reader = GixGitReader::new();
        let staging = SanitizedGitStaging::new();

        // Modify tracked file & create untracked file.
        std::fs::write(dir.join("app.rs"), "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        std::fs::write(dir.join("new.txt"), "hello world\n").unwrap();

        let status = reader.read_worktree_status(&dir).unwrap();
        assert_eq!(status.unstaged.len(), 2);
        assert_eq!(status.staged.len(), 0);

        // Inline diff works for both modified tracked and untracked files.
        let modified_diff = reader
            .read_file_inline_diff(&dir, Path::new("app.rs"), false)
            .unwrap();
        assert_eq!(modified_diff.hunks.len(), 1);
        let untracked_diff = reader
            .read_file_inline_diff(&dir, Path::new("new.txt"), false)
            .unwrap();
        assert_eq!(untracked_diff.hunks.len(), 1);

        // Stage one file, verify status, unstage it, then stage all and commit.
        staging.stage_file(&dir, Path::new("app.rs")).unwrap();
        let status = reader.read_worktree_status(&dir).unwrap();
        assert_eq!(status.staged.len(), 1);
        assert_eq!(status.unstaged.len(), 1);

        staging.unstage_file(&dir, Path::new("app.rs")).unwrap();
        let status = reader.read_worktree_status(&dir).unwrap();
        assert_eq!(status.staged.len(), 0);
        assert_eq!(status.unstaged.len(), 2);

        // Discard untracked file safely.
        staging.discard_file(&dir, Path::new("new.txt")).unwrap();
        assert!(!dir.join("new.txt").exists());

        // Stage remaining modification and commit, then amend.
        staging.stage_all(&dir).unwrap();
        let oid1 = staging
            .create_commit(
                &dir,
                &CommitRequest {
                    summary: "feat: print greeting".to_string(),
                    description: Some("Added greeting output.".to_string()),
                    amend: false,
                },
            )
            .unwrap();

        let status = reader.read_worktree_status(&dir).unwrap();
        assert!(status.is_clean());

        let oid2 = staging
            .create_commit(
                &dir,
                &CommitRequest {
                    summary: "feat: print greeting (amended)".to_string(),
                    description: None,
                    amend: true,
                },
            )
            .unwrap();
        assert_ne!(oid1, oid2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stages_unstages_discards_individual_hunks_and_reads_commit_diffs() {
        let dir = make_repo("hunks");
        let reader = GixGitReader::new();
        let staging = SanitizedGitStaging::new();

        // Create a 20-line file so edits near line 1 and line 20 produce 2 separate hunks.
        let initial_lines: Vec<String> = (1..=20).map(|i| format!("line {i}")).collect();
        std::fs::write(dir.join("multi.txt"), format!("{}\n", initial_lines.join("\n"))).unwrap();
        staging.stage_all(&dir).unwrap();
        let commit_oid = staging
            .create_commit(
                &dir,
                &CommitRequest {
                    summary: "feat: add multi.txt".to_string(),
                    description: None,
                    amend: false,
                },
            )
            .unwrap();

        // Historical commit inspection returns `multi.txt` and its full diff.
        let commit_files = reader.read_commit_files(&dir, &commit_oid).unwrap();
        assert_eq!(commit_files.len(), 1);
        assert_eq!(commit_files[0].path, Path::new("multi.txt"));
        let commit_diff = reader
            .read_commit_file_diff(&dir, &commit_oid, Path::new("multi.txt"))
            .unwrap();
        assert_eq!(commit_diff.hunks.len(), 1);

        // Modify line 1 and line 20 -> 2 distinct hunks.
        let mut modified = initial_lines;
        modified[0] = "line 1 UPDATED".to_string();
        modified[19] = "line 20 UPDATED".to_string();
        std::fs::write(dir.join("multi.txt"), format!("{}\n", modified.join("\n"))).unwrap();

        let diff_before = reader
            .read_file_inline_diff(&dir, Path::new("multi.txt"), false)
            .unwrap();
        assert_eq!(diff_before.hunks.len(), 2);

        // Stage ONLY hunk 0 -> 1 hunk staged, 1 hunk remains unstaged!
        staging
            .stage_hunk(&dir, Path::new("multi.txt"), &diff_before.hunks[0])
            .unwrap();
        let staged_diff = reader
            .read_file_inline_diff(&dir, Path::new("multi.txt"), true)
            .unwrap();
        let unstaged_diff = reader
            .read_file_inline_diff(&dir, Path::new("multi.txt"), false)
            .unwrap();
        assert_eq!(staged_diff.hunks.len(), 1);
        assert_eq!(unstaged_diff.hunks.len(), 1);

        // Unstage hunk 0 -> 0 staged, 2 unstaged!
        staging
            .unstage_hunk(&dir, Path::new("multi.txt"), &staged_diff.hunks[0])
            .unwrap();
        let staged_after_unstage = reader
            .read_file_inline_diff(&dir, Path::new("multi.txt"), true)
            .unwrap();
        assert!(staged_after_unstage.hunks.is_empty());

        // Discard hunk 1 -> only hunk 0 remains!
        let both_unstaged = reader
            .read_file_inline_diff(&dir, Path::new("multi.txt"), false)
            .unwrap();
        assert_eq!(both_unstaged.hunks.len(), 2);
        staging
            .discard_hunk(&dir, Path::new("multi.txt"), &both_unstaged.hunks[1])
            .unwrap();
        let after_discard = reader
            .read_file_inline_diff(&dir, Path::new("multi.txt"), false)
            .unwrap();
        assert_eq!(after_discard.hunks.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
