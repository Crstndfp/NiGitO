use std::fs::{self, File};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nigito_core::{
    ConflictBlock, ConflictFile, ConflictResolutionChoice, ConflictSegment, CoreError, CoreResult,
    GitConflictPort,
};

use crate::command::{extract_stderr, run_git};

/// Maximum file size (2 MiB) parsed as textual conflict markers before treating as binary.
const MAX_CONFLICT_TEXT_BYTES: usize = 2 * 1024 * 1024;

/// Validates that `file_path` is a safe repository-relative path inside `repo_path`
/// (rejecting `..`, `.git`, absolute paths, and symlinks).
fn resolve_safe_worktree_path(repo_path: &Path, file_path: &Path) -> CoreResult<PathBuf> {
    if file_path.as_os_str().is_empty() || file_path.is_absolute() {
        return Err(CoreError::SecurityBlocked(format!(
            "refusing unsafe conflict path '{}'",
            file_path.display()
        )));
    }

    for comp in file_path.components() {
        match comp {
            Component::Normal(part) => {
                if part.eq_ignore_ascii_case(".git") {
                    return Err(CoreError::SecurityBlocked(
                        "refusing to modify paths inside .git".to_string(),
                    ));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::SecurityBlocked(format!(
                    "path traversal rejected for '{}'",
                    file_path.display()
                )));
            }
        }
    }

    let canonical_root = repo_path.canonicalize().map_err(|err| {
        CoreError::SecurityBlocked(format!("unable to canonicalize repository root: {err}"))
    })?;

    let target = canonical_root.join(file_path);

    // Verify the deepest existing ancestor stays strictly within `canonical_root`.
    let mut probe: Option<&Path> = target.parent();
    while let Some(dir) = probe {
        if dir.exists() {
            let canonical_dir = dir.canonicalize().map_err(|err| {
                CoreError::SecurityBlocked(format!(
                    "unable to canonicalize parent directory '{}': {err}",
                    dir.display()
                ))
            })?;
            if !canonical_dir.starts_with(&canonical_root) {
                return Err(CoreError::SecurityBlocked(
                    "refusing to access path escaping repository root".to_string(),
                ));
            }
            break;
        }
        probe = dir.parent();
    }

    if let Ok(meta) = fs::symlink_metadata(&target)
        && meta.file_type().is_symlink()
    {
        return Err(CoreError::SecurityBlocked(format!(
            "refusing to resolve conflict through symlink '{}'",
            file_path.display()
        )));
    }

    Ok(target)
}

fn split_text_lines(raw: &str) -> (Vec<String>, &'static str, bool) {
    if raw.is_empty() {
        return (Vec::new(), "\n", false);
    }
    let line_ending = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let has_trailing_newline = raw.ends_with('\n');
    let body = if let Some(stripped) = raw.strip_suffix("\r\n") {
        stripped
    } else if let Some(stripped) = raw.strip_suffix('\n') {
        stripped
    } else {
        raw
    };
    let lines = body
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    (lines, line_ending, has_trailing_newline)
}

fn join_text_lines(lines: &[String], line_ending: &str, has_trailing_newline: bool) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = lines.join(line_ending);
    if has_trailing_newline {
        out.push_str(line_ending);
    }
    out
}

fn parse_marker(line: &str, ch: u8, expected_len: Option<usize>) -> Option<(usize, &str)> {
    let bytes = line.as_bytes();
    let len = bytes.iter().take_while(|&&b| b == ch).count();
    if len < 7 {
        return None;
    }
    if let Some(exp) = expected_len
        && len != exp
    {
        return None;
    }

    let rest = &line[len..];
    if ch == b'=' {
        rest.is_empty().then_some((len, ""))
    } else if rest.is_empty() {
        Some((len, ""))
    } else {
        rest.strip_prefix(' ').map(|label| (len, label.trim()))
    }
}

