use std::path::{Path, PathBuf};

use nigito_core::{
    ChangedFile, CommitOid, CoreError, CoreResult, DiffHunk, DiffLine, DiffLineKind,
    FileChangeStatus, FileDiff, WorktreeStatus,
};

use crate::command::{extract_stderr, run_git};

/// Maximum untracked file size (512 KB) previewed as a synthetic inline diff.
const MAX_UNTRACKED_DIFF_BYTES: usize = 512 * 1024;

/// Reads working-tree and index status using `git status --porcelain=v1 -z -uall`
/// (NUL-delimited to handle spaces, UTF-8, renames, and conflicts with zero quoting ambiguity).
pub fn read_worktree_status_porcelain(repo_path: &Path) -> CoreResult<WorktreeStatus> {
    let output = run_git(repo_path, &["status", "--porcelain=v1", "-z", "-uall"])?;
    if !output.status.success() {
        return Err(CoreError::GitReadFailed(format!(
            "git status failed: {}",
            extract_stderr(&output)
        )));
    }

    Ok(parse_porcelain_z(&output.stdout))
}

/// Parses NUL-delimited `git status --porcelain=v1 -z` bytes into `WorktreeStatus`.
#[must_use]
pub fn parse_porcelain_z(raw: &[u8]) -> WorktreeStatus {
    let mut status = WorktreeStatus::default();
    let entries: Vec<&[u8]> = raw.split(|&b| b == 0).filter(|s| !s.is_empty()).collect();

    let mut i = 0;
    while i < entries.len() {
        let entry = entries[i];
        if entry.len() < 4 || entry[2] != b' ' {
            i += 1;
            continue;
        }

        let x = entry[0];
        let y = entry[1];
        let path_str = String::from_utf8_lossy(&entry[3..]).into_owned();
        let path = PathBuf::from(&path_str);

        // Renames/copies in porcelain v1 `-z` are followed by an extra NUL-terminated original path.
        let old_path = if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            i += 1;
            entries
                .get(i)
                .map(|bytes| PathBuf::from(String::from_utf8_lossy(bytes).into_owned()))
        } else {
            None
        };

        // Untracked file (`??`)
        if x == b'?' && y == b'?' {
            status.unstaged.push(ChangedFile {
                path,
                old_path: None,
                status: FileChangeStatus::Untracked,
                is_binary: false,
            });
            i += 1;
            continue;
        }

        // Unmerged / Conflicted states (`UU`, `AA`, `DD`, `AU`, `UA`, `DU`, `UD`)
        let is_conflict = matches!(
            (x, y),
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D')
        );
        if is_conflict {
            status.unstaged.push(ChangedFile {
                path,
                old_path,
                status: FileChangeStatus::Conflicted,
                is_binary: false,
            });
            i += 1;
            continue;
        }

        if let Some(staged_status) = map_status_code(x) {
            status.staged.push(ChangedFile {
                path: path.clone(),
                old_path: old_path.clone(),
                status: staged_status,
                is_binary: false,
            });
        }

        if let Some(unstaged_status) = map_status_code(y) {
            status.unstaged.push(ChangedFile {
                path,
                old_path,
                status: unstaged_status,
                is_binary: false,
            });
        }

        i += 1;
    }

    status.unstaged.sort_by(|a, b| a.path.cmp(&b.path));
    status.staged.sort_by(|a, b| a.path.cmp(&b.path));
    status
}

fn map_status_code(code: u8) -> Option<FileChangeStatus> {
    match code {
        b'A' => Some(FileChangeStatus::Added),
        b'M' | b'T' => Some(FileChangeStatus::Modified),
        b'D' => Some(FileChangeStatus::Deleted),
        b'R' | b'C' => Some(FileChangeStatus::Renamed),
        _ => None,
    }
}

/// Computes an inline unified diff for a single file (staged, unstaged, or untracked).
pub fn read_inline_diff(repo_path: &Path, file_path: &Path, staged: bool) -> CoreResult<FileDiff> {
    let path_str = file_path.to_string_lossy();
    let args: Vec<&str> = if staged {
        vec!["diff", "--cached", "--unified=3", "--no-ext-diff", "--", &path_str]
    } else {
        vec!["diff", "--unified=3", "--no-ext-diff", "--", &path_str]
    };

    let output = run_git(repo_path, &args)?;
    if !output.status.success() {
        return Err(CoreError::GitReadFailed(format!(
            "git diff failed for '{}': {}",
            file_path.display(),
            extract_stderr(&output)
        )));
    }

    let diff_text = String::from_utf8_lossy(&output.stdout);
    if !diff_text.trim().is_empty() {
        return Ok(parse_unified_diff(file_path, &diff_text));
    }

    // If unstaged diff is empty, the file may be untracked: synthesize a clean `+` addition diff.
    if !staged {
        let abs_path = repo_path.join(file_path);
        if abs_path.is_file() {
            return synthesize_untracked_diff(file_path, &abs_path);
        }
    }

    Ok(FileDiff {
        path: file_path.to_path_buf(),
        is_binary: false,
        hunks: Vec::new(),
    })
}

