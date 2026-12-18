use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, ClickEvent, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement, StatefulInteractiveElement, Styled, div, px,
};
use nigito_core::RefScope;
use nigito_session::{BranchTreeRow, TabSession, build_branch_tree_rows};

use crate::context_menu::DraggedBranch;
use crate::shell::NiGiToShell;
use crate::text_input::render_single_line_text;
use crate::theme::GpuiTheme;

/// Renders the left Refs navigation sidebar with live filter, collapsible
/// `LOCAL` (with quick checkout `↵`), `REMOTE`, `TAGS`, and `STASHES` (with `Pop` / `×`).
pub fn render_refs_sidebar(
    shell: &NiGiToShell,
    session: &TabSession,
    panel_width: f32,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let local_total = session.count_refs(RefScope::Local);
    let remote_total = session.count_refs(RefScope::Remote);
    let tags_total = session.count_refs(RefScope::Tag);
    let stashes_total = session.stashes.len();
    let prs_total = session.pull_requests.len();
    let hosted_repo = session.hosted_repo();
    let pr_section_title = hosted_repo
        .as_ref()
        .map(|h| h.provider.pr_plural_label())
        .unwrap_or("PULL REQUESTS");

    let local_refs = session.filtered_refs(RefScope::Local);
    let remote_refs = session.filtered_refs(RefScope::Remote);
    let tag_refs = session.filtered_refs(RefScope::Tag);

    let filter_text = session.refs_filter.clone();
    let filter_is_empty = filter_text.is_empty();
    let filter_focus = shell.filter_focus_handle();
    let filter_focused = shell.is_field_focused("refs_filter");
    let (filter_cursor, filter_sel) = shell.text_cursor_state("refs_filter", &filter_text);

    let mut sections = div()
        .id("refs-sidebar-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .gap_3()
        .overflow_y_scroll();

    // LOCAL section
    let mut local_block = div().flex().flex_col().gap_0p5().child(
        div()
            .id("toggle-local-refs")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .hover(move |s| s.bg(theme.bg_hover))
            .cursor_pointer()
            .on_click(cx.listener(|this, _ev, _win, cx| {
                this.toggle_refs_section(RefScope::Local, cx);
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(format!(
                        "{} LOCAL",
                        if session.local_expanded { "▾" } else { "▸" }
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(local_total.to_string()),
            ),
    );

    if session.local_expanded {
        if local_refs.is_empty() {
            local_block = local_block.child(
                div()
                    .px_3()
                    .py_0p5()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("No local branches"),
            );
        } else {
            let tree_rows = build_branch_tree_rows(
                "local",
                &local_refs,
                &session.collapsed_branch_folders,
            );
            for (idx, row) in tree_rows.into_iter().enumerate() {
                match row {
                    BranchTreeRow::Folder {
                        depth,
                        folder_key,
                        name,
                        branch_count,
                        expanded,
                    } => {
                        let key_for_click = folder_key;
                        local_block = local_block.child(
                            div()
                                .id(("local-folder", idx))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .pl(px(8.0 + (depth as f32) * 14.0))
                                .pr_2()
                                .py_1()
                                .rounded_sm()
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.toggle_branch_folder(key_for_click.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_color(theme.text_secondary)
                                        .child(format!(
                                            "{} 📁 {name}",
                                            if expanded { "▾" } else { "▸" }
                                        )),
                                )
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child(branch_count.to_string()),
                                ),
                        );
                    }
                    BranchTreeRow::Branch {
                        depth,
                        leaf_name,
                        branch,
                    } => {
                        let target = branch.target.clone();
                        let ctx_target = branch.target.clone();
                        let ctx_name = branch.name.clone();
                        let checkout_name = branch.name.clone();
                        let dbl_checkout_name = branch.name.clone();
                        let is_head = branch.is_head;
                        let ahead = branch.ahead;
                        let behind = branch.behind;
                        let label = if is_head {
                            format!("● {leaf_name}")
                        } else {
                            format!("⑂ {leaf_name}")
                        };

                        let drag_payload = DraggedBranch {
                            branch_name: branch.name.clone(),
                            accent: theme.accent_primary,
                            bg: theme.bg_sidebar,
                            text: theme.text_primary,
                        };

                        local_block = local_block.child(
                            div()
                                .id(("local-ref", idx))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .pl(px(8.0 + (depth as f32) * 14.0))
                                .pr_2()
                                .py_1()
                                .rounded_sm()
                                .bg(if is_head {
                                    theme.accent_soft
                                } else {
                                    theme.bg_sidebar
                                })
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .cursor_pointer()
                                .on_drag(drag_payload, |info, _pos, _win, cx| {
                                    cx.new(|_| info.clone())
                                })
                                .on_click(cx.listener(move |this, ev: &ClickEvent, _win, cx| {
                                    if ev.click_count() >= 2 {
                                        if !is_head {
                                            this.checkout_branch(&dbl_checkout_name, cx);
                                        }
                                    } else {
                                        this.jump_to_commit(&target, cx);
                                    }
                                }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, event: &MouseDownEvent, _win, cx| {
                                        this.open_branch_context_menu(
                                            ctx_name.clone(),
                                            RefScope::Local,
                                            is_head,
                                            ctx_target.clone(),
                                            event.position,
                                            cx,
                                        );
                                    }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_color(if is_head {
                                            theme.text_primary
                                        } else {
                                            theme.text_secondary
                                        })
                                        .child(label),
                                )
                                .when(behind > 0 || ahead > 0, |el| {
                                    el.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_0p5()
                                            .flex_shrink_0()
                                            .when(behind > 0, |row| {
                                                row.child(
                                                    div()
                                                        .px_1()
                                                        .rounded_sm()
                                                        .bg(theme.bg_elevated)
                                                        .text_color(theme.git_warning)
                                                        .child(format!("↓{behind}")),
                                                )
                                            })
                                            .when(ahead > 0, |row| {
                                                row.child(
                                                    div()
                                                        .px_1()
                                                        .rounded_sm()
                                                        .bg(theme.bg_elevated)
                                                        .text_color(theme.git_added)
                                                        .child(format!("↑{ahead}")),
                                                )
                                            }),
                                    )
                                })
                                .when(!is_head, |el| {
                                    el.child(
                                        div()
                                            .id(("checkout-local-ref", idx))
                                            .flex_shrink_0()
                                            .px_1()
                                            .rounded_sm()
                                            .text_color(theme.text_muted)
                                            .hover(move |s| {
                                                s.bg(theme.bg_elevated)
                                                    .text_color(theme.text_primary)
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                cx.stop_propagation();
                                                this.checkout_branch(&checkout_name, cx);
                                            }))
                                            .child("↵"),
                                    )
                                }),
                        );
                    }
                }
            }
        }
    }
    sections = sections.child(local_block);

    // REMOTE section
    let mut remote_block = div().flex().flex_col().gap_0p5().child(
        div()
            .id("toggle-remote-refs")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .hover(move |s| s.bg(theme.bg_hover))
            .cursor_pointer()
            .on_click(cx.listener(|this, _ev, _win, cx| {
                this.toggle_refs_section(RefScope::Remote, cx);
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(if session.tab.has_remote_warning {
                        theme.git_warning
                    } else {
                        theme.text_muted
                    })
                    .child(format!(
                        "{} REMOTE",
                        if session.remote_expanded { "▾" } else { "▸" }
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(remote_total.to_string()),
            ),
    );

    if session.remote_expanded {
        if remote_refs.is_empty() {
            remote_block = remote_block.child(
                div()
                    .px_3()
                    .py_0p5()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("No remote branches"),
            );
        } else {
            let tree_rows = build_branch_tree_rows(
                "remote",
                &remote_refs,
                &session.collapsed_branch_folders,
            );
            for (idx, row) in tree_rows.into_iter().enumerate() {
                match row {
                    BranchTreeRow::Folder {
                        depth,
                        folder_key,
                        name,
                        branch_count,
                        expanded,
                    } => {
                        let key_for_click = folder_key;
                        let icon = if depth == 0 { "☁" } else { "📁" };
                        remote_block = remote_block.child(
                            div()
                                .id(("remote-folder", idx))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .pl(px(8.0 + (depth as f32) * 14.0))
                                .pr_2()
                                .py_1()
                                .rounded_sm()
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.toggle_branch_folder(key_for_click.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_color(theme.text_secondary)
                                        .child(format!(
                                            "{} {icon} {name}",
                                            if expanded { "▾" } else { "▸" }
                                        )),
                                )
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child(branch_count.to_string()),
                                ),
                        );
                    }
                    BranchTreeRow::Branch {
                        depth,
                        leaf_name,
                        branch,
                    } => {
                        let target = branch.target.clone();
                        let ctx_target = branch.target.clone();
                        let ctx_name = branch.name.clone();
                        let dbl_remote_name = branch.name.clone();
                        let drag_payload = DraggedBranch {
                            branch_name: branch.name.clone(),
                            accent: theme.border_strong,
                            bg: theme.bg_sidebar,
                            text: theme.text_primary,
                        };
                        remote_block = remote_block.child(
                            div()
                                .id(("remote-ref", idx))
                                .pl(px(8.0 + (depth as f32) * 14.0))
                                .pr_2()
                                .py_1()
                                .rounded_sm()
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .cursor_pointer()
                                .on_drag(drag_payload, |info, _pos, _win, cx| {
                                    cx.new(|_| info.clone())
                                })
                                .on_click(cx.listener(move |this, ev: &ClickEvent, _win, cx| {
                                    if ev.click_count() >= 2 {
                                        this.checkout_remote_branch(&dbl_remote_name, cx);
                                    } else {
                                        this.jump_to_commit(&target, cx);
                                    }
                                }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, event: &MouseDownEvent, _win, cx| {
                                        this.open_branch_context_menu(
                                            ctx_name.clone(),
                                            RefScope::Remote,
                                            false,
                                            ctx_target.clone(),
                                            event.position,
                                            cx,
                                        );
                                    }),
                                )
                                .child(format!("⑂ {leaf_name}")),
                        );
                    }
                }
            }
        }
    }
    sections = sections.child(remote_block);

    // TAGS section
    if tags_total > 0 {
        let mut tags_block = div().flex().flex_col().gap_0p5().child(
            div()
                .id("toggle-tag-refs")
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_1p5()
                .py_1()
                .rounded_sm()
                .hover(move |s| s.bg(theme.bg_hover))
                .cursor_pointer()
                .on_click(cx.listener(|this, _ev, _win, cx| {
                    this.toggle_refs_section(RefScope::Tag, cx);
                }))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(format!(
                            "{} TAGS",
                            if session.tags_expanded { "▾" } else { "▸" }
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(tags_total.to_string()),
                ),
        );

        if session.tags_expanded {
            for (idx, tag) in tag_refs.into_iter().enumerate() {
                let target = tag.target.clone();
                tags_block = tags_block.child(
                    div()
                        .id(("tag-ref", idx))
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                            this.jump_to_commit(&target, cx);
                        }))
                        .child(format!("# {}", tag.name)),
                );
            }
        }
        sections = sections.child(tags_block);
    }

    // STASHES section
    let mut stash_block = div().flex().flex_col().gap_0p5().child(
        div()
            .id("toggle-stashes-section")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .hover(move |s| s.bg(theme.bg_hover))
            .cursor_pointer()
            .on_click(cx.listener(|this, _ev, _win, cx| {
                this.toggle_stashes_section(cx);
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(format!(
                        "{} STASHES",
                        if session.stashes_expanded { "▾" } else { "▸" }
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(stashes_total.to_string()),
            ),
    );

    if session.stashes_expanded {
        if session.stashes.is_empty() {
            stash_block = stash_block.child(
                div()
                    .px_3()
                    .py_0p5()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("No stashes"),
            );
        } else {
            for (ui_idx, entry) in session.stashes.iter().enumerate() {
                let stash_index = entry.index;
                stash_block = stash_block.child(
                    div()
                        .id(("stash-row", ui_idx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_xs()
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_color(theme.text_secondary)
                                .child(format!("@{{{stash_index}}} {}", entry.message)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_1()
                                .child(
                                    div()
                                        .id(("stash-pop-btn", ui_idx))
                                        .px_1()
                                        .rounded_sm()
                                        .bg(theme.bg_elevated)
                                        .text_color(theme.git_added)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                                            this.trigger_stash_pop(stash_index, cx);
                                        }))
                                        .child("Pop"),
                                )
                                .child(
                                    div()
                                        .id(("stash-drop-btn", ui_idx))
                                        .px_1()
                                        .rounded_sm()
                                        .text_color(theme.text_muted)
                                        .hover(move |s| s.text_color(theme.git_deleted))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                                            this.trigger_stash_drop(stash_index, cx);
                                        }))
                                        .child("×"),
                                ),
                        ),
                );
            }
        }
    }
    sections = sections.child(stash_block);

    // PULL REQUESTS section (GitHub HostingProviderPort)
    let mut pr_block = div().flex().flex_col().gap_0p5().child(
        div()
            .id("toggle-prs-section")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_1p5()
            .py_1()
            .rounded_sm()
            .hover(move |s| s.bg(theme.bg_hover))
            .cursor_pointer()
            .on_click(cx.listener(|this, _ev, _win, cx| {
                this.toggle_prs_section(cx);
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(format!(
                        "{} {pr_section_title} ({prs_total})",
                        if session.prs_expanded { "▾" } else { "▸" }
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("refresh-prs-btn")
                            .px_1()
                            .rounded_sm()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .hover(move |s| s.bg(theme.bg_elevated).text_color(theme.text_primary))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                cx.stop_propagation();
                                this.trigger_refresh_pull_requests(cx);
                            }))
                            .child("↻"),
                    )
                    .child(
                        div()
                            .id("create-pr-btn")
                            .px_1()
                            .rounded_sm()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .hover(move |s| s.bg(theme.bg_elevated).text_color(theme.text_primary))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, window, cx| {
                                cx.stop_propagation();
                                this.open_create_pr_modal(window, cx);
                            }))
                            .child("+"),
                    ),
            ),
    );

    if session.prs_expanded {
        if hosted_repo.is_none() {
            pr_block = pr_block.child(
                div()
                    .px_3()
                    .py_0p5()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("No GitHub / GitLab / Azure DevOps remote"),
            );
        } else if session.pull_requests.is_empty() {
            pr_block = pr_block.child(
                div()
                    .px_3()
                    .py_0p5()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("Click ↻ to load open PRs"),
            );
        } else {
            let query = session.refs_filter.trim().to_ascii_lowercase();
            for (ui_idx, pr) in session
                .pull_requests
                .iter()
                .filter(|pr| {
                    query.is_empty()
                        || pr.title.to_ascii_lowercase().contains(&query)
                        || pr.head_branch.to_ascii_lowercase().contains(&query)
                        || pr.number.to_string().contains(&query)
                })
                .enumerate()
            {
                let pr_number = pr.number;
                let is_selected = session.selected_pr_number == Some(pr_number);
                let badge = if pr.is_draft { "DRAFT" } else { "OPEN" };
                let badge_color = if pr.is_draft {
                    theme.text_muted
                } else {
                    theme.git_added
                };
                pr_block = pr_block.child(
                    div()
                        .id(("pr-sidebar-row", ui_idx))
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(if is_selected {
                            theme.accent_soft
                        } else {
                            theme.bg_sidebar
                        })
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_xs()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                            this.select_pull_request(pr_number, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .text_color(badge_color)
                                        .child(format!("#{pr_number}")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_color(theme.text_primary)
                                        .child(pr.title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .text_color(theme.text_muted)
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(format!("{} → {}", pr.head_branch, pr.base_branch)),
                                )
                                .child(div().text_color(badge_color).child(badge)),
                        ),
                );
            }
        }
    }
    sections = sections.child(pr_block);

    div()
        .flex()
        .flex_col()
        .w(px(panel_width))
        .flex_shrink_0()
        .h_full()
        .p_2p5()
        .gap_2p5()
        .bg(theme.bg_sidebar)
        .border_r_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .id("refs-filter-box")
                .track_focus(&filter_focus)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(theme.bg_canvas)
                .border_1()
                .border_color(if filter_focused {
                    theme.accent_primary
                } else {
                    theme.border_subtle
                })
                .text_xs()
                .cursor_text()
                .on_click(cx.listener(|this, _ev, window, cx| {
                    this.focus_refs_filter(window, cx);
                }))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _win, cx| {
                    this.handle_refs_filter_key(event, cx);
                }))
                .child(div().flex_1().overflow_hidden().child(
                    render_single_line_text(
                        &filter_text,
                        false,
                        "Filter branches (click & type)",
                        filter_cursor,
                        filter_focused,
                        filter_sel,
                        theme,
                    ),
                ))
                .when(!filter_is_empty, |el| {
                    el.child(
                        div()
                            .id("clear-refs-filter")
                            .px_1()
                            .text_color(theme.text_muted)
                            .hover(move |s| s.text_color(theme.text_primary))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                cx.stop_propagation();
                                this.clear_refs_filter(cx);
                            }))
                            .child("×"),
                    )
                }),
        )
        .child(sections)
}
