use std::path::PathBuf;

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use nigito_core::{
    ChangedFile, DiffSource, FileChangeStatus, FileListViewMode, PullRequestMergeMethod,
    PullRequestState,
};
use nigito_session::{FileTreeRow, TabSession, build_file_tree_rows};

use crate::shell::NiGiToShell;
use crate::text_input::{render_multiline_text, render_single_line_text};
use crate::theme::GpuiTheme;

fn status_badge(status: FileChangeStatus, theme: GpuiTheme) -> (&'static str, gpui::Rgba) {
    match status {
        FileChangeStatus::Added => ("A", theme.git_added),
        FileChangeStatus::Untracked => ("?", theme.git_added),
        FileChangeStatus::Modified => ("M", theme.git_modified),
        FileChangeStatus::Deleted => ("D", theme.git_deleted),
        FileChangeStatus::Renamed => ("R", theme.accent_primary),
        FileChangeStatus::Conflicted => ("!", theme.git_deleted),
    }
}

fn render_file_row(
    id_prefix: &'static str,
    idx: usize,
    file: &ChangedFile,
    label: String,
    indent_px: f32,
    staged: bool,
    is_selected: bool,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let (badge_text, badge_color) = status_badge(file.status, theme);
    let is_conflicted = !staged && file.status == FileChangeStatus::Conflicted;
    let diff_path: PathBuf = file.path.clone();
    let resolve_path: PathBuf = file.path.clone();
    let stage_path: PathBuf = file.path.clone();
    let discard_path: PathBuf = file.path.clone();

    div()
        .id((id_prefix, idx))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .pl(px(8.0 + indent_px))
        .pr_2()
        .py_1()
        .rounded_sm()
        .bg(if is_selected {
            theme.bg_active
        } else {
            theme.bg_panel
        })
        .hover(move |s| s.bg(theme.bg_hover))
        .text_xs()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _ev, _win, cx| {
            this.select_diff_file(diff_path.clone(), staged, cx);
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(div().w(px(14.0)).text_color(badge_color).child(badge_text))
                .child(div().text_color(theme.text_primary).child(label)),
        )
        .child(if is_conflicted {
            div()
                .id(("resolve-conflict-file-btn", idx))
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .bg(theme.bg_elevated)
                .border_1()
                .border_color(theme.git_warning)
                .text_color(theme.git_warning)
                .hover(move |s| s.bg(theme.bg_hover))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev, _win, cx| {
                    cx.stop_propagation();
                    this.select_diff_file(resolve_path.clone(), false, cx);
                }))
                .child("Resolve")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .when(!staged, |el| {
                    el.child(
                        div()
                            .id(("discard-file-btn", idx))
                            .px_1()
                            .rounded_sm()
                            .text_color(theme.text_muted)
                            .hover(move |s| s.bg(theme.bg_elevated).text_color(theme.git_deleted))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                cx.stop_propagation();
                                this.discard_file(discard_path.clone(), cx);
                            }))
                            .child("↺"),
                    )
                })
                .child(
                    div()
                        .id((if staged { "unstage-file-btn" } else { "stage-file-btn" }, idx))
                        .px_1p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .text_color(theme.text_secondary)
                        .hover(move |s| s.bg(theme.accent_soft).text_color(theme.text_primary))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                            cx.stop_propagation();
                            if staged {
                                this.unstage_file(stage_path.clone(), cx);
                            } else {
                                this.stage_file(stage_path.clone(), cx);
                            }
                        }))
                        .child(if staged { "−" } else { "+" }),
                )
                .into_any_element()
        })
}

