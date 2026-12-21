use gpui::{
    Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::shell::NiGiToShell;
use crate::text_input::render_single_line_text;
use crate::theme::GpuiTheme;

fn render_new_tab_input(
    id: &'static str,
    label: &'static str,
    value: &str,
    placeholder: &'static str,
    cursor_byte: usize,
    select_all: bool,
    is_focused: bool,
    field_idx: u8,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {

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
                .child(div().text_xs().text_color(theme.text_muted).child(label))
                .child(
                    div()
                        .id((id, 99usize))
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.select_new_tab_clone_field(field_idx, window, cx);
                            this.paste_into_new_tab_clone_field(cx);
                        }))
                        .child("Paste"),
                ),
        )
        .child(
            div()
                .id(id)
                .px_2p5()
                .py_1p5()
                .rounded_md()
                .bg(theme.bg_canvas)
                .border_1()
                .border_color(if is_focused {
                    theme.accent_primary
                } else {
                    theme.border_subtle
                })
                .text_xs()
                .overflow_hidden()
                .cursor_text()
                .on_click(cx.listener(move |this, _ev, window, cx| {
                    this.select_new_tab_clone_field(field_idx, window, cx);
                }))
                .child(render_single_line_text(
                    value,
                    false,
                    placeholder,
                    cursor_byte,
                    is_focused,
                    select_all,
                    theme,
                )),
        )
}

/// Renders the dedicated `New Tab` workspace page (Open Local, inline Clone Remote,
/// Hosting Workspaces, and clickable MRU recent repositories).
pub fn render_welcome_view(
    shell: &NiGiToShell,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let focus = shell.new_tab_focus_handle();
    let clone_url = shell.new_tab_clone_url();
    let clone_dest = shell.new_tab_clone_dest();
    let active_field = shell.new_tab_clone_field();
    let (url_cursor, url_sel) = shell.text_cursor_state("new_tab_url", clone_url);
    let (dest_cursor, dest_sel) = shell.text_cursor_state("new_tab_dest", clone_dest);

    let mut recent_list = div()
        .id("new-tab-recent-scroll")
        .flex()
        .flex_col()
        .gap_1p5()
        .max_h(px(210.0))
        .overflow_y_scroll()
        .w_full();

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
                    .gap_2()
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
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(path_display),
                    ),
            );
        }
    }

    div()
        .id("new-tab-view-root")
        .track_focus(&focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _win, cx| {
            this.handle_new_tab_key(event, cx);
        }))
        .flex()
        .flex_col()
        .flex_1()
        .size_full()
        .items_center()
        .justify_center()
        .p_6()
        .bg(theme.bg_canvas)
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(640.0))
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
                                .child("Open or Clone a Repository"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .child("Open a local Git repository, clone via SSH / HTTPS PAT, or sync a remote Workspace."),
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
                                .flex()
                                .items_center()
                                .justify_center()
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
                                .child("📂 Open Local Repository..."),
                        )
                        .child(
                            div()
                                .id("welcome-workspaces-btn")
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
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
                                    this.open_github_workspace_modal(window, cx);
                                }))
                                .child("☁ Hosting Workspaces (GitHub / GitLab / Azure)"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .p_3p5()
                        .rounded_md()
                        .bg(theme.bg_panel)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_primary)
                                .child("CLONE REMOTE REPOSITORY (SSH / HTTPS)"),
                        )
                        .child(render_new_tab_input(
                            "newtab-clone-url-input",
                            "REMOTE URL (git@host:org/repo.git or https://host/org/repo.git)",
                            clone_url,
                            "https://github.com/org/repo.git",
                            url_cursor,
                            url_sel,
                            active_field == 0,
                            0,
                            theme,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_end()
                                .gap_2()
                                .child(div().flex_1().child(render_new_tab_input(
                                    "newtab-clone-dest-input",
                                    "LOCAL DESTINATION DIRECTORY",
                                    clone_dest,
                                    "/home/cflores/Sources/repos/my-repo",
                                    dest_cursor,
                                    dest_sel,
                                    active_field == 1,
                                    1,
                                    theme,
                                    cx,
                                )))
                                .child(
                                    div()
                                        .id("newtab-clone-browse-btn")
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
                                        .on_click(cx.listener(|this, _ev, _win, cx| {
                                            this.prompt_new_tab_clone_destination(cx);
                                        }))
                                        .child("Browse..."),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_end()
                                .pt_1()
                                .child(
                                    div()
                                        .id("newtab-clone-submit-btn")
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(theme.accent_primary)
                                        .text_xs()
                                        .text_color(theme.accent_text_on_solid)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _ev, _win, cx| {
                                            this.submit_new_tab_clone(cx);
                                        }))
                                        .child("↓ Clone Repository"),
                                ),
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