/// Parses 2-way (`<<<<<<<` / `=======` / `>>>>>>>`) and `diff3` (`|||||||`) conflict markers
/// losslessly into `ConflictFile`. Unclosed or malformed markers are preserved as `Clean` lines.
#[must_use]
pub fn parse_conflict_text(path: &Path, raw: &str) -> ConflictFile {
    let (lines, line_ending, has_trailing_newline) = split_text_lines(raw);
    let mut segments: Vec<ConflictSegment> = Vec::new();
    let mut clean_buf: Vec<String> = Vec::new();
    let mut clean_start_line: u32 = 1;
    let mut conflict_idx: usize = 0;

    let mut i = 0;
    while i < lines.len() {
        if let Some((marker_len, ours_label_raw)) = parse_marker(&lines[i], b'<', None) {
            let mut ours_lines: Vec<String> = Vec::new();
            let mut base_label: Option<String> = None;
            let mut base_lines: Option<Vec<String>> = None;
            let mut theirs_lines: Vec<String> = Vec::new();

            #[derive(Clone, Copy, PartialEq, Eq)]
            enum Phase {
                Ours,
                Base,
                Theirs,
            }

            let mut phase = Phase::Ours;
            let mut closed_at: Option<(usize, String)> = None;
            let mut j = i + 1;

            while j < lines.len() {
                let cur = &lines[j];
                match phase {
                    Phase::Ours => {
                        if let Some((_, b_label)) = parse_marker(cur, b'|', Some(marker_len)) {
                            base_label = Some(b_label.to_string());
                            base_lines = Some(Vec::new());
                            phase = Phase::Base;
                        } else if parse_marker(cur, b'=', Some(marker_len)).is_some() {
                            phase = Phase::Theirs;
                        } else if parse_marker(cur, b'<', None).is_some() {
                            // Unclosed outer marker before another `<<<<<<<`; fall back cleanly.
                            break;
                        } else {
                            ours_lines.push(cur.clone());
                        }
                    }
                    Phase::Base => {
                        if parse_marker(cur, b'=', Some(marker_len)).is_some() {
                            phase = Phase::Theirs;
                        } else if parse_marker(cur, b'<', None).is_some()
                            || parse_marker(cur, b'>', Some(marker_len)).is_some()
                        {
                            break;
                        } else if let Some(ref mut b_vec) = base_lines {
                            b_vec.push(cur.clone());
                        }
                    }
                    Phase::Theirs => {
                        if let Some((_, t_label)) = parse_marker(cur, b'>', Some(marker_len)) {
                            closed_at = Some((j, t_label.to_string()));
                            break;
                        } else if parse_marker(cur, b'<', None).is_some() {
                            break;
                        } else {
                            theirs_lines.push(cur.clone());
                        }
                    }
                }
                j += 1;
            }

            if let Some((end_idx, theirs_label)) = closed_at {
                if !clean_buf.is_empty() {
                    segments.push(ConflictSegment::Clean {
                        start_line: clean_start_line,
                        lines: std::mem::take(&mut clean_buf),
                    });
                }

                segments.push(ConflictSegment::Conflict(ConflictBlock {
                    index: conflict_idx,
                    start_line: (i + 1) as u32,
                    ours_label: if ours_label_raw.is_empty() {
                        "Current (Ours)".to_string()
                    } else {
                        ours_label_raw.to_string()
                    },
                    base_label: base_label.map(|l| {
                        if l.is_empty() {
                            "Base".to_string()
                        } else {
                            l
                        }
                    }),
                    theirs_label: if theirs_label.is_empty() {
                        "Incoming (Theirs)".to_string()
                    } else {
                        theirs_label
                    },
                    ours_lines,
                    base_lines,
                    theirs_lines,
                }));

                conflict_idx += 1;
                i = end_idx + 1;
                clean_start_line = (i + 1) as u32;
                continue;
            }
        }

        if clean_buf.is_empty() {
            clean_start_line = (i + 1) as u32;
        }
        clean_buf.push(lines[i].clone());
        i += 1;
    }

    if !clean_buf.is_empty() {
        segments.push(ConflictSegment::Clean {
            start_line: clean_start_line,
            lines: clean_buf,
        });
    }

    ConflictFile {
        path: path.to_path_buf(),
        is_binary: false,
        exists_on_disk: true,
        line_ending: line_ending.to_string(),
        has_trailing_newline,
        segments,
    }
}

