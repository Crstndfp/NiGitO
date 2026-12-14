use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

/// Renders the Linear/Zed Welcome screen when no repository tabs are open,
/// offering Open Local, Clone Remote (SSH / HTTPS PAT), and clickable MRU recent repositories.
pub fn render_welcome_view(
    shell: &NiGiToShell,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let mut recent_list = div().flex().flex_col().gap_1p5().w_full();

    if shell.workspace().recent_repos().is_empty() {
        recent_list = recent_list.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child("No recent repositories yet."),
        );
    } else {
        for (idx, path) in shell.workspace().recent_repos().iter().enumerate() {
            let repo_path = path.clone();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let path_display = path.display().to_string();

            recent_list = recent_list.child(
                div()
                    .id(("recent-repo", idx))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(theme.bg_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .hover(move |s| s.bg(theme.bg_hover).border_color(theme.border_strong))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.open_repository_path(repo_path.clone(), cx);
                    }))
                    .child(div().text_xs().text_color(theme.text_primary).child(name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(path_display),
                    ),
            );
        }
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .size_full()
        .items_center()
        .justify_center()
        .bg(theme.bg_canvas)
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(540.0))
                .p_6()
                .gap_5()
                .rounded_lg()
                .bg(theme.bg_sidebar)
                .border_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_lg()
                                .text_color(theme.text_primary)
                                .child("Welcome to NiGiTo"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .child("Native Rust Git client for high-scale repositories (SSH & HTTPS PAT)."),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("welcome-open-repo-btn")
                                .flex_1()
                                .px_4()
                                .py_2()
                                .rounded_md()
                                .bg(theme.accent_primary)
                                .text_xs()
                                .text_color(theme.accent_text_on_solid)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _event, _window, cx| {
                                    this.prompt_open_repository(cx);
                                }))
                                .child("Open Local Repository..."),
                        )
                        .child(
                            div()
                                .id("welcome-clone-repo-btn")
                                .flex_1()
                                .px_4()
                                .py_2()
                                .rounded_md()
                                .bg(theme.bg_elevated)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _event, window, cx| {
                                    this.open_clone_modal(window, cx);
                                }))
                                .child("Clone Remote (SSH / HTTPS)..."),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child("RECENT REPOSITORIES"),
                        )
                        .child(recent_list),
                ),
        )
}
