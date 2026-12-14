use std::path::PathBuf;

use gpui::{
    Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    PathPromptOptions, Render, ScrollStrategy, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div,
};
use nigito_core::{CommitOid, RefScope, ThemeTokens};
use nigito_session::{JsonFileSettingsStore, SettingsStore, WorkspaceManager};

use crate::graph_view::render_graph_viewport;
use crate::inspector::render_inspector_panel;
use crate::refs_sidebar::render_refs_sidebar;
use crate::status_bar::render_status_bar;
use crate::tab_bar::render_tab_bar;
use crate::theme::GpuiTheme;
use crate::toolbar::render_toolbar;
use crate::welcome::render_welcome_view;

/// Root GPUI view orchestrating the Linear/Zed-inspired NiGiTo shell:
/// - Top Tab Bar (multi-repo tabs with close `×`, `+ Open` native folder picker, Light/Dark toggle)
/// - Contextual Action Toolbar (Repo/Branch breadcrumb, Refresh, Undo/Redo, Fetch, Pull, Push, Branch, Stash/Pop)
/// - Optional Security Audit & Error banners
/// - 3-Pane Workspace (Left Refs Sidebar | Center Virtualized GPU DAG | Right Inspector) or Welcome screen
/// - Compact Bottom Status Bar
pub struct NiGiToShell {
    workspace: WorkspaceManager,
    settings_store: JsonFileSettingsStore,
    status_error: Option<String>,
    graph_scroll_handle: UniformListScrollHandle,
    filter_focus: FocusHandle,
}

impl NiGiToShell {
    #[must_use]
    pub fn new(
        workspace: WorkspaceManager,
        settings_store: JsonFileSettingsStore,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            workspace,
            settings_store,
            status_error: None,
            graph_scroll_handle: UniformListScrollHandle::new(),
            filter_focus: cx.focus_handle(),
        }
    }

    #[must_use]
    pub fn workspace(&self) -> &WorkspaceManager {
        &self.workspace
    }

    #[must_use]
    pub fn graph_scroll_handle(&self) -> UniformListScrollHandle {
        self.graph_scroll_handle.clone()
    }

    #[must_use]
    pub fn filter_focus_handle(&self) -> FocusHandle {
        self.filter_focus.clone()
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
        self.graph_scroll_handle
            .scroll_to_item(0, ScrollStrategy::Top);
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
                self.graph_scroll_handle
                    .scroll_to_item(0, ScrollStrategy::Top);
                self.persist_settings();
            }
            Err(err) => {
                self.status_error = Some(err.to_string());
            }
        }
        cx.notify();
    }

    pub fn refresh_active_repo(&mut self, cx: &mut Context<Self>) {
        self.workspace.refresh_active();
        cx.notify();
    }

    pub fn load_more_commits(&mut self, cx: &mut Context<Self>) {
        let added = self.workspace.load_more_commits_active();
        if added > 0 {
            cx.notify();
        }
    }

    pub fn select_wip(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.selected_commit_index = None;
            cx.notify();
        }
    }

    pub fn select_commit(&mut self, commit_idx: usize, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.selected_commit_index = Some(commit_idx);
            cx.notify();
        }
    }

    pub fn jump_to_commit(&mut self, target: &CommitOid, cx: &mut Context<Self>) {
        let Some(session) = self.workspace.active_tab_mut() else {
            return;
        };
        if let Some(commit_idx) = session.find_commit_index(target) {
            session.selected_commit_index = Some(commit_idx);
            // Row 0 is // WIP, so commit `commit_idx` sits at `commit_idx + 1`.
            self.graph_scroll_handle
                .scroll_to_item(commit_idx + 1, ScrollStrategy::Center);
            cx.notify();
        }
    }

    pub fn toggle_refs_section(&mut self, scope: RefScope, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            match scope {
                RefScope::Local => session.local_expanded = !session.local_expanded,
                RefScope::Remote => session.remote_expanded = !session.remote_expanded,
                RefScope::Tag => session.tags_expanded = !session.tags_expanded,
            }
            cx.notify();
        }
    }

    pub fn focus_refs_filter(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_focus.focus(window, cx);
    }

    pub fn clear_refs_filter(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.refs_filter.clear();
            cx.notify();
        }
    }

    pub fn handle_refs_filter_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(session) = self.workspace.active_tab_mut() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        if key == "backspace" {
            session.refs_filter.pop();
            cx.notify();
        } else if key == "escape" {
            session.refs_filter.clear();
            cx.notify();
        } else if !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform
            && let Some(ref text) = event.keystroke.key_char
        {
            session.refs_filter.push_str(text);
            cx.notify();
        }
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

    fn render_error_banner(
        &self,
        theme: GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let message = self
            .status_error
            .clone()
            .or_else(|| self.workspace.active_tab().and_then(|s| s.graph_error.clone()))?;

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
                            if let Some(session) = this.workspace.active_tab_mut() {
                                session.graph_error = None;
                            }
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
}

impl Render for NiGiToShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.resolved_theme();

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.bg_canvas)
            .text_color(theme.text_primary)
            .child(render_tab_bar(self, theme, cx))
            .child(render_toolbar(self.workspace.active_tab(), theme, cx));

        if let Some(banner) = self.render_error_banner(theme, cx) {
            root = root.child(banner);
        }
        if let Some(security_banner) = self.render_security_banner(theme) {
            root = root.child(security_banner);
        }

        if let Some(session) = self.workspace.active_tab() {
            root = root.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(render_refs_sidebar(self, session, theme, cx))
                    .child(render_graph_viewport(self, session, theme, cx))
                    .child(render_inspector_panel(session, theme)),
            );
        } else {
            root = root.child(render_welcome_view(self, theme, cx));
        }

        root.child(render_status_bar(self.workspace.active_tab(), theme))
    }
}
