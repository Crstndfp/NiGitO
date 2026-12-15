use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px, uniform_list,
};
use nigito_core::{DiffLineKind, DiffSource, DiffViewMode, FileDiff};
use nigito_session::{
    InlineDiffRow, SideBySideCell, SideBySideRow, build_inline_rows, build_side_by_side_rows,
    diff_line_stats,
};

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

const DIFF_ROW_HEIGHT: f32 = 24.0;

fn render_hunk_header_row(
    row_ix: usize,
    hunk_index: usize,
    header: String,
    source: &DiffSource,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let is_unstaged = matches!(source, DiffSource::WorktreeUnstaged);
    let is_staged = matches!(source, DiffSource::WorktreeStaged);

    div()
        .id(("diff-hunk-row", row_ix))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(DIFF_ROW_HEIGHT))
        .px_3()
        .bg(theme.accent_soft)
        .border_y_1()
        .border_color(theme.border_subtle)
        .text_xs()
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(theme.text_secondary)
                .child(header),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .when(is_unstaged, |el| {
                    el.child(
                        div()
                            .id(("discard-hunk-btn", hunk_index))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_color(theme.git_deleted)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                this.discard_hunk(hunk_index, cx);
                            }))
                            .child("↺ Discard Hunk"),
                    )
                    .child(
                        div()
                            .id(("stage-hunk-btn", hunk_index))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_color(theme.git_added)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                this.stage_hunk(hunk_index, cx);
                            }))
                            .child("+ Stage Hunk"),
                    )
                })
                .when(is_staged, |el| {
                    el.child(
                        div()
                            .id(("unstage-hunk-btn", hunk_index))
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                this.unstage_hunk(hunk_index, cx);
                            }))
                            .child("− Unstage Hunk"),
                    )
                }),
        )
}

fn render_sbs_half(cell: Option<&SideBySideCell>, theme: GpuiTheme) -> impl IntoElement {
    let Some(cell) = cell else {
        return div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .h_full()
            .px_2()
            .bg(theme.bg_sidebar);
    };

    let (bg, marker, color) = match cell.kind {
        DiffLineKind::Addition => (theme.bg_elevated, "+", theme.git_added),
        DiffLineKind::Deletion => (theme.bg_elevated, "-", theme.git_deleted),
        DiffLineKind::Context | DiffLineKind::HunkHeader => (theme.bg_canvas, " ", theme.text_primary),
    };
    let lineno_text = cell.lineno.map(|n| n.to_string()).unwrap_or_default();

    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .h_full()
        .px_2()
        .gap_1p5()
        .bg(bg)
        .overflow_hidden()
        .whitespace_nowrap()
        .child(
            div()
                .w(px(34.0))
                .text_color(theme.text_muted)
                .child(lineno_text),
        )
        .child(div().w(px(10.0)).text_color(color).child(marker))
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .text_color(color)
                .child(cell.content.clone()),
        )
}

