use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use nigito_session::TabSession;

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

/// Renders the contextual repository/branch breadcrumb, Refresh button, and primary Git actions.
pub fn render_toolbar(
    active: Option<&TabSession>,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let (repo_name, branch_name) = active
        .map(|s| (s.tab.display_name.as_str(), s.tab.active_branch.as_str()))
        .unwrap_or(("No Repository", "—"));

    let actions = ["Undo", "Redo", "Fetch", "Pull", "Push", "Branch", "Stash", "Pop"];
    let mut action_bar = div().flex().flex_row().items_center().gap_1p5();

    action_bar = action_bar.child(
        div()
            .id("toolbar-refresh-btn")
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(theme.bg_elevated)
            .border_1()
            .border_color(theme.border_subtle)
            .hover(move |s| s.bg(theme.bg_hover).border_color(theme.border_strong))
            .text_xs()
            .text_color(theme.text_primary)
            .cursor_pointer()
            .on_click(cx.listener(|this, _ev, _win, cx| {
                this.refresh_active_repo(cx);
            }))
            .child("↻ Refresh"),
    );

    for label in actions {
        action_bar = action_bar.child(
            div()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(theme.bg_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .hover(move |s| s.bg(theme.bg_hover).border_color(theme.border_strong))
                .text_xs()
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .child(label),
        );
    }

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(44.0))
        .px_3()
        .bg(theme.bg_panel)
        .border_b_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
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
                        .child(branch_name.to_string()),
                ),
        )
        .child(action_bar)
}
