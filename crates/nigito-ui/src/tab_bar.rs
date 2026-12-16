use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use nigito_core::ThemeMode;

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

/// Renders the top multi-repository tab strip, `+ Open`, `+ Clone`, `PAT Vault`, and Light/Dark toggle.
pub fn render_tab_bar(
    shell: &NiGiToShell,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let active_idx = shell.workspace().active_index();
    let new_tab_open = shell.is_new_tab_open();
    let theme_label = match shell.workspace().theme_mode() {
        ThemeMode::Dark | ThemeMode::System => "Light",
        ThemeMode::Light => "Dark",
    };

    let mut tab_strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_1()
        .overflow_hidden();

    for (idx, session) in shell.workspace().tabs().iter().enumerate() {
        let is_active = !new_tab_open && Some(idx) == active_idx;
        let bg = if is_active {
            theme.bg_elevated
        } else {
            theme.bg_sidebar
        };
        let border = if is_active {
            theme.border_strong
        } else {
            theme.bg_sidebar
        };
        let text = if is_active {
            theme.text_primary
        } else {
            theme.text_secondary
        };

        tab_strip = tab_strip.child(
            div()
                .id(("repo-tab", idx))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(bg)
                .border_1()
                .border_color(border)
                .hover(move |s| s.bg(theme.bg_hover))
                .text_xs()
                .text_color(text)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _event, _window, cx| {
                    this.select_tab(idx, cx);
                }))
                .child(session.tab.display_name.clone())
                .child(
                    div()
                        .id(("repo-tab-close", idx))
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .hover(move |s| s.bg(theme.bg_active).text_color(theme.text_primary))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _event, _window, cx| {
                            cx.stop_propagation();
                            this.close_tab(idx, cx);
                        }))
                        .child("×"),
                ),
        );
    }

    if new_tab_open {
        tab_strip = tab_strip.child(
            div()
                .id("new-tab-active-pill")
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(theme.bg_elevated)
                .border_1()
                .border_color(theme.accent_primary)
                .text_xs()
                .text_color(theme.text_primary)
                .child("New Tab")
                .child(
                    div()
                        .id("new-tab-close-btn")
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .hover(move |s| s.bg(theme.bg_active).text_color(theme.text_primary))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            cx.stop_propagation();
                            this.close_new_tab(cx);
                        }))
                        .child("×"),
                ),
        );
    }

    tab_strip = tab_strip.child(
        div()
            .id("new-tab-plus-btn")
            .px_2()
            .py_1()
            .rounded_md()
            .bg(theme.bg_sidebar)
            .border_1()
            .border_color(theme.border_subtle)
            .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
            .text_xs()
            .text_color(theme.text_secondary)
            .cursor_pointer()
            .on_click(cx.listener(|this, _event, window, cx| {
                this.open_new_tab(window, cx);
            }))
            .child("+"),
    );

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(38.0))
        .px_3()
        .bg(theme.bg_sidebar)
        .border_b_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .flex_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.accent_primary)
                        .child("NiGiTo"),
                )
                .child(tab_strip),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .id("github-workspace-btn")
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
                        .on_click(cx.listener(|this, _event, window, cx| {
                            this.open_github_workspace_modal(window, cx);
                        }))
                        .child("Workspaces"),
                )
                .child(
                    div()
                        .id("ssh-keys-btn")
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
                        .on_click(cx.listener(|this, _event, window, cx| {
                            this.open_ssh_keys_modal(window, cx);
                        }))
                        .child("SSH Keys"),
                )
                .child(
                    div()
                        .id("pat-vault-btn")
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
                        .on_click(cx.listener(|this, _event, window, cx| {
                            this.open_pat_modal(None, window, cx);
                        }))
                        .child("PAT Vault"),
                )
                .child(
                    div()
                        .id("theme-toggle-btn")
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
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            this.toggle_theme(cx);
                        }))
                        .child(format!("Theme: {theme_label}")),
                ),
        )
}