fn synthesize_untracked_diff(rel_path: &Path, abs_path: &Path) -> CoreResult<FileDiff> {
    let bytes = std::fs::read(abs_path).map_err(|err| {
        CoreError::GitReadFailed(format!(
            "failed to read untracked file '{}': {err}",
            rel_path.display()
        ))
    })?;

    let is_binary = bytes.len() > MAX_UNTRACKED_DIFF_BYTES
        || bytes.iter().take(8_192).any(|&b| b == 0);
    if is_binary {
        return Ok(FileDiff {
            path: rel_path.to_path_buf(),
            is_binary: true,
            hunks: Vec::new(),
        });
    }

    let text = String::from_utf8_lossy(&bytes);
    let mut lines = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        lines.push(DiffLine {
            kind: DiffLineKind::Addition,
            old_lineno: None,
            new_lineno: Some((idx + 1) as u32),
            content: line.to_string(),
        });
    }

    let header = format!("@@ -0,0 +1,{} @@ (untracked file)", lines.len());
    Ok(FileDiff {
        path: rel_path.to_path_buf(),
        is_binary: false,
        hunks: vec![DiffHunk { header, lines }],
    })
}

/// Parses standard unified diff output (`git diff --unified=3`) into structured `FileDiff` hunks.
#[must_use]
pub fn parse_unified_diff(file_path: &Path, raw: &str) -> FileDiff {
    let mut hunks = Vec::new();
    let mut current_hunk: Option<DiffHunk> = None;
    let mut old_line: u32 = 0;
    let mut new_line: u32 = 0;
    let mut is_binary = false;

    for line in raw.lines() {
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            is_binary = true;
            continue;
        }

        if line.starts_with("@@ ") {
            if let Some(hunk) = current_hunk.take() {
                hunks.push(hunk);
            }
            let (parsed_old, parsed_new) = parse_hunk_start_lines(line);
            old_line = parsed_old;
            new_line = parsed_new;
            current_hunk = Some(DiffHunk {
                header: line.to_string(),
                lines: Vec::new(),
            });
            continue;
        }

        let Some(hunk) = current_hunk.as_mut() else {
            continue;
        };

        if let Some(rest) = line.strip_prefix('+') {
            hunk.lines.push(DiffLine {
                kind: DiffLineKind::Addition,
                old_lineno: None,
                new_lineno: Some(new_line),
                content: rest.to_string(),
            });
            new_line = new_line.saturating_add(1);
        } else if let Some(rest) = line.strip_prefix('-') {
            hunk.lines.push(DiffLine {
                kind: DiffLineKind::Deletion,
                old_lineno: Some(old_line),
                new_lineno: None,
                content: rest.to_string(),
            });
            old_line = old_line.saturating_add(1);
        } else if let Some(rest) = line.strip_prefix(' ') {
            hunk.lines.push(DiffLine {
                kind: DiffLineKind::Context,
                old_lineno: Some(old_line),
                new_lineno: Some(new_line),
                content: rest.to_string(),
            });
            old_line = old_line.saturating_add(1);
            new_line = new_line.saturating_add(1);
        }
    }

    if let Some(hunk) = current_hunk {
        hunks.push(hunk);
    }

    FileDiff {
        path: file_path.to_path_buf(),
        is_binary,
        hunks,
    }
}

/// Extracts `(old_start, new_start)` from a unified diff header like `@@ -12,6 +14,8 @@ fn main()`.
fn parse_hunk_start_lines(header: &str) -> (u32, u32) {
    let mut parts = header.split_whitespace();
    let _at = parts.next(); // "@@"
    let old_part = parts.next().unwrap_or("-1");
    let new_part = parts.next().unwrap_or("+1");

    let parse_start = |token: &str, prefix: char| -> u32 {
        token
            .strip_prefix(prefix)
            .unwrap_or(token)
            .split(',')
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(1)
    };

    (parse_start(old_part, '-'), parse_start(new_part, '+'))
}

/// Reconstructs a minimal, valid unified diff patch containing a single `DiffHunk`
/// suitable for piping via stdin to `git apply --cached` / `git apply --reverse`.
#[must_use]
pub fn build_single_hunk_patch(file_path: &Path, hunk: &DiffHunk) -> String {
    let rel = file_path.to_string_lossy().replace('\\', "/");
    let mut patch = String::new();
    patch.push_str(&format!("--- a/{rel}\n+++ b/{rel}\n{}\n", hunk.header));

    for line in &hunk.lines {
        match line.kind {
            DiffLineKind::Context => {
                patch.push(' ');
                patch.push_str(&line.content);
                patch.push('\n');
            }
            DiffLineKind::Addition => {
                patch.push('+');
                patch.push_str(&line.content);
                patch.push('\n');
            }
            DiffLineKind::Deletion => {
                patch.push('-');
                patch.push_str(&line.content);
                patch.push('\n');
            }
            DiffLineKind::HunkHeader => {}
        }
    }

    patch
}

