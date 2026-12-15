use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px, uniform_list,
};
use nigito_core::{DiffLine, DiffLineKind, FileDiff};

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

const DIFF_ROW_HEIGHT: f32 = 22.0;

#[derive(Clone)]
enum FlatDiffRow {
    HunkHeader(String),
    Line(DiffLine),
}

fn flatten_diff(diff: &FileDiff) -> (Vec<FlatDiffRow>, usize, usize) {
    let mut rows = Vec::new();
    let mut additions = 0usize;
    let mut deletions = 0usize;

    for hunk in &diff.hunks {
        rows.push(FlatDiffRow::HunkHeader(hunk.header.clone()));
        for line in &hunk.lines {
            match line.kind {
                DiffLineKind::Addition => additions += 1,
                DiffLineKind::Deletion => deletions += 1,
                _ => {}
            }
            rows.push(FlatDiffRow::Line(line.clone()));
        }
    }

    (rows, additions, deletions)
}

/// Renders the virtualized Inline Diff Viewer in the center pane when a file is selected.
pub fn render_diff_viewport(
    diff: &FileDiff,
    staged: bool,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let file_path = diff.path.clone();
    let path_label = diff.path.display().to_string();
    let (rows, additions, deletions) = flatten_diff(diff);
    let total_rows = rows.len();
    let is_binary = diff.is_binary;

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
                        .child(path_label),
                )
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .text_xs()
                        .text_color(if staged {
                            theme.git_added
                        } else {
                            theme.git_modified
                        })
                        .child(if staged { "Staged" } else { "Unstaged" }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .text_xs()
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
                .child(
                    div()
                        .id("diff-toggle-stage-btn")
                        .px_2p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.accent_primary)
                        .text_color(theme.accent_text_on_solid)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                            if staged {
                                this.unstage_file(action_path.clone(), cx);
                            } else {
                                this.stage_file(action_path.clone(), cx);
                            }
                        }))
                        .child(if staged { "Unstage File" } else { "Stage File" }),
                ),
        );

    let body = if is_binary {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(theme.text_muted)
            .child("Binary file or oversized preview — inline diff unavailable.")
            .into_any_element()
    } else if total_rows == 0 {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(theme.text_muted)
            .child("No textual diff lines for this file.")
            .into_any_element()
    } else {
        uniform_list(
            "inline-diff-list",
            total_rows,
            move |range: std::ops::Range<usize>, _window, _cx| {
                let mut items = Vec::with_capacity(range.len());
                for ix in range {
                    let Some(row) = rows.get(ix) else {
                        continue;
                    };
                    match row {
                        FlatDiffRow::HunkHeader(hdr) => {
                            items.push(
                                div()
                                    .id(("diff-row", ix))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .h(px(DIFF_ROW_HEIGHT))
                                    .px_3()
                                    .bg(theme.accent_soft)
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .whitespace_nowrap()
                                    .child(hdr.clone()),
                            );
                        }
                        FlatDiffRow::Line(line) => {
                            let (bg, marker, marker_color, text_color) = match line.kind {
                                DiffLineKind::Addition => {
                                    (theme.bg_elevated, "+", theme.git_added, theme.git_added)
                                }
                                DiffLineKind::Deletion => {
                                    (theme.bg_elevated, "-", theme.git_deleted, theme.git_deleted)
                                }
                                DiffLineKind::Context | DiffLineKind::HunkHeader => {
                                    (theme.bg_canvas, " ", theme.text_muted, theme.text_primary)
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
                                    .child(
                                        div()
                                            .w(px(12.0))
                                            .text_color(marker_color)
                                            .child(marker),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .overflow_hidden()
                                            .text_color(text_color)
                                            .child(line.content.clone()),
                                    ),
                            );
                        }
                    }
                }
                items
            },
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