/// Renders a `ConflictFile` back to text, replacing targeted conflict block(s) with `choice`
/// while keeping any untouched conflict blocks intact in standard Git marker format.
fn serialize_conflict_resolution(
    conflict_file: &ConflictFile,
    mut resolver: impl FnMut(&ConflictBlock) -> Option<ConflictResolutionChoice>,
) -> String {
    let mut out_lines: Vec<String> = Vec::new();

    for seg in &conflict_file.segments {
        match seg {
            ConflictSegment::Clean { lines, .. } => {
                out_lines.extend_from_slice(lines);
            }
            ConflictSegment::Conflict(block) => {
                if let Some(choice) = resolver(block) {
                    out_lines.extend(block.resolve_lines(choice));
                } else {
                    out_lines.push(format!("<<<<<<< {}", block.ours_label));
                    out_lines.extend_from_slice(&block.ours_lines);
                    if let Some(ref base_lines) = block.base_lines {
                        let b_lbl = block.base_label.as_deref().unwrap_or("base");
                        out_lines.push(format!("||||||| {b_lbl}"));
                        out_lines.extend_from_slice(base_lines);
                    }
                    out_lines.push("=======".to_string());
                    out_lines.extend_from_slice(&block.theirs_lines);
                    out_lines.push(format!(">>>>>>> {}", block.theirs_label));
                }
            }
        }
    }

    join_text_lines(
        &out_lines,
        &conflict_file.line_ending,
        conflict_file.has_trailing_newline,
    )
}

fn atomic_write_worktree_file(target_path: &Path, content: &[u8]) -> CoreResult<()> {
    let parent = target_path.parent().ok_or_else(|| {
        CoreError::GitWriteFailed(format!(
            "invalid parent directory for '{}'",
            target_path.display()
        ))
    })?;

    let existing_perms = fs::metadata(target_path).ok().map(|m| m.permissions());
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(".nigito-conflict-{pid}-{nanos}.tmp"));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        if let Some(perms) = existing_perms {
            let _ = file.set_permissions(perms);
        }
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&tmp_path, target_path)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(CoreError::GitWriteFailed(format!(
            "failed to write resolved conflict file '{}': {err}",
            target_path.display()
        )));
    }

    Ok(())
}

/// Checks which unmerged index stages (`1` = base, `2` = ours, `3` = theirs) exist for `file_path`.
fn query_unmerged_stages(repo_path: &Path, file_path: &Path) -> CoreResult<Vec<u8>> {
    let path_str = file_path.to_string_lossy();
    let output = run_git(repo_path, &["ls-files", "--unmerged", "-z", "--", &path_str])?;
    if !output.status.success() {
        return Err(CoreError::GitReadFailed(format!(
            "git ls-files --unmerged failed for '{}': {}",
            file_path.display(),
            extract_stderr(&output)
        )));
    }

    let mut stages = Vec::new();
    for entry in output.stdout.split(|&b| b == 0).filter(|s| !s.is_empty()) {
        let text = String::from_utf8_lossy(entry);
        if let Some((meta, _path)) = text.split_once('\t')
            && let Some(stage_str) = meta.split_whitespace().nth(2)
            && let Ok(stage) = stage_str.parse::<u8>()
            && !stages.contains(&stage)
        {
            stages.push(stage);
        }
    }
    Ok(stages)
}

/// Sanitized Git adapter implementing `GitConflictPort` with zero shell invocations and atomic writes.
#[derive(Debug, Default, Clone, Copy)]
pub struct SanitizedGitConflict;

