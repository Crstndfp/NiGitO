use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use nigito_core::{ThemeMode, ThemeTokens};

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
    let theme_label = shell.workspace().theme_mode().label();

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
                        .border_color(if shell.is_theme_menu_open() {
                            theme.accent_primary
                        } else {
                            theme.border_subtle
                        })
                        .hover(move |s| s.bg(theme.bg_hover).border_color(theme.border_strong))
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            this.toggle_theme_menu(cx);
                        }))
                        .child(format!(
                            "Theme: {theme_label} {}",
                            if shell.is_theme_menu_open() { "▴" } else { "▾" }
                        )),
                ),
        )
}

/// Renders the floating theme picker dropdown anchored below the top-right `Theme` button.
pub fn render_theme_dropdown(
    shell: &NiGiToShell,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let current = shell.workspace().theme_mode();
    let mut modes = vec![ThemeMode::System];
    modes.extend_from_slice(ThemeMode::all_presets());

    let mut list = div()
        .id("theme-dropdown-card")
        .occlude()
        .absolute()
        .top(px(40.0))
        .right(px(12.0))
        .w(px(220.0))
        .flex()
        .flex_col()
        .gap_0p5()
        .p_1p5()
        .rounded_lg()
        .bg(theme.bg_elevated)
        .border_1()
        .border_color(theme.border_strong)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(theme.text_muted)
                .child("APPEARANCE THEME"),
        );

    for (idx, mode) in modes.into_iter().enumerate() {
        let selected = mode == current;
        let preview = GpuiTheme::from(ThemeTokens::resolve(mode, true));
        list = list.child(
            div()
                .id(("theme-dropdown-item", idx))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_md()
                .bg(if selected {
                    theme.accent_soft
                } else {
                    theme.bg_elevated
                })
                .hover(move |s| s.bg(theme.bg_hover))
                .text_xs()
                .text_color(if selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev, _win, cx| {
                    this.set_theme_mode(mode, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_0p5()
                                .child(
                                    div()
                                        .w(px(10.0))
                                        .h(px(10.0))
                                        .rounded_sm()
                                        .bg(preview.bg_canvas)
                                        .border_1()
                                        .border_color(theme.border_strong),
                                )
                                .child(
                                    div()
                                        .w(px(10.0))
                                        .h(px(10.0))
                                        .rounded_sm()
                                        .bg(preview.accent_primary),
                                ),
                        )
                        .child(mode.label()),
                )
                .when(selected, |el| {
                    el.child(div().text_color(theme.accent_primary).child("✓"))
                }),
        );
    }

    div()
        .id("theme-dropdown-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _win, cx| {
                this.close_theme_menu(cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _win, cx| {
                this.close_theme_menu(cx);
            }),
        )
        .child(list)
}
