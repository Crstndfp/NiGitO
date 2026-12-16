use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use nigito_session::TabSession;

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

fn action_btn(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    enabled: bool,
    theme: GpuiTheme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_shrink_0()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(theme.bg_elevated)
        .border_1()
        .border_color(theme.border_subtle)
        .text_xs()
        .text_color(if enabled {
            theme.text_primary
        } else {
            theme.text_muted
        })
        .when(enabled, move |el| {
            el.hover(move |s| s.bg(theme.bg_hover).border_color(theme.border_strong))
                .cursor_pointer()
                .on_click(on_click)
        })
        .child(
            div()
                .text_color(if enabled {
                    theme.accent_primary
                } else {
                    theme.text_muted
                })
                .child(icon),
        )
        .when(!label.is_empty(), |el| el.child(label))
}

/// Renders the 3-section toolbar: compact breadcrumb on left, centered iconized Git branch/remote
/// controls in the middle, and quick utilities (Refresh, Search, Command Palette) on the right.
pub fn render_toolbar(
    shell: &NiGiToShell,
    active: Option<&TabSession>,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let (repo_name, branch_name) = active
        .map(|s| (s.tab.display_name.as_str(), s.tab.active_branch.as_str()))
        .unwrap_or(("No Repository", "—"));

    let has_repo = active.is_some();
    let busy = shell.is_remote_busy();
    let can_undo = active.is_some_and(|s| s.undo_ledger.can_undo()) && !busy;
    let can_redo = active.is_some_and(|s| s.undo_ledger.can_redo()) && !busy;
    let can_stash = active.is_some_and(|s| !s.worktree_status.is_clean()) && !busy;
    let can_pop = active.is_some_and(|s| !s.stashes.is_empty()) && !busy;
    let can_remote = has_repo && !busy;

    let left_breadcrumb = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .max_w(px(240.0))
        .overflow_hidden()
        .whitespace_nowrap()
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(repo_name.to_string()),
        )
        .child(div().text_xs().text_color(theme.text_muted).child("/"))
        .child(
            div()
                .px_2()
                .py_0p5()
                .rounded_md()
                .bg(theme.accent_soft)
                .border_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .text_color(theme.text_primary)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(branch_name.to_string()),
        );

    let center_controls = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_1()
        .gap_1()
        .overflow_hidden()
        .child(action_btn(
            "toolbar-undo-btn",
            "↺",
            "Undo",
            can_undo,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.trigger_undo(cx);
            }),
        ))
        .child(action_btn(
            "toolbar-redo-btn",
            "↻",
            "Redo",
            can_redo,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.trigger_redo(cx);
            }),
        ))
        .child(action_btn(
            "toolbar-fetch-btn",
            "↓",
            "Fetch",
            can_remote,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.trigger_fetch(cx);
            }),
        ))
        .child(action_btn(
            "toolbar-pull-btn",
            "⇣",
            "Pull",
            can_remote,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.trigger_pull(cx);
            }),
        ))
        .child(action_btn(
            "toolbar-push-btn",
            "⇡",
            "Push",
            can_remote,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.trigger_push(cx);
            }),
        ))
        .child(action_btn(
            "toolbar-branch-btn",
            "⑂",
            "Branch",
            has_repo && !busy,
            theme,
            cx.listener(|this, _ev, window, cx| {
                this.open_create_branch_modal(window, cx);
            }),
        ))
        .child(action_btn(
            "toolbar-stash-btn",
            "⤓",
            "Stash",
            can_stash,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.trigger_stash_push(cx);
            }),
        ))
        .child(action_btn(
            "toolbar-pop-btn",
            "⤒",
            "Pop",
            can_pop,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.trigger_stash_pop(0, cx);
            }),
        ))
        .child(action_btn(
            "toolbar-remotes-btn",
            "⇄",
            "Remotes",
            has_repo && !busy,
            theme,
            cx.listener(|this, _ev, window, cx| {
                this.open_remotes_modal(window, cx);
            }),
        ));

    let right_utils = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_shrink_0()
        .child(action_btn(
            "toolbar-refresh-btn",
            "↻",
            "",
            has_repo && !busy,
            theme,
            cx.listener(|this, _ev, _win, cx| {
                this.refresh_active_repo(cx);
            }),
        ))
        .child(action_btn(
            "toolbar-search-commits-btn",
            "⌕",
            "Search",
            has_repo,
            theme,
            cx.listener(|this, _ev, window, cx| {
                this.open_commit_search(window, cx);
            }),
        ))
        .child(action_btn(
            "toolbar-command-palette-btn",
            "⌘",
            "K",
            true,
            theme,
            cx.listener(|this, _ev, window, cx| {
                this.open_command_palette(window, cx);
            }),
        ));

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .h(px(44.0))
        .px_3()
        .bg(theme.bg_panel)
        .border_b_1()
        .border_color(theme.border_subtle)
        .overflow_hidden()
        .child(left_breadcrumb)
        .child(center_controls)
        .child(right_utils)
}
