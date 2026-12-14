use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use nigito_core::{ThemeMode, ThemeTokens};
use nigito_session::WorkspaceManager;

use crate::theme::GpuiTheme;

/// Root GPUI view implementing the Linear/Zed-inspired 3-pane NiGiTo shell:
/// - Top Tab Bar (multi-repo tabs + Light/Dark theme toggle)
/// - Contextual Action Toolbar (Repo/Branch breadcrumb, Undo/Redo, Pull, Push, Branch, Stash/Pop)
/// - Left Refs Sidebar (LOCAL / REMOTE filterable tree)
/// - Center Commit DAG viewport (// WIP + paginated graph)
/// - Right Inspector (Staging Unstaged/Staged + Commit Composer)
pub struct NiGiToShell {
    workspace: WorkspaceManager,
}

impl NiGiToShell {
    #[must_use]
    pub fn new(workspace: WorkspaceManager) -> Self {
        Self { workspace }
    }

    fn resolved_theme(&self) -> GpuiTheme {
        let tokens = ThemeTokens::resolve(self.workspace.theme_mode(), true);
        GpuiTheme::from(tokens)
    }

    fn render_tab_bar(&self, theme: GpuiTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let active_idx = self.workspace.active_index();
        let theme_label = match self.workspace.theme_mode() {
            ThemeMode::Dark | ThemeMode::System => "Light",
            ThemeMode::Light => "Dark",
        };

        let mut tab_strip = div().flex().flex_row().items_center().gap_1().flex_1();

        if self.workspace.tabs().is_empty() {
            tab_strip = tab_strip.child(
                div()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(theme.bg_elevated)
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child("Welcome — Open or Clone Repository"),
            );
        } else {
            for (idx, session) in self.workspace.tabs().iter().enumerate() {
                let is_active = Some(idx) == active_idx;
                let bg = if is_active {
                    theme.bg_elevated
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
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(bg)
                        .border_1()
                        .border_color(if is_active {
                            theme.border_strong
                        } else {
                            theme.bg_sidebar
                        })
                        .text_xs()
                        .text_color(text)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _event, _window, cx| {
                            this.workspace.select_tab(idx);
                            cx.notify();
                        }))
                        .child(session.tab.display_name.clone()),
                );
            }
        }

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
                    .id("theme-toggle-btn")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _event, _window, cx| {
                        this.workspace.toggle_light_dark();
                        cx.notify();
                    }))
                    .child(format!("Theme: {theme_label}")),
            )
    }

    fn render_toolbar(&self, theme: GpuiTheme) -> impl IntoElement {
        let (repo_name, branch_name) = self
            .workspace
            .active_tab()
            .map(|s| (s.tab.display_name.as_str(), s.tab.active_branch.as_str()))
            .unwrap_or(("No Repository", "—"));

        let actions = ["Undo", "Redo", "Fetch", "Pull", "Push", "Stash", "Pop"];
        let mut action_bar = div().flex().flex_row().items_center().gap_1();
        for label in actions {
            action_bar = action_bar.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_secondary)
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
                            .text_xs()
                            .text_color(theme.text_primary)
                            .child(branch_name.to_string()),
                    ),
            )
            .child(action_bar)
    }

    fn render_refs_sidebar(&self, theme: GpuiTheme) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w(px(230.0))
            .h_full()
            .p_3()
            .gap_3()
            .bg(theme.bg_sidebar)
            .border_r_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("Filter refs (Ctrl+Alt+F)"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("LOCAL"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child("Loaded via gix in Hito 2"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("REMOTE"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child("SSH & HTTPS (PAT)"),
                    ),
            )
    }

    fn render_graph_viewport(&self, theme: GpuiTheme) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .bg(theme.bg_canvas)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(30.0))
                    .px_3()
                    .gap_4()
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("BRANCH / TAG")
                    .child("GRAPH")
                    .child("COMMIT MESSAGE"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(34.0))
                    .px_3()
                    .gap_3()
                    .bg(theme.bg_active)
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .text_xs()
                            .text_color(theme.git_modified)
                            .child("// WIP"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_primary)
                            .child("Working Tree — Virtualized GPU DAG Canvas ready for Hito 2"),
                    ),
            )
    }

    fn render_inspector_panel(&self, theme: GpuiTheme) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .justify_between()
            .w(px(340.0))
            .h_full()
            .bg(theme.bg_panel)
            .border_l_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_primary)
                            .child("Working Tree Changes (Path | Tree)"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("Unstaged Files (0)"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("Staged Files (0)"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(theme.bg_canvas)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("Commit summary (72)"),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.accent_primary)
                            .text_xs()
                            .text_color(theme.accent_text_on_solid)
                            .child("Stage Changes to Commit"),
                    ),
            )
    }
}

impl Render for NiGiToShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.resolved_theme();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.bg_canvas)
            .text_color(theme.text_primary)
            .child(self.render_tab_bar(theme, cx))
            .child(self.render_toolbar(theme))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .size_full()
                    .child(self.render_refs_sidebar(theme))
                    .child(self.render_graph_viewport(theme))
                    .child(self.render_inspector_panel(theme)),
            )
    }
}
