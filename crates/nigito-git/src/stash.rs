use std::path::Path;

use nigito_core::{CommitOid, CoreError, CoreResult, GitStashPort, StashEntry};

use crate::command::{extract_stderr, run_git};

/// Reads the repository's stash stack (`stash@{0}`, `stash@{1}`, ...) safely without shell interpolation.
pub fn read_stash_entries(repo_path: &Path) -> CoreResult<Vec<StashEntry>> {
    let output = run_git(repo_path, &["stash", "list", "--format=%gd%x00%H%x00%gs"])?;
    if !output.status.success() {
        return Err(CoreError::GitReadFailed(format!(
            "git stash list failed: {}",
            extract_stderr(&output)
        )));
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    for (fallback_idx, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '\0');
        let selector = parts.next().unwrap_or_default();
        let oid_hex = parts.next().unwrap_or_default();
        let message = parts.next().unwrap_or("WIP").to_string();

        let index = selector
            .strip_prefix("stash@{")
            .and_then(|s| s.strip_suffix('}'))
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(fallback_idx);

        if let Ok(oid) = CommitOid::new(oid_hex.trim()) {
            entries.push(StashEntry {
                index,
                oid,
                message,
            });
        }
    }

    Ok(entries)
}

/// Sanitized `git stash` adapter implementing `GitStashPort`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SanitizedGitStash;

impl SanitizedGitStash {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl GitStashPort for SanitizedGitStash {
    fn stash_push(
        &self,
        repo_path: &Path,
        message: Option<&str>,
        include_untracked: bool,
    ) -> CoreResult<()> {
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("--include-untracked");
        }
        let trimmed_msg = message.map(str::trim).filter(|m| !m.is_empty());
        if let Some(msg) = trimmed_msg {
            args.push("-m");
            args.push(msg);
        }

        let output = run_git(repo_path, &args)?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git stash push failed: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn stash_pop(&self, repo_path: &Path, index: usize) -> CoreResult<()> {
        let selector = format!("stash@{{{index}}}");
        let output = run_git(repo_path, &["stash", "pop", &selector])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git stash pop failed: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn stash_apply(&self, repo_path: &Path, index: usize) -> CoreResult<()> {
        let selector = format!("stash@{{{index}}}");
        let output = run_git(repo_path, &["stash", "apply", &selector])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git stash apply failed: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
    }

    fn stash_drop(&self, repo_path: &Path, index: usize) -> CoreResult<()> {
        let selector = format!("stash@{{{index}}}");
        let output = run_git(repo_path, &["stash", "drop", &selector])?;
        if !output.status.success() {
            return Err(CoreError::GitWriteFailed(format!(
                "git stash drop failed: {}",
                extract_stderr(&output)
            )));
        }
        Ok(())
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
        let dir = std::env::temp_dir().join(format!("nigito-stash-test-{tag}-{nanos}"));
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
        std::fs::write(dir.join("file.txt"), "v1\n").unwrap();
        run(&["add", "file.txt"]);
        run(&["commit", "-m", "init"]);
        dir
    }

    #[test]
    fn pushes_lists_and_pops_stashes_including_untracked() {
        let dir = make_repo("cycle");
        let stash = SanitizedGitStash::new();
        let reader = GixGitReader::new();

        std::fs::write(dir.join("file.txt"), "v2\n").unwrap();
        std::fs::write(dir.join("extra.txt"), "untracked\n").unwrap();

        stash.stash_push(&dir, Some("wip experiment"), true).unwrap();
        assert!(reader.read_worktree_status(&dir).unwrap().is_clean());

        let entries = reader.list_stashes(&dir).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].message.contains("wip experiment"));

        stash.stash_pop(&dir, 0).unwrap();
        assert!(reader.list_stashes(&dir).unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(dir.join("file.txt")).unwrap(), "v2\n");
        assert!(dir.join("extra.txt").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
