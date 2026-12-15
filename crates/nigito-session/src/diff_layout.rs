use nigito_core::{DiffLine, DiffLineKind, FileDiff};

/// Single row rendered in Inline diff mode, preserving `hunk_index` for hunk-level staging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineDiffRow {
    HunkHeader {
        hunk_index: usize,
        header: String,
    },
    Line(DiffLine),
}

/// One side (left = old, right = new) of a synchronized Side-by-Side diff row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideBySideCell {
    pub lineno: Option<u32>,
    pub kind: DiffLineKind,
    pub content: String,
}

/// Single row rendered in Side-by-Side diff mode, preserving `hunk_index` for hunk-level staging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SideBySideRow {
    HunkHeader {
        hunk_index: usize,
        header: String,
    },
    Pair {
        left: Option<SideBySideCell>,
        right: Option<SideBySideCell>,
    },
}

/// Computes `(additions, deletions)` counts across all hunks of a `FileDiff`.
#[must_use]
pub fn diff_line_stats(diff: &FileDiff) -> (usize, usize) {
    let mut additions = 0usize;
    let mut deletions = 0usize;
    for hunk in &diff.hunks {
        for line in &hunk.lines {
            match line.kind {
                DiffLineKind::Addition => additions += 1,
                DiffLineKind::Deletion => deletions += 1,
                _ => {}
            }
        }
    }
    (additions, deletions)
}

/// Flattens a `FileDiff` into virtualized `InlineDiffRow` items.
#[must_use]
pub fn build_inline_rows(diff: &FileDiff) -> Vec<InlineDiffRow> {
    let mut rows = Vec::new();
    for (hunk_index, hunk) in diff.hunks.iter().enumerate() {
        rows.push(InlineDiffRow::HunkHeader {
            hunk_index,
            header: hunk.header.clone(),
        });
        for line in &hunk.lines {
            rows.push(InlineDiffRow::Line(line.clone()));
        }
    }
    rows
}

/// Pairs contiguous `Deletion` and `Addition` runs into aligned left/right `SideBySideRow`s.
#[must_use]
pub fn build_side_by_side_rows(diff: &FileDiff) -> Vec<SideBySideRow> {
    let mut rows = Vec::new();
    let mut pending_deletions: Vec<SideBySideCell> = Vec::new();
    let mut pending_additions: Vec<SideBySideCell> = Vec::new();

    let flush_pending = |dels: &mut Vec<SideBySideCell>,
                         adds: &mut Vec<SideBySideCell>,
                         out: &mut Vec<SideBySideRow>| {
        let max_len = dels.len().max(adds.len());
        for i in 0..max_len {
            out.push(SideBySideRow::Pair {
                left: dels.get(i).cloned(),
                right: adds.get(i).cloned(),
            });
        }
        dels.clear();
        adds.clear();
    };

    for (hunk_index, hunk) in diff.hunks.iter().enumerate() {
        rows.push(SideBySideRow::HunkHeader {
            hunk_index,
            header: hunk.header.clone(),
        });

        for line in &hunk.lines {
            match line.kind {
                DiffLineKind::Deletion => {
                    pending_deletions.push(SideBySideCell {
                        lineno: line.old_lineno,
                        kind: DiffLineKind::Deletion,
                        content: line.content.clone(),
                    });
                }
                DiffLineKind::Addition => {
                    pending_additions.push(SideBySideCell {
                        lineno: line.new_lineno,
                        kind: DiffLineKind::Addition,
                        content: line.content.clone(),
                    });
                }
                DiffLineKind::Context | DiffLineKind::HunkHeader => {
                    flush_pending(&mut pending_deletions, &mut pending_additions, &mut rows);
                    rows.push(SideBySideRow::Pair {
                        left: Some(SideBySideCell {
                            lineno: line.old_lineno,
                            kind: DiffLineKind::Context,
                            content: line.content.clone(),
                        }),
                        right: Some(SideBySideCell {
                            lineno: line.new_lineno,
                            kind: DiffLineKind::Context,
                            content: line.content.clone(),
                        }),
                    });
                }
            }
        }

        flush_pending(&mut pending_deletions, &mut pending_additions, &mut rows);
    }

    rows
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use nigito_core::DiffHunk;

    use super::*;

    #[test]
    fn pairs_contiguous_deletions_and_additions_side_by_side() {
        let diff = FileDiff {
            path: PathBuf::from("src/lib.rs"),
            is_binary: false,
            hunks: vec![DiffHunk {
                header: "@@ -1,3 +1,4 @@".to_string(),
                lines: vec![
                    DiffLine {
                        kind: DiffLineKind::Context,
                        old_lineno: Some(1),
                        new_lineno: Some(1),
                        content: "fn a() {}".to_string(),
                    },
                    DiffLine {
                        kind: DiffLineKind::Deletion,
                        old_lineno: Some(2),
                        new_lineno: None,
                        content: "let x = 1;".to_string(),
                    },
                    DiffLine {
                        kind: DiffLineKind::Addition,
                        old_lineno: None,
                        new_lineno: Some(2),
                        content: "let x = 2;".to_string(),
                    },
                    DiffLine {
                        kind: DiffLineKind::Addition,
                        old_lineno: None,
                        new_lineno: Some(3),
                        content: "let y = 3;".to_string(),
                    },
                ],
            }],
        };

        let sbs = build_side_by_side_rows(&diff);
        assert_eq!(sbs.len(), 4); // 1 header + 1 context + 2 paired change rows
        assert!(matches!(
            &sbs[2],
            SideBySideRow::Pair { left: Some(l), right: Some(r) }
            if l.content == "let x = 1;" && r.content == "let x = 2;"
        ));
        assert!(matches!(
            &sbs[3],
            SideBySideRow::Pair { left: None, right: Some(r) }
            if r.content == "let y = 3;"
        ));
        assert_eq!(diff_line_stats(&diff), (2, 1));
    }
}