/// Reads the list of files changed by a historical commit (including root & merge commits via `--root -m --first-parent`).
pub fn read_commit_changed_files(repo_path: &Path, oid: &CommitOid) -> CoreResult<Vec<ChangedFile>> {
    let output = run_git(
        repo_path,
        &[
            "diff-tree",
            "--no-commit-id",
            "--root",
            "-m",
            "--first-parent",
            "-r",
            "--name-status",
            "-z",
            oid.as_str(),
        ],
    )?;
    if !output.status.success() {
        return Err(CoreError::GitReadFailed(format!(
            "git diff-tree failed for {}: {}",
            oid.short(),
            extract_stderr(&output)
        )));
    }

    Ok(parse_name_status_z(&output.stdout))
}

/// Parses NUL-delimited `git diff-tree --name-status -z` output into `Vec<ChangedFile>`.
#[must_use]
pub fn parse_name_status_z(raw: &[u8]) -> Vec<ChangedFile> {
    let tokens: Vec<&[u8]> = raw.split(|&b| b == 0).filter(|s| !s.is_empty()).collect();
    let mut files = Vec::new();
    let mut i = 0;

    while i < tokens.len() {
        let code_bytes = tokens[i];
        let Some(&first) = code_bytes.first() else {
            i += 1;
            continue;
        };

        if matches!(first, b'R' | b'C') {
            if i + 2 < tokens.len() {
                let old_path = PathBuf::from(String::from_utf8_lossy(tokens[i + 1]).into_owned());
                let new_path = PathBuf::from(String::from_utf8_lossy(tokens[i + 2]).into_owned());
                files.push(ChangedFile {
                    path: new_path,
                    old_path: Some(old_path),
                    status: FileChangeStatus::Renamed,
                    is_binary: false,
                });
            }
            i += 3;
            continue;
        }

        if let Some(status) = map_status_code(first)
            && i + 1 < tokens.len()
        {
            let path = PathBuf::from(String::from_utf8_lossy(tokens[i + 1]).into_owned());
            files.push(ChangedFile {
                path,
                old_path: None,
                status,
                is_binary: false,
            });
            i += 2;
            continue;
        }

        i += 1;
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

/// Reads the unified diff of a single file within a historical commit.
pub fn read_commit_file_inline_diff(
    repo_path: &Path,
    oid: &CommitOid,
    file_path: &Path,
) -> CoreResult<FileDiff> {
    let path_str = file_path.to_string_lossy();
    let output = run_git(
        repo_path,
        &[
            "show",
            "--first-parent",
            "--pretty=format:",
            "--unified=3",
            "--no-ext-diff",
            oid.as_str(),
            "--",
            &path_str,
        ],
    )?;
    if !output.status.success() {
        return Err(CoreError::GitReadFailed(format!(
            "git show diff failed for {} ({}): {}",
            oid.short(),
            file_path.display(),
            extract_stderr(&output)
        )));
    }

    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_unified_diff(file_path, &text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain_z_with_spaces_renames_and_untracked() {
        let raw = b" M src/my file.rs\0?? notes.txt\0A  staged.rs\0R  new name.rs\0old name.rs\0UU conflict.rs\0";
        let status = parse_porcelain_z(raw);

        assert_eq!(status.staged.len(), 2);
        assert_eq!(status.unstaged.len(), 3);
        assert!(status
            .staged
            .iter()
            .any(|f| f.path == Path::new("new name.rs") && f.old_path.as_deref() == Some(Path::new("old name.rs"))));
        assert!(status
            .unstaged
            .iter()
            .any(|f| f.path == Path::new("src/my file.rs") && f.status == FileChangeStatus::Modified));
        assert!(status
            .unstaged
            .iter()
            .any(|f| f.path == Path::new("notes.txt") && f.status == FileChangeStatus::Untracked));
        assert!(status
            .unstaged
            .iter()
            .any(|f| f.path == Path::new("conflict.rs") && f.status == FileChangeStatus::Conflicted));
    }

    #[test]
    fn parses_unified_diff_hunks_and_line_numbers() {
        let raw = "\
diff --git a/src/lib.rs b/src/lib.rs
index 1111111..2222222 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -10,3 +10,4 @@ fn demo() {
 let a = 1;
-let b = 2;
+let b = 20;
+let c = 30;
 let d = 4;
";
        let diff = parse_unified_diff(Path::new("src/lib.rs"), raw);
        assert!(!diff.is_binary);
        assert_eq!(diff.hunks.len(), 1);
        let lines = &diff.hunks[0].lines;
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0].kind, DiffLineKind::Context);
        assert_eq!(lines[0].old_lineno, Some(10));
        assert_eq!(lines[0].new_lineno, Some(10));
        assert_eq!(lines[1].kind, DiffLineKind::Deletion);
        assert_eq!(lines[1].old_lineno, Some(11));
        assert_eq!(lines[2].kind, DiffLineKind::Addition);
        assert_eq!(lines[2].new_lineno, Some(11));
        assert_eq!(lines[3].kind, DiffLineKind::Addition);
        assert_eq!(lines[3].new_lineno, Some(12));
        assert_eq!(lines[4].old_lineno, Some(12));
        assert_eq!(lines[4].new_lineno, Some(13));
    }
}