impl SanitizedGitConflict {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl GitConflictPort for SanitizedGitConflict {
    fn read_conflict_file(&self, repo_path: &Path, file_path: &Path) -> CoreResult<ConflictFile> {
        let target = resolve_safe_worktree_path(repo_path, file_path)?;
        if !target.exists() {
            return Ok(ConflictFile {
                path: file_path.to_path_buf(),
                is_binary: false,
                exists_on_disk: false,
                line_ending: "\n".to_string(),
                has_trailing_newline: true,
                segments: Vec::new(),
            });
        }

        let bytes = fs::read(&target).map_err(|err| {
            CoreError::GitReadFailed(format!(
                "failed to read conflicted file '{}': {err}",
                file_path.display()
            ))
        })?;

        let is_binary = bytes.len() > MAX_CONFLICT_TEXT_BYTES
            || bytes.iter().take(8_192).any(|&b| b == 0)
            || std::str::from_utf8(&bytes).is_err();

        if is_binary {
            return Ok(ConflictFile {
                path: file_path.to_path_buf(),
                is_binary: true,
                exists_on_disk: true,
                line_ending: "\n".to_string(),
                has_trailing_newline: false,
                segments: Vec::new(),
            });
        }

        let text = std::str::from_utf8(&bytes).unwrap_or_default();
        Ok(parse_conflict_text(file_path, text))
    }

    fn resolve_conflict_block(
        &self,
        repo_path: &Path,
        file_path: &Path,
        conflict_index: usize,
        choice: ConflictResolutionChoice,
    ) -> CoreResult<ConflictFile> {
        let target = resolve_safe_worktree_path(repo_path, file_path)?;
        let current = self.read_conflict_file(repo_path, file_path)?;
        if current.is_binary || !current.exists_on_disk {
            return Err(CoreError::GitWriteFailed(format!(
                "'{}' cannot be resolved per block (use Ours / Theirs file checkout)",
                file_path.display()
            )));
        }

        let total = current.conflict_count();
        if conflict_index >= total {
            return Err(CoreError::GitWriteFailed(format!(
                "conflict block #{conflict_index} out of range ({total} blocks in '{}')",
                file_path.display()
            )));
        }

        let updated_text = serialize_conflict_resolution(&current, |block| {
            (block.index == conflict_index).then_some(choice)
        });
        atomic_write_worktree_file(&target, updated_text.as_bytes())?;
        Ok(parse_conflict_text(file_path, &updated_text))
    }

    fn resolve_all_blocks(
        &self,
        repo_path: &Path,
        file_path: &Path,
        choice: ConflictResolutionChoice,
    ) -> CoreResult<ConflictFile> {
        let target = resolve_safe_worktree_path(repo_path, file_path)?;
        let current = self.read_conflict_file(repo_path, file_path)?;
        if current.is_binary || !current.exists_on_disk {
            return Err(CoreError::GitWriteFailed(format!(
                "'{}' has no textual conflict blocks (use Ours / Theirs file checkout)",
                file_path.display()
            )));
        }

        let updated_text = serialize_conflict_resolution(&current, |_| Some(choice));
        atomic_write_worktree_file(&target, updated_text.as_bytes())?;
        Ok(parse_conflict_text(file_path, &updated_text))
    }