fn render_file_section(
    id_prefix: &'static str,
    files: &[ChangedFile],
    staged: bool,
    session: &TabSession,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let mut list = div().flex().flex_col().gap_0p5();

    if files.is_empty() {
        return list.child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.text_muted)
                .child(if staged {
                    "No staged files"
                } else {
                    "Working tree clean"
                }),
        );
    }

    match session.file_view_mode {
        FileListViewMode::Path => {
            for (idx, file) in files.iter().enumerate() {
                let expected_source = if staged {
                    DiffSource::WorktreeStaged
                } else {
                    DiffSource::WorktreeUnstaged
                };
                let is_selected = session
                    .selected_diff_target
                    .as_ref()
                    .is_some_and(|(p, s)| p == &file.path && *s == expected_source)
                    || (!staged
                        && session
                            .selected_conflict
                            .as_ref()
                            .is_some_and(|cf| cf.path == file.path));
                list = list.child(render_file_row(
                    id_prefix,
                    idx,
                    file,
                    file.path.display().to_string(),
                    0.0,
                    staged,
                    is_selected,
                    theme,
                    cx,
                ));
            }
        }
        FileListViewMode::Tree => {
            let tree_rows = build_file_tree_rows(files);
            let expected_source = if staged {
                DiffSource::WorktreeStaged
            } else {
                DiffSource::WorktreeUnstaged
            };
            for (idx, row) in tree_rows.into_iter().enumerate() {
                match row {
                    FileTreeRow::Folder { depth, name } => {
                        list = list.child(
                            div()
                                .pl(px(8.0 + (depth as f32) * 12.0))
                                .py_0p5()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(format!("▾ {name}/")),
                        );
                    }
                    FileTreeRow::File {
                        depth,
                        file_name,
                        entry,
                    } => {
                        let is_selected = session
                            .selected_diff_target
                            .as_ref()
                            .is_some_and(|(p, s)| p == &entry.path && *s == expected_source)
                            || (!staged
                                && session
                                    .selected_conflict
                                    .as_ref()
                                    .is_some_and(|cf| cf.path == entry.path));
                        list = list.child(render_file_row(
                            id_prefix,
                            idx,
                            &entry,
                            file_name,
                            (depth as f32) * 12.0,
                            staged,
                            is_selected,
                            theme,
                            cx,
                        ));
                    }
                }
            }
        }
    }

    list
}