/// Renders the virtualized Diff Viewer (`Inline` or `Side-by-Side`) with per-hunk staging controls.
pub fn render_diff_viewport(
    diff: &FileDiff,
    source: &DiffSource,
    mode: DiffViewMode,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let file_path = diff.path.clone();
    let path_label = diff.path.display().to_string();
    let (additions, deletions) = diff_line_stats(diff);
    let is_binary = diff.is_binary;
    let is_inline = mode == DiffViewMode::Inline;

    let (source_badge, source_color) = match source {
        DiffSource::WorktreeStaged => ("Staged".to_string(), theme.git_added),
        DiffSource::WorktreeUnstaged => ("Unstaged".to_string(), theme.git_modified),
        DiffSource::Commit(oid) => (format!("Commit {}", oid.short()), theme.accent_primary),
    };

    let is_worktree = matches!(
        source,
        DiffSource::WorktreeStaged | DiffSource::WorktreeUnstaged
    );
    let is_staged = matches!(source, DiffSource::WorktreeStaged);
    let action_path = file_path.clone();

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(36.0))
        .px_3()
        .bg(theme.bg_panel)
        .border_b_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .overflow_hidden()
                .child(
                    div()
                        .id("diff-back-to-graph-btn")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _win, cx| {
                            this.clear_diff(cx);
                        }))
                        .child("← Graph"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_primary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(path_label),
                )
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .text_xs()
                        .text_color(source_color)
                        .child(source_badge),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id("diff-mode-inline-btn")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(if is_inline {
                                    theme.accent_soft
                                } else {
                                    theme.bg_elevated
                                })
                                .text_color(if is_inline {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.set_diff_view_mode(DiffViewMode::Inline, cx);
                                }))
                                .child("Inline"),
                        )
                        .child(
                            div()
                                .id("diff-mode-sbs-btn")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(if !is_inline {
                                    theme.accent_soft
                                } else {
                                    theme.bg_elevated
                                })
                                .text_color(if !is_inline {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.set_diff_view_mode(DiffViewMode::SideBySide, cx);
                                }))
                                .child("Side-by-Side"),
                        ),
                )
                .child(
                    div()
                        .text_color(theme.git_added)
                        .child(format!("+{additions}")),
                )
                .child(
                    div()
                        .text_color(theme.git_deleted)
                        .child(format!("-{deletions}")),
                )
                .when(is_worktree, |el| {
                    el.child(
                        div()
                            .id("diff-toggle-stage-btn")
                            .px_2p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.accent_primary)
                            .text_color(theme.accent_text_on_solid)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                if is_staged {
                                    this.unstage_file(action_path.clone(), cx);
                                } else {
                                    this.stage_file(action_path.clone(), cx);
                                }
                            }))
                            .child(if is_staged { "Unstage File" } else { "Stage File" }),
                    )
                }),
        );

    let source_owned = source.clone();
    let body = if is_binary {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(theme.text_muted)
            .child("Binary file or oversized preview — diff unavailable.")
            .into_any_element()
    } else if diff.hunks.is_empty() {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(theme.text_muted)
            .child("No textual diff lines for this file.")
            .into_any_element()
    } else if is_inline {
        let rows = build_inline_rows(diff);
        let total = rows.len();
        uniform_list(
            "inline-diff-list",
            total,
            cx.processor(move |_this, range: std::ops::Range<usize>, _window, cx| {
                let mut items = Vec::with_capacity(range.len());
                for ix in range {
                    let Some(row) = rows.get(ix) else {
                        continue;
                    };
                    match row {
                        InlineDiffRow::HunkHeader { hunk_index, header } => {
                            items.push(
                                render_hunk_header_row(
                                    ix,
                                    *hunk_index,
                                    header.clone(),
                                    &source_owned,
                                    theme,
                                    cx,
                                )
                                .into_any_element(),
                            );
                        }
                        InlineDiffRow::Line(line) => {
                            let (bg, marker, color) = match line.kind {
                                DiffLineKind::Addition => (theme.bg_elevated, "+", theme.git_added),
                                DiffLineKind::Deletion => {
                                    (theme.bg_elevated, "-", theme.git_deleted)
                                }
                                DiffLineKind::Context | DiffLineKind::HunkHeader => {
                                    (theme.bg_canvas, " ", theme.text_primary)
                                }
                            };
                            let old_num = line
                                .old_lineno
                                .map(|n| n.to_string())
                                .unwrap_or_default();
                            let new_num = line
                                .new_lineno
                                .map(|n| n.to_string())
                                .unwrap_or_default();

                            items.push(
                                div()
                                    .id(("diff-row", ix))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .h(px(DIFF_ROW_HEIGHT))
                                    .px_2()
                                    .gap_2()
                                    .bg(bg)
                                    .text_xs()
                                    .whitespace_nowrap()
                                    .child(
                                        div()
                                            .w(px(38.0))
                                            .text_color(theme.text_muted)
                                            .child(old_num),
                                    )
                                    .child(
                                        div()
                                            .w(px(38.0))
                                            .text_color(theme.text_muted)
                                            .child(new_num),
                                    )
                                    .child(div().w(px(12.0)).text_color(color).child(marker))
                                    .child(
                                        div()
                                            .flex_1()
                                            .overflow_hidden()
                                            .text_color(color)
                                            .child(line.content.clone()),
                                    )
                                    .into_any_element(),
                            );
                        }
                    }
                }
                items
            }),
        )
        .flex_1()
        .size_full()
        .into_any_element()
    } else {
        let rows = build_side_by_side_rows(diff);
        let total = rows.len();
        uniform_list(
            "sbs-diff-list",
            total,
            cx.processor(move |_this, range: std::ops::Range<usize>, _window, cx| {
                let mut items = Vec::with_capacity(range.len());
                for ix in range {
                    let Some(row) = rows.get(ix) else {
                        continue;
                    };
                    match row {
                        SideBySideRow::HunkHeader { hunk_index, header } => {
                            items.push(
                                render_hunk_header_row(
                                    ix,
                                    *hunk_index,
                                    header.clone(),
                                    &source_owned,
                                    theme,
                                    cx,
                                )
                                .into_any_element(),
                            );
                        }
                        SideBySideRow::Pair { left, right } => {
                            items.push(
                                div()
                                    .id(("sbs-row", ix))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .h(px(DIFF_ROW_HEIGHT))
                                    .text_xs()
                                    .child(render_sbs_half(left.as_ref(), theme))
                                    .child(div().w(px(1.0)).h_full().bg(theme.border_subtle))
                                    .child(render_sbs_half(right.as_ref(), theme))
                                    .into_any_element(),
                            );
                        }
                    }
                }
                items
            }),
        )
        .flex_1()
        .size_full()
        .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .overflow_hidden()
        .bg(theme.bg_canvas)
        .child(header)
        .child(body)
}