    fn checkout_conflict_side(
        &self,
        repo_path: &Path,
        file_path: &Path,
        ours: bool,
    ) -> CoreResult<()> {
        let _ = resolve_safe_worktree_path(repo_path, file_path)?;
        let stages = query_unmerged_stages(repo_path, file_path)?;
        if stages.is_empty() {
            return Err(CoreError::GitWriteFailed(format!(
                "'{}' does not have unmerged index entries",
                file_path.display()
            )));
        }

        let target_stage = if ours { 2 } else { 3 };
        let path_str = file_path.to_string_lossy();

        if stages.contains(&target_stage) {
            let side_flag = if ours { "--ours" } else { "--theirs" };
            let checkout_out = run_git(repo_path, &["checkout", side_flag, "--", &path_str])?;
            if !checkout_out.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "git checkout {side_flag} failed for '{}': {}",
                    file_path.display(),
                    extract_stderr(&checkout_out)
                )));
            }

            let add_out = run_git(repo_path, &["add", "--", &path_str])?;
            if !add_out.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "git add failed after {side_flag} checkout for '{}': {}",
                    file_path.display(),
                    extract_stderr(&add_out)
                )));
            }
        } else {
            // Chosen side deleted the file (`DU`, `UD`, or `DD` conflict): remove from working tree & index.
            let rm_out = run_git(repo_path, &["rm", "-f", "--ignore-unmatch", "--", &path_str])?;
            if !rm_out.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "git rm failed while applying deletion resolution for '{}': {}",
                    file_path.display(),
                    extract_stderr(&rm_out)
                )));
            }
        }

        Ok(())
    }

    fn mark_conflict_resolved(&self, repo_path: &Path, file_path: &Path) -> CoreResult<()> {
        let target = resolve_safe_worktree_path(repo_path, file_path)?;
        let path_str = file_path.to_string_lossy();

        if target.exists() {
            let cf = self.read_conflict_file(repo_path, file_path)?;
            if !cf.is_binary && cf.conflict_count() > 0 {
                return Err(CoreError::GitWriteFailed(format!(
                    "cannot mark '{}' as resolved: {} unresolved conflict block(s) remain",
                    file_path.display(),
                    cf.conflict_count()
                )));
            }
            let output = run_git(repo_path, &["add", "--", &path_str])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "failed to mark '{}' resolved: {}",
                    file_path.display(),
                    extract_stderr(&output)
                )));
            }
        } else {
            let output = run_git(repo_path, &["rm", "-f", "--ignore-unmatch", "--", &path_str])?;
            if !output.status.success() {
                return Err(CoreError::GitWriteFailed(format!(
                    "failed to stage deletion resolution for '{}': {}",
                    file_path.display(),
                    extract_stderr(&output)
                )));
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use nigito_core::{FileChangeStatus, GitHistoryPort, GitReadPort, InProgressOperation};

    use super::*;
    use crate::{GixGitReader, SanitizedGitHistory};

    fn make_conflict_repo(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("nigito-conflict-test-{tag}-{nanos}"));
        fs::create_dir_all(&dir).expect("create temp repo");

        for args in [
            vec!["init", "-b", "develop"],
            vec!["config", "user.name", "NiGiTo Test"],
            vec!["config", "user.email", "test@nigito.dev"],
        ] {
            let status = Command::new("git")
                .current_dir(&dir)
                .args(&args)
                .status()
                .expect("git init");
            assert!(status.success());
        }
        dir
    }

    #[test]
    fn parses_2way_and_diff3_markers_and_preserves_crlf_and_trailing_newlines() {
        let raw = concat!(
            "fn header() {}\r\n",
            "<<<<<<< HEAD\r\n",
            "let port = 8080;\r\n",
            "||||||| base\r\n",
            "let port = 3000;\r\n",
            "=======\r\n",
            "let port = 9090;\r\n",
            ">>>>>>> feature/ports\r\n",
            "fn middle() {}\r\n",
            "<<<<<<< HEAD\r\n",
            "let tls = true;\r\n",
            "=======\r\n",
            "let tls = false;\r\n",
            ">>>>>>> feature/ports"
        );

        let parsed = parse_conflict_text(Path::new("src/config.rs"), raw);
        assert_eq!(parsed.line_ending, "\r\n");
        assert!(!parsed.has_trailing_newline);
        assert_eq!(parsed.conflict_count(), 2);

        // Resolve first block with Theirs while leaving second block untouched.
        let partial = serialize_conflict_resolution(&parsed, |b| {
            (b.index == 0).then_some(ConflictResolutionChoice::Theirs)
        });
        let reparsed = parse_conflict_text(Path::new("src/config.rs"), &partial);
        assert_eq!(reparsed.conflict_count(), 1);
        assert_eq!(reparsed.line_ending, "\r\n");
        assert!(!reparsed.has_trailing_newline);

        // Resolve remaining block with BothOursFirst.
        let final_text = serialize_conflict_resolution(&reparsed, |_| {
            Some(ConflictResolutionChoice::BothOursFirst)
        });
        assert_eq!(
            final_text,
            "fn header() {}\r\nlet port = 9090;\r\nfn middle() {}\r\nlet tls = true;\r\nlet tls = false;"
        );
    }

    #[test]
    fn resolves_real_git_merge_and_delete_modify_conflicts_end_to_end() {
        let dir = make_conflict_repo("e2e");
        fs::write(
            dir.join("app.rs"),
            "fn top() {}\nfn greet() -> &'static str { \"base\" }\nfn bottom() {}\n",
        )
        .unwrap();
        fs::write(dir.join("obsolete.txt"), "remove-or-edit\n").unwrap();

        assert!(Command::new("git").current_dir(&dir).args(["add", "-A"]).status().unwrap().success());
        assert!(Command::new("git").current_dir(&dir).args(["commit", "-m", "chore: base"]).status().unwrap().success());

        // Feature branch edits app.rs AND modifies obsolete.txt
        assert!(Command::new("git").current_dir(&dir).args(["checkout", "-b", "feature/greet"]).status().unwrap().success());
        fs::write(
            dir.join("app.rs"),
            "fn top() {}\nfn greet() -> &'static str { \"incoming\" }\nfn bottom() {}\n",
        )
        .unwrap();
        fs::write(dir.join("obsolete.txt"), "modified-on-feature\n").unwrap();
        assert!(Command::new("git").current_dir(&dir).args(["commit", "-am", "feat: incoming"]).status().unwrap().success());

        // Develop branch edits app.rs AND deletes obsolete.txt (`DU` conflict!)
        assert!(Command::new("git").current_dir(&dir).args(["checkout", "develop"]).status().unwrap().success());
        fs::write(
            dir.join("app.rs"),
            "fn top() {}\nfn greet() -> &'static str { \"current\" }\nfn bottom() {}\n",
        )
        .unwrap();
        assert!(Command::new("git").current_dir(&dir).args(["rm", "obsolete.txt"]).status().unwrap().success());
        assert!(Command::new("git").current_dir(&dir).args(["commit", "-am", "feat: current"]).status().unwrap().success());

        // Trigger conflicting merge via SanitizedGitHistory
        let history = SanitizedGitHistory::new();
        assert!(history.merge_into_head(&dir, "feature/greet").is_err());
        assert_eq!(history.detect_in_progress(&dir), Some(InProgressOperation::Merging));

        let reader = GixGitReader::new();
        let status = reader.read_worktree_status(&dir).unwrap();
        assert_eq!(status.conflicted_count(), 2);
        assert!(status.unstaged.iter().all(|f| f.status == FileChangeStatus::Conflicted));

        let resolver = SanitizedGitConflict::new();

        // Guard: cannot mark app.rs resolved while conflict markers still exist
        assert!(resolver.mark_conflict_resolved(&dir, Path::new("app.rs")).is_err());

        // Reject path traversal
        assert!(matches!(
            resolver.read_conflict_file(&dir, Path::new("../outside.txt")),
            Err(CoreError::SecurityBlocked(_))
        ));

        // Resolve app.rs block #0 using Incoming (Theirs) and stage resolved
        let cf = resolver.read_conflict_file(&dir, Path::new("app.rs")).unwrap();
        assert_eq!(cf.conflict_count(), 1);
        let after = resolver
            .resolve_conflict_block(&dir, Path::new("app.rs"), 0, ConflictResolutionChoice::Theirs)
            .unwrap();
        assert!(after.can_mark_resolved());
        resolver.mark_conflict_resolved(&dir, Path::new("app.rs")).unwrap();

        // Resolve DU conflict (`obsolete.txt` deleted on Ours) by choosing Ours (`ours = true`)
        resolver
            .checkout_conflict_side(&dir, Path::new("obsolete.txt"), true)
            .unwrap();
        assert!(!dir.join("obsolete.txt").exists());

        // Zero conflicts left -> `continue_in_progress` completes the merge commit cleanly!
        let status_after = reader.read_worktree_status(&dir).unwrap();
        assert_eq!(status_after.conflicted_count(), 0);
        history
            .continue_in_progress(&dir, InProgressOperation::Merging)
            .unwrap();
        assert_eq!(history.detect_in_progress(&dir), None);
        assert!(fs::read_to_string(dir.join("app.rs")).unwrap().contains("\"incoming\""));

        let _ = fs::remove_dir_all(&dir);
    }
}
