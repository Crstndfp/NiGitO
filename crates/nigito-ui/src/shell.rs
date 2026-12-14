use std::path::PathBuf;

use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use nigito_core::ThemeTokens;
use nigito_session::{JsonFileSettingsStore, SettingsStore, WorkspaceManager};

use crate::status_bar::render_status_bar;
use crate::tab_bar::render_tab_bar;
use crate::theme::GpuiTheme;
use crate::toolbar::render_toolbar;
use crate::welcome::render_welcome_view;

/// Root GPUI view orchestrating the Linear/Zed-inspired NiGiTo shell:
/// - Top Tab Bar (multi-repo tabs with close `×`, `+ Open` native folder picker, Light/Dark toggle)
/// - Contextual Action Toolbar (Repo/Branch breadcrumb, Undo/Redo, Fetch, Pull, Push, Branch, Stash/Pop)
/// - Optional Security Audit & Error banners
/// - 3-Pane Workspace (Left Refs | Center DAG // WIP | Right Staging & Commit) or Welcome screen
/// - Compact Bottom Status Bar
pub struct NiGiToShell {
    workspace: WorkspaceManager,
    settings_store: JsonFileSettingsStore,
    status_error: Option<String>,
}

impl NiGiToShell {
    #[must_use]
    pub fn new(workspace: WorkspaceManager, settings_store: JsonFileSettingsStore) -> Self {
        Self {
            workspace,
            settings_store,
            status_error: None,
        }
    }

    #[must_use]
    pub fn workspace(&self) -> &WorkspaceManager {
        &self.workspace
    }

    fn persist_settings(&self) {
        if let Err(err) = self.settings_store.save(&self.workspace.to_settings()) {
            tracing::warn!(error = %err, "failed to persist workspace settings");
        }
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.workspace.toggle_light_dark();
        self.persist_settings();
        cx.notify();
    }

    pub fn select_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.workspace.select_tab(idx);
        self.status_error = None;
        self.persist_settings();
        cx.notify();
    }

    pub fn close_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.workspace.close_tab(idx);
        self.status_error = None;
        self.persist_settings();
        cx.notify();
    }

    pub fn open_repository_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match self.workspace.open_local_repository(&path) {
            Ok(_) => {
                self.status_error = None;
                self.persist_settings();
            }
            Err(err) => {
                self.status_error = Some(err.to_string());
            }
        }
        cx.notify();
    }

    /// Launches the native OS directory picker (`xdg-desktop-portal` on CachyOS KDE)
    /// and opens the selected Git repository in a new tab.
    pub fn prompt_open_repository(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Git Repository".into()),
        });

        cx.spawn(async move |this, cx| {
            let Ok(result) = receiver.await else {
                return;
            };
            let _ = this.update(cx, |shell, cx| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        shell.open_repository_path(path, cx);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    shell.status_error = Some(format!("Folder picker error: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn resolved_theme(&self) -> GpuiTheme {
        let tokens = ThemeTokens::resolve(self.workspace.theme_mode(), true);
        GpuiTheme::from(tokens)
    }

    fn render_error_banner(&self, theme: GpuiTheme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let message = self.status_error.clone()?;
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_1p5()
                .bg(theme.bg_elevated)
                .border_b_1()
                .border_color(theme.git_deleted)
                .text_xs()
                .child(div().text_color(theme.git_deleted).child(message))
                .child(
                    div()
                        .id("dismiss-error-btn")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .text_color(theme.text_secondary)
                        .hover(move |s| s.bg(theme.bg_hover))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _event, _window, cx| {
                            this.status_error = None;
                            cx.notify();
                        }))
                        .child("Dismiss"),
                ),
        )
    }

    fn render_security_banner(&self, theme: GpuiTheme) -> Option<impl IntoElement> {
        let session = self.workspace.active_tab()?;
        if session.security_findings.is_empty() {
            return None;
        }
        let keys: Vec<&str> = session
            .security_findings
            .iter()
            .map(|f| f.config_key.as_str())
            .collect();
        let summary = format!(
            "Security audit flagged potentially risky .git/config keys: {}",
            keys.join(", ")
        );

        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .px_3()
                .py_1p5()
                .bg(theme.bg_elevated)
                .border_b_1()
                .border_color(theme.git_warning)
                .text_xs()
                .text_color(theme.git_warning)
                .child(summary),
        )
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
                    .child(div().text_xs().text_color(theme.text_muted).child("LOCAL"))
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
                    .child(div().text_xs().text_color(theme.text_muted).child("REMOTE"))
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
        let has_active_tab = self.workspace.active_tab().is_some();

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.bg_canvas)
            .text_color(theme.text_primary)
            .child(render_tab_bar(self, theme, cx))
            .child(render_toolbar(self.workspace.active_tab(), theme));

        if let Some(banner) = self.render_error_banner(theme, cx) {
            root = root.child(banner);
        }
        if let Some(security_banner) = self.render_security_banner(theme) {
            root = root.child(security_banner);
        }

        if has_active_tab {
            root = root.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .size_full()
                    .child(self.render_refs_sidebar(theme))
                    .child(self.render_graph_viewport(theme))
                    .child(self.render_inspector_panel(theme)),
            );
        } else {
            root = root.child(render_welcome_view(self, theme, cx));
        }

        root.child(render_status_bar(self.workspace.active_tab(), theme))
    }
}