/// Renders the right contextual Inspector:
/// - Historical Commit mode: full Commit Details (SHA, author, refs, parents, subject & body).
/// - `// WIP` mode: interactive Unstaged/Staged lists (`Path` | `Tree`), whole-file Stage/Unstage/Discard,
///   and Commit Composer with 72-char counter & `Amend`.
pub fn render_inspector_panel(
    shell: &NiGiToShell,
    session: &TabSession,
    panel_width: f32,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    if let Some(pr) = session.selected_pull_request() {
        let pr_number = pr.number;
        let pr_url = pr.html_url.clone();
        let (state_label, state_color) = if pr.is_draft {
            ("Draft", theme.text_muted)
        } else {
            match pr.state {
                PullRequestState::Open => ("Open", theme.git_added),
                PullRequestState::Merged => ("Merged", theme.accent_primary),
                PullRequestState::Closed => ("Closed", theme.git_deleted),
            }
        };
        let body_text = pr
            .body
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("No pull request description provided.")
            .to_string();

        return div()
            .flex()
            .flex_col()
            .w(px(panel_width))
            .flex_shrink_0()
            .h_full()
            .p_3()
            .gap_3()
            .bg(theme.bg_panel)
            .border_l_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pb_2()
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(format!("PULL REQUEST #{pr_number}")),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(theme.bg_elevated)
                                    .text_xs()
                                    .text_color(state_color)
                                    .child(state_label),
                            ),
                    )
                    .child(
                        div()
                            .id("pr-back-wip-btn")
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.select_wip(cx);
                            }))
                            .child("×"),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(pr.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2p5()
                    .rounded_md()
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.text_primary)
                            .child(format!("{} → {}", pr.head_branch, pr.base_branch)),
                    )
                    .child(
                        div()
                            .text_color(theme.text_muted)
                            .child(format!("Author: @{}", pr.author)),
                    ),
            )
            .child(
                div()
                    .id("pr-body-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_2p5()
                    .rounded_md()
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(body_text),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_1p5()
                            .child(
                                div()
                                    .id("pr-checkout-btn")
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_md()
                                    .bg(theme.accent_primary)
                                    .text_xs()
                                    .text_color(theme.accent_text_on_solid)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _ev, _win, cx| {
                                        this.trigger_checkout_pr(pr_number, cx);
                                    }))
                                    .child("Checkout PR Locally"),
                            )
                            .child(
                                div()
                                    .id("pr-copy-url-btn")
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_md()
                                    .bg(theme.bg_elevated)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .hover(move |s| s.bg(theme.bg_hover))
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _ev, _win, cx| {
                                        this.copy_text_to_clipboard(
                                            pr_url.clone(),
                                            "Copied Pull Request URL to clipboard",
                                            cx,
                                        );
                                    }))
                                    .child("Copy URL"),
                            ),
                    )
                    .when(pr.state == PullRequestState::Open && !pr.is_draft, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_1()
                                .child(
                                    div()
                                        .id("pr-merge-squash-btn")
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(theme.bg_elevated)
                                        .border_1()
                                        .border_color(theme.git_added)
                                        .hover(move |s| s.bg(theme.bg_hover))
                                        .text_xs()
                                        .text_color(theme.git_added)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                                            this.trigger_merge_pr(
                                                pr_number,
                                                PullRequestMergeMethod::Squash,
                                                cx,
                                            );
                                        }))
                                        .child("Squash"),
                                )
                                .child(
                                    div()
                                        .id("pr-merge-commit-btn")
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(theme.bg_elevated)
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                        .hover(move |s| s.bg(theme.bg_hover))
                                        .text_xs()
                                        .text_color(theme.text_primary)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                                            this.trigger_merge_pr(
                                                pr_number,
                                                PullRequestMergeMethod::Merge,
                                                cx,
                                            );
                                        }))
                                        .child("Merge"),
                                )
                                .child(
                                    div()
                                        .id("pr-merge-rebase-btn")
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(theme.bg_elevated)
                                        .border_1()
                                        .border_color(theme.border_subtle)
                                        .hover(move |s| s.bg(theme.bg_hover))
                                        .text_xs()
                                        .text_color(theme.text_primary)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                                            this.trigger_merge_pr(
                                                pr_number,
                                                PullRequestMergeMethod::Rebase,
                                                cx,
                                            );
                                        }))
                                        .child("Rebase"),
                                ),
                        )
                    }),
            )
            .into_any_element();
    }

    if let Some(commit) = session.selected_commit() {
        let refs_on_commit = session
            .refs_by_commit
            .get(&commit.oid)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let mut refs_row = div().flex().flex_row().flex_wrap().gap_1();
        for branch in refs_on_commit {
            refs_row = refs_row.child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(theme.accent_soft)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_primary)
                    .child(branch.name.clone()),
            );
        }

        let parents_label = if commit.parents.is_empty() {
            "Root commit (no parents)".to_string()
        } else {
            commit
                .parents
                .iter()
                .map(|p| p.short())
                .collect::<Vec<_>>()
                .join(", ")
        };

        return div()
            .flex()
            .flex_col()
            .w(px(panel_width))
            .flex_shrink_0()
            .h_full()
            .p_3()
            .gap_3()
            .bg(theme.bg_panel)
            .border_l_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pb_2()
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("COMMIT DETAILS"),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .text_xs()
                            .text_color(theme.text_primary)
                            .child(commit.oid.short().to_string()),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(commit.subject.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(
                        commit
                            .body_preview
                            .clone()
                            .unwrap_or_else(|| "No extended commit description.".to_string()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2p5()
                    .rounded_md()
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.text_muted)
                            .child(format!("Author: {} <{}>", commit.author.name, commit.author.email)),
                    )
                    .child(
                        div()
                            .text_color(theme.text_muted)
                            .child(format!("Parents: {parents_label}")),
                    )
                    .child(
                        div()
                            .text_color(theme.text_muted)
                            .child(format!("SHA: {}", commit.oid.as_str())),
                    ),
            )
            .child(refs_row)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_hidden()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border_subtle)
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(format!(
                                        "CHANGED FILES ({})",
                                        session.selected_commit_files.len()
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("commit-files-mode-path")
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(if session.file_view_mode == FileListViewMode::Path {
                                                theme.accent_soft
                                            } else {
                                                theme.bg_elevated
                                            })
                                            .text_xs()
                                            .text_color(if session.file_view_mode == FileListViewMode::Path {
                                                theme.text_primary
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                                this.set_file_view_mode(FileListViewMode::Path, cx);
                                            }))
                                            .child("Path"),
                                    )
                                    .child(
                                        div()
                                            .id("commit-files-mode-tree")
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(if session.file_view_mode == FileListViewMode::Tree {
                                                theme.accent_soft
                                            } else {
                                                theme.bg_elevated
                                            })
                                            .text_xs()
                                            .text_color(if session.file_view_mode == FileListViewMode::Tree {
                                                theme.text_primary
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                                this.set_file_view_mode(FileListViewMode::Tree, cx);
                                            }))
                                            .child("Tree"),
                                    ),
                            ),
                    )
                    .child({
                        let mut file_list = div()
                            .id("commit-changed-files-scroll")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap_0p5()
                            .overflow_y_scroll();

                        if session.selected_commit_files.is_empty() {
                            file_list = file_list.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child("No file changes in this commit."),
                            );
                        } else if session.file_view_mode == FileListViewMode::Tree {
                            let tree_rows = build_file_tree_rows(&session.selected_commit_files);
                            for (idx, row) in tree_rows.into_iter().enumerate() {
                                match row {
                                    FileTreeRow::Folder { depth, name } => {
                                        file_list = file_list.child(
                                            div()
                                                .pl(px(8.0 + (depth as f32) * 12.0))
                                                .py_0p5()
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .child(format!("▾ {name}/")),
                                        );
                                    }
                                    FileTreeRow::File {
                                        depth,
                                        file_name,
                                        entry,
                                    } => {
                                        let (badge, color) = status_badge(entry.status, theme);
                                        let path = entry.path.clone();
                                        let is_active = session
                                            .selected_diff_target
                                            .as_ref()
                                            .is_some_and(|(p, s)| {
                                                p == &entry.path && matches!(s, DiffSource::Commit(_))
                                            });
                                        file_list = file_list.child(
                                            div()
                                                .id(("commit-file-tree-row", idx))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1p5()
                                                .pl(px(8.0 + (depth as f32) * 12.0))
                                                .pr_2()
                                                .py_1()
                                                .rounded_sm()
                                                .bg(if is_active {
                                                    theme.bg_active
                                                } else {
                                                    theme.bg_panel
                                                })
                                                .hover(move |s| s.bg(theme.bg_hover))
                                                .text_xs()
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                    this.select_commit_diff_file(path.clone(), cx);
                                                }))
                                                .child(div().w(px(14.0)).text_color(color).child(badge))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_color(theme.text_primary)
                                                        .child(file_name),
                                                ),
                                        );
                                    }
                                }
                            }
                        } else {
                            for (idx, file) in session.selected_commit_files.iter().enumerate() {
                                let (badge, color) = status_badge(file.status, theme);
                                let path = file.path.clone();
                                let is_active = session
                                    .selected_diff_target
                                    .as_ref()
                                    .is_some_and(|(p, s)| {
                                        p == &file.path && matches!(s, DiffSource::Commit(_))
                                    });

                                file_list = file_list.child(
                                    div()
                                        .id(("commit-file-row", idx))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .px_2()
                                        .py_1()
                                        .rounded_sm()
                                        .bg(if is_active {
                                            theme.bg_active
                                        } else {
                                            theme.bg_panel
                                        })
                                        .hover(move |s| s.bg(theme.bg_hover))
                                        .text_xs()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                                            this.select_commit_diff_file(path.clone(), cx);
                                        }))
                                        .child(div().w(px(14.0)).text_color(color).child(badge))
                                        .child(
                                            div()
                                                .flex_1()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_color(theme.text_primary)
                                                .child(file.path.display().to_string()),
                                        ),
                                );
                            }
                        }

                        file_list
                    }),
            )
            .into_any_element();
    }

    // // WIP Staging & Commit Composer mode
    let unstaged_count = session.worktree_status.unstaged.len();
    let staged_count = session.worktree_status.staged.len();
    let total_changes = session.worktree_status.total_changes();
    let is_path_mode = session.file_view_mode == FileListViewMode::Path;

    let summary_len = session.commit_summary.chars().count();
    let counter_color = if summary_len > 72 {
        theme.git_deleted
    } else if summary_len > 50 {
        theme.git_modified
    } else {
        theme.text_muted
    };

    let can_commit =
        !session.commit_summary.trim().is_empty() && (staged_count > 0 || session.commit_amend);
    let commit_cta_label = if session.commit_amend {
        "Amend Previous Commit".to_string()
    } else if staged_count == 0 {
        "Stage Changes to Commit".to_string()
    } else {
        format!("Commit {staged_count} Staged File(s)")
    };

    let summary_focus = shell.summary_focus_handle();
    let desc_focus = shell.description_focus_handle();
    let summary_focused = shell.is_field_focused("commit_summary");
    let desc_focused = shell.is_field_focused("commit_description");
    let (summary_cursor, summary_sel) =
        shell.text_cursor_state("commit_summary", &session.commit_summary);
    let (desc_cursor, desc_sel) =
        shell.text_cursor_state("commit_description", &session.commit_description);

    div()
        .flex()
        .flex_col()
        .justify_between()
        .w(px(panel_width))
        .flex_shrink_0()
        .h_full()
        .bg(theme.bg_panel)
        .border_l_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .overflow_hidden()
                .child(
                    // Header: count + Path | Tree toggle
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(theme.border_subtle)
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_primary)
                                .child(format!("{total_changes} changes")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .id("view-mode-path-btn")
                                        .px_2()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(if is_path_mode {
                                            theme.accent_soft
                                        } else {
                                            theme.bg_elevated
                                        })
                                        .text_xs()
                                        .text_color(if is_path_mode {
                                            theme.text_primary
                                        } else {
                                            theme.text_muted
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _ev, _win, cx| {
                                            this.set_file_view_mode(FileListViewMode::Path, cx);
                                        }))
                                        .child("Path"),
                                )
                                .child(
                                    div()
                                        .id("view-mode-tree-btn")
                                        .px_2()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(if !is_path_mode {
                                            theme.accent_soft
                                        } else {
                                            theme.bg_elevated
                                        })
                                        .text_xs()
                                        .text_color(if !is_path_mode {
                                            theme.text_primary
                                        } else {
                                            theme.text_muted
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _ev, _win, cx| {
                                            this.set_file_view_mode(FileListViewMode::Tree, cx);
                                        }))
                                        .child("Tree"),
                                ),
                        ),
                )
                .child(
                    // Scrollable Unstaged & Staged sections
                    div()
                        .id("staging-files-scroll")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .p_2p5()
                        .gap_3()
                        .overflow_y_scroll()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .px_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .child(format!("UNSTAGED FILES ({unstaged_count})")),
                                        )
                                        .when(unstaged_count > 0, |el| {
                                            el.child(
                                                div()
                                                    .id("stage-all-btn")
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(theme.bg_elevated)
                                                    .hover(move |s| s.bg(theme.bg_hover))
                                                    .text_xs()
                                                    .text_color(theme.git_added)
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _ev, _win, cx| {
                                                        this.stage_all(cx);
                                                    }))
                                                    .child("Stage All"),
                                            )
                                        }),
                                )
                                .child(render_file_section(
                                    "unstaged-row",
                                    &session.worktree_status.unstaged,
                                    false,
                                    session,
                                    theme,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .px_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .child(format!("STAGED FILES ({staged_count})")),
                                        )
                                        .when(staged_count > 0, |el| {
                                            el.child(
                                                div()
                                                    .id("unstage-all-btn")
                                                    .px_2()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(theme.bg_elevated)
                                                    .hover(move |s| s.bg(theme.bg_hover))
                                                    .text_xs()
                                                    .text_color(theme.text_secondary)
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _ev, _win, cx| {
                                                        this.unstage_all(cx);
                                                    }))
                                                    .child("Unstage All"),
                                            )
                                        }),
                                )
                                .child(render_file_section(
                                    "staged-row",
                                    &session.worktree_status.staged,
                                    true,
                                    session,
                                    theme,
                                    cx,
                                )),
                        ),
                ),
        )
        .child(
            // Commit Composer
            div()
                .flex()
                .flex_col()
                .p_3()
                .gap_2()
                .border_t_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .id("commit-amend-toggle")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _win, cx| {
                            this.toggle_commit_amend(cx);
                        }))
                        .child(if session.commit_amend { "[x]" } else { "[ ]" })
                        .child("Amend previous commit"),
                )
                .child(
                    div()
                        .id("commit-summary-input")
                        .track_focus(&summary_focus)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .bg(theme.bg_canvas)
                        .border_1()
                        .border_color(if summary_focused {
                            theme.accent_primary
                        } else {
                            theme.border_subtle
                        })
                        .text_xs()
                        .cursor_text()
                        .on_click(cx.listener(|this, _ev, window, cx| {
                            this.focus_commit_summary(window, cx);
                        }))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _win, cx| {
                            this.handle_commit_summary_key(event, cx);
                        }))
                        .child(div().flex_1().overflow_hidden().child(
                            render_single_line_text(
                                &session.commit_summary,
                                false,
                                "Commit summary (click & type)",
                                summary_cursor,
                                summary_focused,
                                summary_sel,
                                theme,
                            ),
                        ))
                        .child(
                            div()
                                .pl_2()
                                .text_color(counter_color)
                                .child(format!("{summary_len}/72")),
                        ),
                )
                .child(
                    div()
                        .id("commit-description-input")
                        .track_focus(&desc_focus)
                        .min_h(px(54.0))
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .bg(theme.bg_canvas)
                        .border_1()
                        .border_color(if desc_focused {
                            theme.accent_primary
                        } else {
                            theme.border_subtle
                        })
                        .text_xs()
                        .cursor_text()
                        .on_click(cx.listener(|this, _ev, window, cx| {
                            this.focus_commit_description(window, cx);
                        }))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _win, cx| {
                            this.handle_commit_description_key(event, cx);
                        }))
                        .child(render_multiline_text(
                            &session.commit_description,
                            "Description (optional)",
                            desc_cursor,
                            desc_focused,
                            desc_sel,
                            theme,
                        )),
                )
                .child(
                    div()
                        .id("commit-submit-btn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .px_3()
                        .py_1p5()
                        .rounded_md()
                        .bg(if can_commit {
                            theme.accent_primary
                        } else {
                            theme.bg_elevated
                        })
                        .text_xs()
                        .text_color(if can_commit {
                            theme.accent_text_on_solid
                        } else {
                            theme.text_muted
                        })
                        .when(can_commit, |el| {
                            el.cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.submit_commit(cx);
                                }))
                        })
                        .child(commit_cta_label),
                ),
        )
        .into_any_element()
}
