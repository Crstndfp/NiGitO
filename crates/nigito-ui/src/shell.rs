use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, PathPromptOptions, Pixels, Point,
    Render, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, px,
};
use nigito_core::{
    CancellationToken, CommitOid, ConflictResolutionChoice, CoreError, CreatePullRequestInput,
    DiffViewMode, FileListViewMode, GitRemotePort, HostingProviderKind, PullRequestMergeMethod,
    PullStrategy, PushMode, RedactedSecret, RefScope, RemoteProgress, ResetMode, ThemeMode,
    ThemeTokens,
};
use nigito_git::{AzureDevOpsProvider, checkout_hosted_pr, provider_for};
use nigito_security::{SshKeyManager, trust_and_append_ssh_host_key};
use nigito_session::{
    CommandAction, JsonFileSettingsStore, SettingsStore, WorkspaceManager, build_palette_commands,
    filter_palette_commands,
};
use zeroize::Zeroizing;

use crate::avatars::{AvatarCache, fetch_github_avatar_to_cache};
use crate::conflict_view::render_conflict_viewport;

use crate::context_menu::{
    BranchContextMenu, CommitContextMenu, render_branch_context_menu, render_commit_context_menu,
};
use crate::diff_view::render_diff_viewport;
use crate::graph_view::render_graph_viewport;
use crate::inspector::render_inspector_panel;
use crate::modals::{ActiveModal, render_active_modal};
use crate::refs_sidebar::render_refs_sidebar;
use crate::splash::{SPLASH_DURATION, StartupSplash, render_startup_splash};
use crate::status_bar::render_status_bar;
use crate::tab_bar::{render_tab_bar, render_theme_dropdown};
use crate::text_input::{TextInputCursors, TextKeyOutcome};
use crate::theme::GpuiTheme;
use crate::toolbar::render_toolbar;
use crate::welcome::render_welcome_view;

const WORKTREE_WATCH_INTERVAL: Duration = Duration::from_millis(1_500);

const MODAL_FIELD_KEYS: &[&str] = &[
    "modal_clone_url",
    "modal_clone_dest",
    "modal_branch_name",
    "modal_rename_branch",
    "modal_tag_name",
    "modal_tag_msg",
    "modal_remote_name",
    "modal_remote_url",
    "modal_pat_host",
    "modal_pat_user",
    "modal_pat_token",
    "modal_ssh_name",
    "modal_ssh_comment",
    "modal_ssh_passphrase",
    "modal_ssh_test_host",
    "modal_hosting_org",
    "modal_hosting_filter",
    "modal_pr_base",
    "modal_pr_title",
    "modal_pr_body",
    "modal_palette_query",
];

/// Live state for a non-blocking remote operation (`Clone`, `Fetch`, `Pull`, `Push`).
struct ActiveRemoteJob {
    label: String,
    progress: Arc<Mutex<String>>,
    cancel: CancellationToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeTarget {
    Left,
    Right,
}

/// Root GPUI view orchestrating the Linear/Zed-inspired NiGiTo shell.
pub struct NiGiToShell {
    workspace: WorkspaceManager,
    settings_store: JsonFileSettingsStore,
    status_error: Option<String>,
    status_notice: Option<String>,
    active_modal: Option<ActiveModal>,
    context_menu: Option<CommitContextMenu>,
    branch_context_menu: Option<BranchContextMenu>,
    theme_menu_open: bool,
    remote_job: Option<ActiveRemoteJob>,
    resizing_panel: Option<ResizeTarget>,
    new_tab_open: bool,
    new_tab_clone_url: String,
    new_tab_clone_dest: String,
    new_tab_clone_field: u8,
    graph_scroll_handle: UniformListScrollHandle,
    filter_focus: FocusHandle,
    summary_focus: FocusHandle,
    description_focus: FocusHandle,
    modal_focus: FocusHandle,
    commit_search_focus: FocusHandle,
    new_tab_focus: FocusHandle,
    root_focus: FocusHandle,
    text_cursors: TextInputCursors,
    focused_text_field: Option<&'static str>,
    ui_font_family: SharedString,
    avatar_cache: AvatarCache,
    startup_splash: Option<StartupSplash>,
}

fn resolve_system_ui_font(cx: &mut Context<NiGiToShell>) -> SharedString {
    #[cfg(target_os = "macos")]
    {
        let _ = cx;
        SharedString::from(".SystemUIFont")
    }
    #[cfg(not(target_os = "macos"))]
    {
        const PREFERRED: &[&str] = &[
            "Inter",
            "Adwaita Sans",
            "Noto Sans",
            "Cantarell",
            "Liberation Sans",
            "DejaVu Sans",
        ];
        let available = cx.text_system().all_font_names();
        for &candidate in PREFERRED {
            if available.iter().any(|name| name == candidate) {
                return SharedString::from(candidate);
            }
        }
        SharedString::from("sans-serif")
    }
}

impl NiGiToShell {
    #[must_use]
    pub fn new(
        workspace: WorkspaceManager,
        settings_store: JsonFileSettingsStore,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(WORKTREE_WATCH_INTERVAL).await;
                let keep_running = this
                    .update(cx, |shell, cx| {
                        if !shell.is_remote_busy()
                            && shell.workspace.poll_active_worktree_if_unlocked()
                        {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !keep_running {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SPLASH_DURATION).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.startup_splash.take().is_some() {
                    cx.notify();
                }
            });
        })
        .detach();

        let ui_font_family = resolve_system_ui_font(cx);
        let is_light_theme = workspace.theme_mode() == ThemeMode::Light;

        Self {
            workspace,
            settings_store,
            status_error: None,
            status_notice: None,
            active_modal: None,
            context_menu: None,
            branch_context_menu: None,
            theme_menu_open: false,
            remote_job: None,
            resizing_panel: None,
            new_tab_open: false,
            new_tab_clone_url: String::new(),
            new_tab_clone_dest: String::new(),
            new_tab_clone_field: 0,
            graph_scroll_handle: UniformListScrollHandle::new(),
            filter_focus: cx.focus_handle(),
            summary_focus: cx.focus_handle(),
            description_focus: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            commit_search_focus: cx.focus_handle(),
            new_tab_focus: cx.focus_handle(),
            root_focus: cx.focus_handle(),
            text_cursors: TextInputCursors::default(),
            focused_text_field: None,
            ui_font_family,
            avatar_cache: AvatarCache::default(),
            startup_splash: Some(StartupSplash::new(is_light_theme)),
        }
    }

    pub fn dismiss_startup_splash(&mut self, cx: &mut Context<Self>) {
        if self.startup_splash.take().is_some() {
            cx.notify();
        }
    }

    #[must_use]
    pub fn is_field_focused(&self, field_key: &'static str) -> bool {
        if self.active_modal.is_some() || self.new_tab_open {
            return false;
        }
        self.focused_text_field == Some(field_key)
    }

    #[must_use]
    pub fn text_cursor_state(&self, field_key: &'static str, text: &str) -> (usize, bool) {
        self.text_cursors.state(field_key, text)
    }

    #[must_use]
    pub fn active_modal_cursor_char_state(&self) -> (usize, bool) {
        let Some(modal) = self.active_modal.as_ref() else {
            return (0, false);
        };
        let Some((field_key, raw)) = Self::active_modal_field_ref(modal) else {
            return (0, false);
        };
        let (byte_pos, select_all) = self.text_cursors.state(field_key, raw);
        let char_pos = raw.get(..byte_pos).map_or(raw.chars().count(), |s| s.chars().count());
        (char_pos, select_all)
    }

    fn active_modal_field_ref(modal: &ActiveModal) -> Option<(&'static str, &str)> {
        match modal {
            ActiveModal::Clone {
                url,
                destination,
                active_field,
            } => Some(if *active_field == 0 {
                ("modal_clone_url", url.as_str())
            } else {
                ("modal_clone_dest", destination.as_str())
            }),
            ActiveModal::CreateBranch { name, .. } | ActiveModal::CreateBranchAt { name, .. } => {
                Some(("modal_branch_name", name.as_str()))
            }
            ActiveModal::RenameBranch { new_name, .. } => {
                Some(("modal_rename_branch", new_name.as_str()))
            }
            ActiveModal::CreateTagAt {
                name,
                message,
                active_field,
                ..
            } => Some(if *active_field == 0 {
                ("modal_tag_name", name.as_str())
            } else {
                ("modal_tag_msg", message.as_str())
            }),
            ActiveModal::Remotes {
                new_name,
                new_url,
                active_field,
            } => Some(if *active_field == 0 {
                ("modal_remote_name", new_name.as_str())
            } else {
                ("modal_remote_url", new_url.as_str())
            }),
            ActiveModal::PatCredentials {
                host,
                username,
                token,
                active_field,
            } => Some(match *active_field {
                0 => ("modal_pat_host", host.as_str()),
                1 => ("modal_pat_user", username.as_str()),
                _ => ("modal_pat_token", token.as_str()),
            }),
            ActiveModal::SshKeys {
                new_key_name,
                comment,
                passphrase,
                test_host,
                active_field,
            } => Some(match *active_field {
                0 => ("modal_ssh_name", new_key_name.as_str()),
                1 => ("modal_ssh_comment", comment.as_str()),
                2 => ("modal_ssh_passphrase", passphrase.as_str()),
                _ => ("modal_ssh_test_host", test_host.as_str()),
            }),
            ActiveModal::GitHubWorkspace {
                azure_org,
                filter,
                active_field,
                ..
            } => Some(if *active_field == 1 {
                ("modal_hosting_org", azure_org.as_str())
            } else {
                ("modal_hosting_filter", filter.as_str())
            }),
            ActiveModal::CreatePullRequest {
                title,
                body,
                base_branch,
                active_field,
                ..
            } => Some(match *active_field {
                0 => ("modal_pr_base", base_branch.as_str()),
                1 => ("modal_pr_title", title.as_str()),
                _ => ("modal_pr_body", body.as_str()),
            }),
            ActiveModal::CommandPalette { query, .. } => {
                Some(("modal_palette_query", query.as_str()))
            }
            ActiveModal::SshHostKeyPrompt { .. }
            | ActiveModal::ConfirmHardReset { .. }
            | ActiveModal::BranchDropAction { .. } => None,
        }
    }

    fn active_modal_field_mut(modal: &mut ActiveModal) -> Option<(&'static str, &mut String)> {
        match modal {
            ActiveModal::Clone {
                url,
                destination,
                active_field,
            } => Some(if *active_field == 0 {
                ("modal_clone_url", url)
            } else {
                ("modal_clone_dest", destination)
            }),
            ActiveModal::CreateBranch { name, .. } | ActiveModal::CreateBranchAt { name, .. } => {
                Some(("modal_branch_name", name))
            }
            ActiveModal::RenameBranch { new_name, .. } => {
                Some(("modal_rename_branch", new_name))
            }
            ActiveModal::CreateTagAt {
                name,
                message,
                active_field,
                ..
            } => Some(if *active_field == 0 {
                ("modal_tag_name", name)
            } else {
                ("modal_tag_msg", message)
            }),
            ActiveModal::Remotes {
                new_name,
                new_url,
                active_field,
            } => Some(if *active_field == 0 {
                ("modal_remote_name", new_name)
            } else {
                ("modal_remote_url", new_url)
            }),
            ActiveModal::PatCredentials {
                host,
                username,
                token,
                active_field,
            } => Some(match *active_field {
                0 => ("modal_pat_host", host),
                1 => ("modal_pat_user", username),
                _ => ("modal_pat_token", &mut *token),
            }),
            ActiveModal::SshKeys {
                new_key_name,
                comment,
                passphrase,
                test_host,
                active_field,
            } => Some(match *active_field {
                0 => ("modal_ssh_name", new_key_name),
                1 => ("modal_ssh_comment", comment),
                2 => ("modal_ssh_passphrase", &mut *passphrase),
                _ => ("modal_ssh_test_host", test_host),
            }),
            ActiveModal::GitHubWorkspace {
                azure_org,
                filter,
                active_field,
                ..
            } => Some(if *active_field == 1 {
                ("modal_hosting_org", azure_org)
            } else {
                ("modal_hosting_filter", filter)
            }),
            ActiveModal::CreatePullRequest {
                title,
                body,
                base_branch,
                active_field,
                ..
            } => Some(match *active_field {
                0 => ("modal_pr_base", base_branch),
                1 => ("modal_pr_title", title),
                _ => ("modal_pr_body", body),
            }),
            ActiveModal::CommandPalette { query, .. } => Some(("modal_palette_query", query)),
            ActiveModal::SshHostKeyPrompt { .. }
            | ActiveModal::ConfirmHardReset { .. }
            | ActiveModal::BranchDropAction { .. } => None,
        }
    }

    #[must_use]
    pub fn workspace(&self) -> &WorkspaceManager {
        &self.workspace
    }

    #[must_use]
    pub fn is_remote_busy(&self) -> bool {
        self.remote_job.is_some()
    }

    #[must_use]
    pub fn graph_scroll_handle(&self) -> UniformListScrollHandle {
        self.graph_scroll_handle.clone()
    }

    #[must_use]
    pub fn filter_focus_handle(&self) -> FocusHandle {
        self.filter_focus.clone()
    }

    #[must_use]
    pub fn summary_focus_handle(&self) -> FocusHandle {
        self.summary_focus.clone()
    }

    #[must_use]
    pub fn description_focus_handle(&self) -> FocusHandle {
        self.description_focus.clone()
    }

    #[must_use]
    pub fn modal_focus_handle(&self) -> FocusHandle {
        self.modal_focus.clone()
    }

    #[must_use]
    pub fn commit_search_focus_handle(&self) -> FocusHandle {
        self.commit_search_focus.clone()
    }

    #[must_use]
    pub fn new_tab_focus_handle(&self) -> FocusHandle {
        self.new_tab_focus.clone()
    }

    #[must_use]
    pub fn is_new_tab_open(&self) -> bool {
        self.new_tab_open
    }

    #[must_use]
    pub fn new_tab_clone_url(&self) -> &str {
        &self.new_tab_clone_url
    }

    #[must_use]
    pub fn new_tab_clone_dest(&self) -> &str {
        &self.new_tab_clone_dest
    }

    #[must_use]
    pub fn new_tab_clone_field(&self) -> u8 {
        self.new_tab_clone_field
    }

    pub fn open_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.branch_context_menu = None;
        self.active_modal = None;
        self.new_tab_open = true;
        if self.new_tab_clone_dest.is_empty() {
            self.new_tab_clone_dest = self.default_repos_root().display().to_string();
        }
        self.new_tab_focus.focus(window, cx);
        cx.notify();
    }

    pub fn close_new_tab(&mut self, cx: &mut Context<Self>) {
        self.new_tab_open = false;
        cx.notify();
    }

    pub fn select_new_tab_clone_field(
        &mut self,
        field: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_tab_clone_field = field;
        self.new_tab_focus.focus(window, cx);
        cx.notify();
    }

    pub fn paste_into_new_tab_clone_field(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = Self::read_clipboard_line(cx) else {
            return;
        };
        if self.new_tab_clone_field == 0 {
            self.text_cursors
                .insert_str("new_tab_url", &mut self.new_tab_clone_url, &clip);
        } else {
            self.text_cursors
                .insert_str("new_tab_dest", &mut self.new_tab_clone_dest, &clip);
        }
        cx.notify();
    }

    pub fn handle_new_tab_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if !self.workspace.tabs().is_empty() {
                self.new_tab_open = false;
                cx.notify();
            }
            return;
        }
        if key == "tab" {
            self.new_tab_clone_field = (self.new_tab_clone_field + 1) % 2;
            cx.notify();
            return;
        }
        if key == "enter" {
            self.submit_new_tab_clone(cx);
            return;
        }
        let clip = Self::read_clipboard_line(cx);
        let (field_key, buf) = if self.new_tab_clone_field == 0 {
            ("new_tab_url", &mut self.new_tab_clone_url)
        } else {
            ("new_tab_dest", &mut self.new_tab_clone_dest)
        };
        match self
            .text_cursors
            .handle_key(field_key, buf, event, clip.as_deref(), false)
        {
            TextKeyOutcome::Changed => cx.notify(),
            TextKeyOutcome::CopyRequested => {
                cx.write_to_clipboard(ClipboardItem::new_string(buf.clone()));
            }
            TextKeyOutcome::Unhandled => {}
        }
    }

    pub fn prompt_new_tab_clone_destination(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Parent Folder for Clone".into()),
        });

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                let repo_slug = shell
                    .new_tab_clone_url
                    .trim_end_matches('/')
                    .trim_end_matches(".git")
                    .rsplit(['/', ':'])
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("cloned-repo");
                shell.new_tab_clone_dest = folder.join(repo_slug).display().to_string();
                cx.notify();
            });
        })
        .detach();
    }

    pub fn submit_new_tab_clone(&mut self, cx: &mut Context<Self>) {
        let url = self.new_tab_clone_url.trim().to_string();
        let dest_raw = self.new_tab_clone_dest.trim().to_string();
        if url.is_empty() || dest_raw.is_empty() {
            self.status_error =
                Some("Remote URL and local destination directory are required".to_string());
            cx.notify();
            return;
        }
        let mut dest = PathBuf::from(&dest_raw);
        // If user left the parent repos folder selected, append the repository slug automatically.
        if dest.is_dir() && !dest.join(".git").exists() {
            let slug = url
                .trim_end_matches('/')
                .trim_end_matches(".git")
                .rsplit(['/', ':'])
                .next()
                .filter(|s| !s.is_empty());
            if let Some(slug) = slug {
                dest = dest.join(slug);
            }
        }
        self.new_tab_clone_url.clear();
        self.new_tab_open = false;
        let adapter = self.workspace.remote_adapter();
        self.spawn_remote_job(
            format!("Cloning {url}"),
            false,
            move |cancel, progress_cb| {
                adapter
                    .clone_repo(&url, &dest, cancel, Some(progress_cb))
                    .map(|tab| Some(tab.root_path))
            },
            cx,
        );
    }

    fn start_panel_resize(&mut self, target: ResizeTarget, cx: &mut Context<Self>) {
        self.resizing_panel = Some(target);
        cx.notify();
    }

    fn handle_panel_resize_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.resizing_panel else {
            return;
        };
        let win_w: f32 = window.viewport_size().width.into();
        let mouse_x: f32 = event.position.x.into();
        match target {
            ResizeTarget::Left => self.workspace.set_left_panel_width(mouse_x),
            ResizeTarget::Right => self.workspace.set_right_panel_width(win_w - mouse_x),
        }
        cx.notify();
    }

    fn finish_panel_resize(&mut self, cx: &mut Context<Self>) {
        if self.resizing_panel.take().is_some() {
            self.persist_settings();
            cx.notify();
        }
    }

    fn persist_settings(&self) {
        if let Err(err) = self.settings_store.save(&self.workspace.to_settings()) {
            tracing::warn!(error = %err, "failed to persist workspace settings");
        }
    }

    fn read_clipboard_line(cx: &mut Context<Self>) -> Option<String> {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .map(|t| t.trim_matches(['\r', '\n']).to_string())
            .filter(|t| !t.is_empty())
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next = self.workspace.cycle_theme_preset();
        self.status_notice = Some(format!("Theme: {}", next.label()));
        self.persist_settings();
        cx.notify();
    }

    #[must_use]
    pub fn is_theme_menu_open(&self) -> bool {
        self.theme_menu_open
    }

    pub fn toggle_theme_menu(&mut self, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.branch_context_menu = None;
        self.theme_menu_open = !self.theme_menu_open;
        cx.notify();
    }

    pub fn close_theme_menu(&mut self, cx: &mut Context<Self>) {
        if self.theme_menu_open {
            self.theme_menu_open = false;
            cx.notify();
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.theme_menu_open = false;
        self.workspace.set_theme_mode(mode);
        self.status_notice = Some(format!("Theme: {}", mode.label()));
        self.persist_settings();
        cx.notify();
    }

    #[must_use]
    pub fn avatar_path_for_email(&self, email: &str) -> Option<&PathBuf> {
        self.avatar_cache.get(email)
    }

    /// Triggers background non-blocking GitHub avatar downloads for unique commit author emails in the active tab.
    fn prefetch_active_tab_avatars(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let mut emails: Vec<String> = Vec::new();
        for commit in session.commits.iter().take(120) {
            let email = commit.author.email.trim().to_ascii_lowercase();
            if self.avatar_cache.needs_fetch(&email) && !emails.contains(&email) {
                emails.push(email);
            }
            if emails.len() >= 12 {
                break;
            }
        }
        if emails.is_empty() {
            return;
        }
        for email in &emails {
            self.avatar_cache.mark_in_flight(email);
        }
        let github_pat = self.workspace.github_pat().ok().flatten();
        let bg_task = cx.background_executor().spawn(async move {
            emails
                .into_iter()
                .map(|email| {
                    let path = fetch_github_avatar_to_cache(&email, github_pat.as_ref());
                    (email, path)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let results = bg_task.await;
            let _ = this.update(cx, |shell, cx| {
                let mut any_found = false;
                for (email, path) in results {
                    if path.is_some() {
                        any_found = true;
                    }
                    shell.avatar_cache.insert_result(&email, path);
                }
                if any_found {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn select_tab(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.new_tab_open = false;
        self.workspace.select_tab(idx);
        self.status_error = None;
        self.status_notice = None;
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
                self.new_tab_open = false;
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
            session.selected_pr_number = None;
            cx.notify();
        }
    }

    pub fn select_commit(&mut self, commit_idx: usize, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.selected_pr_number = None;
        }
        self.workspace.select_commit_active(commit_idx);
        cx.notify();
    }

    pub fn jump_to_commit(&mut self, target: &CommitOid, cx: &mut Context<Self>) {
        let commit_idx = self
            .workspace
            .active_tab()
            .and_then(|s| s.find_commit_index(target));
        if let Some(commit_idx) = commit_idx {
            if let Some(session) = self.workspace.active_tab_mut() {
                session.selected_pr_number = None;
            }
            self.workspace.select_commit_active(commit_idx);
            self.graph_scroll_handle
                .scroll_to_item(commit_idx + 1, ScrollStrategy::Center);
            cx.notify();
        }
    }

    pub fn toggle_prs_section(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.prs_expanded = !session.prs_expanded;
            cx.notify();
        }
    }

    pub fn select_pull_request(&mut self, pr_number: u64, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.selected_commit_index = None;
            session.clear_inline_diff();
            session.selected_pr_number = Some(pr_number);
            cx.notify();
        }
    }

    #[must_use]
    pub fn default_repos_root(&self) -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Sources").join("repos"))
            .unwrap_or_else(|| PathBuf::from("."))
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

    pub fn toggle_stashes_section(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.stashes_expanded = !session.stashes_expanded;
            cx.notify();
        }
    }

    pub fn toggle_branch_folder(&mut self, folder_key: String, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            if !session.collapsed_branch_folders.remove(&folder_key) {
                session.collapsed_branch_folders.insert(folder_key);
            }
            cx.notify();
        }
    }

    pub fn focus_refs_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focused_text_field = Some("refs_filter");
        self.filter_focus.focus(window, cx);
        cx.notify();
    }

    pub fn clear_refs_filter(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.refs_filter.clear();
            self.text_cursors.clear_field("refs_filter");
            cx.notify();
        }
    }

    pub fn handle_refs_filter_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        self.focused_text_field = Some("refs_filter");
        if event.keystroke.key.as_str() == "escape" {
            self.clear_refs_filter(cx);
            return;
        }
        let clip = Self::read_clipboard_line(cx);
        let Some(session) = self.workspace.active_tab_mut() else {
            return;
        };
        match self.text_cursors.handle_key(
            "refs_filter",
            &mut session.refs_filter,
            event,
            clip.as_deref(),
            false,
        ) {
            TextKeyOutcome::Changed => cx.notify(),
            TextKeyOutcome::CopyRequested => {
                cx.write_to_clipboard(ClipboardItem::new_string(session.refs_filter.clone()));
            }
            TextKeyOutcome::Unhandled => {}
        }
    }

    // --- Staging, Diff & Commit Composer handlers ---

    pub fn set_file_view_mode(&mut self, mode: FileListViewMode, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.file_view_mode = mode;
            cx.notify();
        }
    }

    pub fn select_diff_file(&mut self, path: PathBuf, staged: bool, cx: &mut Context<Self>) {
        match self.workspace.select_diff_file_active(path, staged) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn select_commit_diff_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match self.workspace.select_commit_diff_file_active(path) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn set_diff_view_mode(&mut self, mode: DiffViewMode, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.diff_view_mode = mode;
            cx.notify();
        }
    }

    pub fn stage_hunk(&mut self, hunk_index: usize, cx: &mut Context<Self>) {
        match self.workspace.stage_hunk_active(hunk_index) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn unstage_hunk(&mut self, hunk_index: usize, cx: &mut Context<Self>) {
        match self.workspace.unstage_hunk_active(hunk_index) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn discard_hunk(&mut self, hunk_index: usize, cx: &mut Context<Self>) {
        match self.workspace.discard_hunk_active(hunk_index) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn clear_diff(&mut self, cx: &mut Context<Self>) {
        self.workspace.clear_diff_active();
        cx.notify();
    }

    pub fn stage_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match self.workspace.stage_file_active(&path) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn stage_all(&mut self, cx: &mut Context<Self>) {
        match self.workspace.stage_all_active() {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn unstage_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match self.workspace.unstage_file_active(&path) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn unstage_all(&mut self, cx: &mut Context<Self>) {
        match self.workspace.unstage_all_active() {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn discard_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        match self.workspace.discard_file_active(&path) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn toggle_commit_amend(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.commit_amend = !session.commit_amend;
            if session.commit_amend
                && session.commit_summary.is_empty()
                && let Some(head_commit) = session.commits.first()
            {
                session.commit_summary = head_commit.subject.clone();
            }
            cx.notify();
        }
    }

    pub fn focus_commit_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focused_text_field = Some("commit_summary");
        self.summary_focus.focus(window, cx);
        cx.notify();
    }

    pub fn focus_commit_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focused_text_field = Some("commit_description");
        self.description_focus.focus(window, cx);
        cx.notify();
    }

    pub fn handle_commit_summary_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        self.focused_text_field = Some("commit_summary");
        let key = event.keystroke.key.as_str();
        if key == "enter" && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
        {
            self.submit_commit(cx);
            return;
        }
        if key == "escape" {
            if let Some(session) = self.workspace.active_tab_mut() {
                session.commit_summary.clear();
                self.text_cursors.clear_field("commit_summary");
                cx.notify();
            }
            return;
        }
        let clip = Self::read_clipboard_line(cx);
        let Some(session) = self.workspace.active_tab_mut() else {
            return;
        };
        match self.text_cursors.handle_key(
            "commit_summary",
            &mut session.commit_summary,
            event,
            clip.as_deref(),
            false,
        ) {
            TextKeyOutcome::Changed => cx.notify(),
            TextKeyOutcome::CopyRequested => {
                cx.write_to_clipboard(ClipboardItem::new_string(session.commit_summary.clone()));
            }
            TextKeyOutcome::Unhandled => {}
        }
    }

    pub fn handle_commit_description_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        self.focused_text_field = Some("commit_description");
        if event.keystroke.key.as_str() == "enter"
            && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
        {
            self.submit_commit(cx);
            return;
        }
        let clip = cx.read_from_clipboard().and_then(|i| i.text());
        let Some(session) = self.workspace.active_tab_mut() else {
            return;
        };
        match self.text_cursors.handle_key(
            "commit_description",
            &mut session.commit_description,
            event,
            clip.as_deref(),
            true,
        ) {
            TextKeyOutcome::Changed => cx.notify(),
            TextKeyOutcome::CopyRequested => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    session.commit_description.clone(),
                ));
            }
            TextKeyOutcome::Unhandled => {}
        }
    }

    pub fn submit_commit(&mut self, cx: &mut Context<Self>) {
        match self.workspace.commit_active() {
            Ok(oid) => {
                self.text_cursors.clear_field("commit_summary");
                self.text_cursors.clear_field("commit_description");
                self.status_error = None;
                self.status_notice = Some(format!("Committed {}", oid.short()));
                self.graph_scroll_handle
                    .scroll_to_item(0, ScrollStrategy::Top);
            }
            Err(err) => {
                self.status_error = Some(err.to_string());
            }
        }
        cx.notify();
    }

    // --- Hito 4: Undo/Redo, Stash/Pop, Branch, Modals & Async Remotes ---

    pub fn trigger_undo(&mut self, cx: &mut Context<Self>) {
        match self.workspace.undo_active() {
            Ok(desc) => {
                self.status_error = None;
                self.status_notice = Some(format!("Undid: {desc}"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_redo(&mut self, cx: &mut Context<Self>) {
        match self.workspace.redo_active() {
            Ok(desc) => {
                self.status_error = None;
                self.status_notice = Some(format!("Redid: {desc}"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_stash_push(&mut self, cx: &mut Context<Self>) {
        match self.workspace.stash_push_active(None) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some("Saved working tree to stash@{0}".to_string());
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_stash_pop(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.workspace.stash_pop_active(index) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Popped stash@{{{index}}}"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_stash_drop(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.workspace.stash_drop_active(index) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Dropped stash@{{{index}}}"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn checkout_branch(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.workspace.checkout_branch_active(name) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Switched to branch '{name}'"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn open_clone_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_base = std::env::var("HOME")
            .map(|h| format!("{h}/Sources/repos/"))
            .unwrap_or_default();
        self.active_modal = Some(ActiveModal::Clone {
            url: String::new(),
            destination: default_base,
            active_field: 0,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn open_create_branch_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let base_ref = self
            .workspace
            .active_tab()
            .map(|s| s.tab.active_branch.clone())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "HEAD".to_string());
        self.theme_menu_open = false;
        self.active_modal = Some(ActiveModal::CreateBranch {
            name: "feature/".to_string(),
            base_ref,
            base_picker_open: false,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn toggle_create_branch_base_picker(&mut self, cx: &mut Context<Self>) {
        if let Some(ActiveModal::CreateBranch {
            base_picker_open, ..
        }) = self.active_modal.as_mut()
        {
            *base_picker_open = !*base_picker_open;
            cx.notify();
        }
    }

    pub fn select_create_branch_base(
        &mut self,
        selected_base: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ActiveModal::CreateBranch {
            base_ref,
            base_picker_open,
            ..
        }) = self.active_modal.as_mut()
        {
            *base_ref = selected_base;
            *base_picker_open = false;
            self.modal_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn open_remotes_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_modal = Some(ActiveModal::Remotes {
            new_name: "origin".to_string(),
            new_url: String::new(),
            active_field: 1,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn open_pat_modal(
        &mut self,
        prefill_host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inferred_host = prefill_host.unwrap_or_else(|| {
            self.workspace
                .active_tab()
                .and_then(|s| s.remotes.first())
                .and_then(|r| nigito_security::extract_https_host(&r.fetch_url))
                .unwrap_or_else(|| "github.com".to_string())
        });
        self.active_modal = Some(ActiveModal::PatCredentials {
            host: inferred_host,
            username: "x-access-token".to_string(),
            token: Zeroizing::new(String::new()),
            active_field: 2,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.active_modal = None;
        self.text_cursors.reset_prefix(MODAL_FIELD_KEYS);
        cx.notify();
    }

    pub fn select_modal_field(
        &mut self,
        field_idx: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(modal) = self.active_modal.as_mut() {
            match modal {
                ActiveModal::Clone { active_field, .. }
                | ActiveModal::Remotes { active_field, .. }
                | ActiveModal::CreateTagAt { active_field, .. }
                | ActiveModal::SshKeys { active_field, .. }
                | ActiveModal::GitHubWorkspace { active_field, .. }
                | ActiveModal::CreatePullRequest { active_field, .. }
                | ActiveModal::PatCredentials { active_field, .. } => {
                    *active_field = field_idx;
                }
                _ => {}
            }
        }
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn paste_into_modal_field(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = Self::read_clipboard_line(cx) else {
            return;
        };
        if let Some(modal) = self.active_modal.as_mut() {
            if let Some((field_key, buf)) = Self::active_modal_field_mut(modal) {
                self.text_cursors.insert_str(field_key, buf, &clip);
            }
            if let ActiveModal::CommandPalette { selected_index, .. } = modal {
                *selected_index = 0;
            }
            cx.notify();
        }
    }

    pub fn handle_modal_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close_modal(cx);
            return;
        }
        if let Some(ActiveModal::CommandPalette {
            query,
            selected_index,
        }) = self.active_modal.as_mut()
        {
            if key == "up" || key == "down" {
                let q = query.clone();
                let all = build_palette_commands(&self.workspace);
                let count = filter_palette_commands(&all, &q).len();
                if count > 0 {
                    if let Some(ActiveModal::CommandPalette { selected_index, .. }) =
                        self.active_modal.as_mut()
                    {
                        let cur = (*selected_index).min(count - 1);
                        *selected_index = if key == "down" {
                            (cur + 1) % count
                        } else {
                            (cur + count - 1) % count
                        };
                    }
                    cx.notify();
                }
                return;
            }
            let _ = selected_index;
        }
        if key == "tab" {
            if let Some(modal) = self.active_modal.as_mut() {
                match modal {
                    ActiveModal::Clone { active_field, .. }
                    | ActiveModal::CreateTagAt { active_field, .. }
                    | ActiveModal::GitHubWorkspace { active_field, .. }
                    | ActiveModal::Remotes { active_field, .. } => {
                        *active_field = (*active_field + 1) % 2;
                    }
                    ActiveModal::PatCredentials { active_field, .. }
                    | ActiveModal::CreatePullRequest { active_field, .. } => {
                        *active_field = (*active_field + 1) % 3;
                    }
                    ActiveModal::SshKeys { active_field, .. } => {
                        *active_field = (*active_field + 1) % 4;
                    }
                    _ => {}
                }
                cx.notify();
            }
            return;
        }
        if key == "enter" {
            match self.active_modal {
                Some(ActiveModal::Clone { .. }) => self.submit_clone_modal(cx),
                Some(ActiveModal::CreateBranch { .. }) => self.submit_create_branch_modal(cx),
                Some(ActiveModal::RenameBranch { .. }) => self.submit_rename_branch_modal(cx),
                Some(ActiveModal::CreateBranchAt { .. }) => self.submit_create_branch_at_modal(cx),
                Some(ActiveModal::CreateTagAt { .. }) => self.submit_create_tag_at_modal(cx),
                Some(ActiveModal::Remotes { .. }) => self.submit_add_remote(cx),
                Some(ActiveModal::PatCredentials { .. }) => self.submit_pat_modal(cx),
                Some(ActiveModal::SshKeys { active_field: 3, .. }) => {
                    self.trigger_test_ssh_connection(cx);
                }
                Some(ActiveModal::SshKeys { .. }) => self.submit_generate_ssh_key(cx),
                Some(ActiveModal::CreatePullRequest { .. }) => self.submit_create_pr_modal(cx),
                Some(ActiveModal::CommandPalette {
                    ref query,
                    selected_index,
                }) => {
                    let all = build_palette_commands(&self.workspace);
                    let filtered = filter_palette_commands(&all, query);
                    if let Some(cmd) =
                        filtered.get(selected_index.min(filtered.len().saturating_sub(1)))
                    {
                        let action = cmd.action.clone();
                        self.execute_palette_action(action, window, cx);
                    }
                }
                _ => {}
            }
            return;
        }

        let clip = Self::read_clipboard_line(cx);
        let mut copy_text: Option<String> = None;
        let mut changed = false;

        if let Some(modal) = self.active_modal.as_mut()
            && let Some((field_key, buf)) = Self::active_modal_field_mut(modal)
        {
            match self
                .text_cursors
                .handle_key(field_key, buf, event, clip.as_deref(), false)
            {
                TextKeyOutcome::Changed => {
                    changed = true;
                    if let ActiveModal::CommandPalette { selected_index, .. } = modal {
                        *selected_index = 0;
                    }
                }
                TextKeyOutcome::CopyRequested => {
                    if field_key != "modal_pat_token" && field_key != "modal_ssh_passphrase" {
                        copy_text = Some(buf.clone());
                    }
                }
                TextKeyOutcome::Unhandled => {}
            }
        }

        if let Some(text) = copy_text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        if changed {
            cx.notify();
        }
    }

    pub fn prompt_clone_destination(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Parent Folder for Clone".into()),
        });

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                if let Some(ActiveModal::Clone {
                    url, destination, ..
                }) = shell.active_modal.as_mut()
                {
                    let repo_slug = url
                        .trim_end_matches('/')
                        .trim_end_matches(".git")
                        .rsplit(['/', ':'])
                        .next()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("cloned-repo");
                    *destination = folder.join(repo_slug).display().to_string();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn submit_create_branch_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::CreateBranch { name, base_ref, .. }) = self.active_modal.clone()
        else {
            return;
        };
        let target_oid = self.workspace.active_tab().and_then(|session| {
            session
                .refs
                .iter()
                .find(|r| {
                    matches!(r.scope, RefScope::Local | RefScope::Remote) && r.name == base_ref
                })
                .map(|r| r.target.clone())
        });
        let result = match target_oid {
            Some(oid) => self.workspace.create_branch_at_active(&name, &oid, true),
            None => self.workspace.create_branch_active(&name),
        };
        match result {
            Ok(()) => {
                self.active_modal = None;
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Created & checked out '{}' from '{}'",
                    name.trim(),
                    base_ref
                ));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    // --- Hito 2.2: Interactive DAG Context Menu, Drag & Drop, and Sequencer Handlers ---

    pub fn open_commit_context_menu(
        &mut self,
        commit_idx: usize,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.workspace.select_commit_active(commit_idx);
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let Some(commit) = session.commits.get(commit_idx) else {
            return;
        };

        let mut local_branches = Vec::new();
        let mut remote_branches = Vec::new();
        let mut tags = Vec::new();
        if let Some(refs) = session.refs_by_commit.get(&commit.oid) {
            for r in refs {
                match r.scope {
                    RefScope::Local => local_branches.push((r.name.clone(), r.is_head)),
                    RefScope::Remote => remote_branches.push(r.name.clone()),
                    RefScope::Tag => tags.push(r.name.clone()),
                }
            }
        }

        self.branch_context_menu = None;
        self.context_menu = Some(CommitContextMenu {
            commit_idx,
            oid: commit.oid.clone(),
            subject: commit.subject.clone(),
            local_branches,
            remote_branches,
            tags,
            position,
        });
        cx.notify();
    }

    pub fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        let closed_commit = self.context_menu.take().is_some();
        let closed_branch = self.branch_context_menu.take().is_some();
        if closed_commit || closed_branch {
            cx.notify();
        }
    }

    pub fn open_branch_context_menu(
        &mut self,
        branch_name: String,
        scope: RefScope,
        is_head: bool,
        target: CommitOid,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.branch_context_menu = Some(BranchContextMenu {
            branch_name,
            scope,
            is_head,
            target,
            position,
        });
        cx.notify();
    }

    pub fn open_rename_branch_modal(
        &mut self,
        old_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = Some(ActiveModal::RenameBranch {
            new_name: old_name.clone(),
            old_name,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn submit_rename_branch_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::RenameBranch { old_name, new_name }) = self.active_modal.clone()
        else {
            return;
        };
        match self.workspace.rename_local_branch_active(&old_name, &new_name) {
            Ok(()) => {
                self.active_modal = None;
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Renamed branch '{}' to '{}'",
                    old_name,
                    new_name.trim()
                ));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn force_delete_local_branch(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.workspace.delete_local_branch_with_force_active(name, true) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Force-deleted branch '{name}'"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn checkout_remote_branch(&mut self, remote_branch: &str, cx: &mut Context<Self>) {
        match self.workspace.checkout_remote_branch_active(remote_branch) {
            Ok(local_name) => {
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Checked out remote '{remote_branch}' as local branch '{local_name}'"
                ));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_delete_remote_branch(&mut self, remote_branch: &str, cx: &mut Context<Self>) {
        let Some((remote_name, branch_name)) = remote_branch.split_once('/') else {
            self.status_error = Some(format!(
                "Invalid remote branch '{remote_branch}' (expected '<remote>/<branch>')"
            ));
            cx.notify();
            return;
        };
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let repo_path = session.tab.root_path.clone();
        let remote_owned = remote_name.to_string();
        let branch_owned = branch_name.to_string();
        let adapter = self.workspace.remote_adapter();

        self.spawn_remote_job(
            format!("Deleting remote branch {remote_owned}/{branch_owned}"),
            true,
            move |cancel, progress_cb| {
                adapter
                    .delete_remote_branch(
                        &repo_path,
                        &remote_owned,
                        &branch_owned,
                        cancel,
                        Some(progress_cb),
                    )
                    .map(|()| None)
            },
            cx,
        );
    }

    pub fn handle_branch_drop_on_commit(
        &mut self,
        dragged_branch: String,
        target_commit_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let Some(commit) = session.commits.get(target_commit_idx) else {
            return;
        };

        let target_branch = session
            .refs_by_commit
            .get(&commit.oid)
            .and_then(|refs| {
                refs.iter()
                    .find(|r| r.scope == RefScope::Local)
                    .or_else(|| refs.iter().find(|r| r.scope == RefScope::Remote))
            })
            .map(|r| r.name.clone());

        if target_branch.as_deref() == Some(dragged_branch.as_str()) {
            return;
        }

        let target_label = target_branch
            .clone()
            .unwrap_or_else(|| commit.oid.short().to_string());
        let target_ref = target_branch.unwrap_or_else(|| commit.oid.as_str().to_string());

        self.active_modal = Some(ActiveModal::BranchDropAction {
            source_branch: dragged_branch,
            target_label,
            target_ref,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn open_create_branch_at_modal(
        &mut self,
        target: CommitOid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = Some(ActiveModal::CreateBranchAt {
            name: "feature/".to_string(),
            target,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn submit_create_branch_at_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::CreateBranchAt { name, target }) = self.active_modal.clone() else {
            return;
        };
        match self.workspace.create_branch_at_active(&name, &target, true) {
            Ok(()) => {
                self.active_modal = None;
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Created & checked out '{}' at {}",
                    name.trim(),
                    target.short()
                ));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn open_create_tag_at_modal(
        &mut self,
        target: CommitOid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = Some(ActiveModal::CreateTagAt {
            name: "v".to_string(),
            message: String::new(),
            target,
            active_field: 0,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn submit_create_tag_at_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::CreateTagAt {
            name,
            message,
            target,
            ..
        }) = self.active_modal.clone()
        else {
            return;
        };
        let msg_opt = (!message.trim().is_empty()).then_some(message.as_str());
        match self.workspace.create_tag_at_active(&name, &target, msg_opt) {
            Ok(()) => {
                self.active_modal = None;
                self.status_error = None;
                self.status_notice =
                    Some(format!("Created tag '{}' at {}", name.trim(), target.short()));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn delete_local_branch(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.workspace.delete_local_branch_active(name) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Deleted branch '{name}'"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn delete_tag(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.workspace.delete_tag_active(name) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Deleted tag '{name}'"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_merge_into_head(&mut self, source: &str, cx: &mut Context<Self>) {
        match self.workspace.merge_into_head_active(source) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Merged '{source}' into current branch"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_rebase_onto(&mut self, onto: &str, cx: &mut Context<Self>) {
        match self.workspace.rebase_head_onto_active(onto) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Rebased current branch onto '{onto}'"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_cherry_pick(&mut self, target: CommitOid, cx: &mut Context<Self>) {
        let short = target.short().to_string();
        match self.workspace.cherry_pick_active(&target) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Cherry-picked {short}"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_revert_commit(&mut self, target: CommitOid, cx: &mut Context<Self>) {
        let short = target.short().to_string();
        match self.workspace.revert_commit_active(&target) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Reverted commit {short}"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn open_confirm_hard_reset_modal(
        &mut self,
        target: CommitOid,
        subject: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = Some(ActiveModal::ConfirmHardReset { target, subject });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn trigger_reset_head(
        &mut self,
        target: CommitOid,
        mode: ResetMode,
        cx: &mut Context<Self>,
    ) {
        let short = target.short().to_string();
        match self.workspace.reset_head_to_active(&target, mode) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Reset ({mode:?}) HEAD to {short}"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_abort_in_progress(&mut self, cx: &mut Context<Self>) {
        match self.workspace.abort_in_progress_active() {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some("Aborted in-progress operation".to_string());
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_continue_in_progress(&mut self, cx: &mut Context<Self>) {
        match self.workspace.continue_in_progress_active() {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some("Completed in-progress operation".to_string());
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn copy_text_to_clipboard(
        &mut self,
        value: String,
        notice: &str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.status_notice = Some(notice.to_string());
        cx.notify();
    }

    fn render_in_progress_banner(
        &self,
        theme: GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let session = self.workspace.active_tab()?;
        let op = session.in_progress_op?;
        let conflicted_count = session.worktree_status.conflicted_count();
        let status_text = if conflicted_count > 0 {
            format!(
                "{} in progress — {conflicted_count} conflicted file(s) remaining.",
                op.label()
            )
        } else {
            format!(
                "{} in progress — All conflicts resolved! Ready to Continue or Abort.",
                op.label()
            )
        };
        let banner_color = if conflicted_count > 0 {
            theme.git_warning
        } else {
            theme.git_added
        };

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
                .border_color(banner_color)
                .text_xs()
                .child(div().text_color(banner_color).child(status_text))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .when(conflicted_count > 0, |el| {
                            el.child(
                                div()
                                    .id("sequencer-resolve-next-btn")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(theme.bg_canvas)
                                    .border_1()
                                    .border_color(theme.git_warning)
                                    .text_color(theme.git_warning)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _ev, _win, cx| {
                                        this.open_next_conflict(cx);
                                    }))
                                    .child(format!("Resolve Next ({conflicted_count})")),
                            )
                        })
                        .child(
                            div()
                                .id("sequencer-continue-btn")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.accent_primary)
                                .text_color(theme.accent_text_on_solid)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.trigger_continue_in_progress(cx);
                                }))
                                .child("Continue"),
                        )
                        .child(
                            div()
                                .id("sequencer-abort-btn")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(theme.git_deleted)
                                .text_color(theme.git_deleted)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.trigger_abort_in_progress(cx);
                                }))
                                .child("Abort"),
                        ),
                ),
        )
    }

    pub fn submit_add_remote(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::Remotes {
            new_name, new_url, ..
        }) = self.active_modal.clone()
        else {
            return;
        };
        match self.workspace.add_remote_active(&new_name, &new_url) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Added remote '{}'", new_name.trim()));
                if let Some(ActiveModal::Remotes { new_url: u, .. }) = self.active_modal.as_mut() {
                    u.clear();
                }
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn remove_remote(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.workspace.remove_remote_active(name) {
            Ok(()) => {
                self.status_error = None;
                self.status_notice = Some(format!("Removed remote '{name}'"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn set_pull_strategy(&mut self, strategy: PullStrategy, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.pull_strategy = strategy;
            cx.notify();
        }
    }

    pub fn set_push_mode(&mut self, mode: PushMode, cx: &mut Context<Self>) {
        if let Some(session) = self.workspace.active_tab_mut() {
            session.push_mode = mode;
            cx.notify();
        }
    }

    pub fn submit_pat_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::PatCredentials {
            host,
            username,
            token,
            ..
        }) = self.active_modal.clone()
        else {
            return;
        };
        match self
            .workspace
            .store_https_pat(&host, &username, token.as_str())
        {
            Ok(()) => {
                self.active_modal = None;
                self.status_error = None;
                self.status_notice = Some(format!("Saved HTTPS PAT for '{}' in OS Keyring", host.trim()));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn delete_pat_from_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::PatCredentials { host, username, .. }) = self.active_modal.clone()
        else {
            return;
        };
        match self.workspace.delete_https_pat(&host, &username) {
            Ok(()) => {
                self.active_modal = None;
                self.status_error = None;
                self.status_notice = Some(format!("Deleted stored PAT for '{}'", host.trim()));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trust_ssh_host(&mut self, host: &str, cx: &mut Context<Self>) {
        match trust_and_append_ssh_host_key(host) {
            Ok(_) => {
                self.active_modal = None;
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Added '{host}' to ~/.ssh/known_hosts — retry your remote action"
                ));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    // --- Hito 2.3: Integrated SSH Key Manager Handlers ---

    pub fn open_ssh_keys_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inferred_host = self
            .workspace
            .active_tab()
            .and_then(|s| s.remotes.first())
            .and_then(|r| nigito_security::extract_ssh_host(&r.fetch_url))
            .unwrap_or_else(|| "github.com".to_string());

        self.active_modal = Some(ActiveModal::SshKeys {
            new_key_name: "nigito_ed25519".to_string(),
            comment: "nigito".to_string(),
            passphrase: Zeroizing::new(String::new()),
            test_host: inferred_host,
            active_field: 0,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn bind_ssh_key_to_active_repo(&mut self, key_path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.workspace.set_active_repo_ssh_key(key_path);
        self.persist_settings();
        cx.notify();
    }

    pub fn bind_global_ssh_key(&mut self, key_path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.workspace.set_default_ssh_key(key_path);
        self.persist_settings();
        cx.notify();
    }

    pub fn reset_ssh_to_system_agent(&mut self, cx: &mut Context<Self>) {
        self.workspace.set_active_repo_ssh_key(None);
        self.workspace.set_default_ssh_key(None);
        self.persist_settings();
        self.status_notice = Some("Reverted SSH authentication to system ssh-agent".to_string());
        cx.notify();
    }

    pub fn submit_generate_ssh_key(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::SshKeys {
            new_key_name,
            comment,
            passphrase,
            ..
        }) = self.active_modal.clone()
        else {
            return;
        };

        match self.workspace.generate_ed25519_ssh_key(
            &new_key_name,
            &comment,
            passphrase.as_str(),
        ) {
            Ok(info) => {
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Generated ed25519 key '{}' ({})",
                    info.name, info.fingerprint
                ));
                if let Some(ActiveModal::SshKeys {
                    passphrase: p, ..
                }) = self.active_modal.as_mut()
                {
                    p.clear();
                }
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn delete_managed_ssh_key(&mut self, key_name: &str, cx: &mut Context<Self>) {
        match self.workspace.delete_managed_ssh_key(key_name) {
            Ok(()) => {
                self.persist_settings();
                self.status_error = None;
                self.status_notice = Some(format!("Deleted managed SSH key '{key_name}'"));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn trigger_test_ssh_connection(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::SshKeys { test_host, .. }) = self.active_modal.clone() else {
            return;
        };
        let active_root = self.workspace.active_tab().map(|s| s.tab.root_path.as_path());
        let effective_key = self.workspace.effective_ssh_key_for_repo(active_root);
        let secret_store = Arc::clone(self.workspace.secret_store());

        self.status_error = None;
        self.status_notice = Some(format!("Testing SSH connection to '{test_host}'..."));
        cx.notify();

        let bg = cx.background_executor().spawn(async move {
            SshKeyManager::test_ssh_connection(
                &test_host,
                effective_key.as_deref(),
                Some(&secret_store),
                None,
            )
        });

        cx.spawn(async move |this, cx| {
            let outcome = bg.await;
            let _ = this.update(cx, |shell, cx| {
                match outcome {
                    Ok(banner) => {
                        shell.status_error = None;
                        shell.status_notice = Some(format!("SSH OK: {banner}"));
                    }
                    Err(CoreError::HostKeyVerificationRequired { host, fingerprint }) => {
                        shell.active_modal = Some(ActiveModal::SshHostKeyPrompt {
                            host,
                            detail: fingerprint,
                        });
                    }
                    Err(err) => {
                        shell.status_notice = None;
                        shell.status_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_remote_job(&mut self, cx: &mut Context<Self>) {
        if let Some(ref job) = self.remote_job {
            job.cancel.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    pub fn submit_clone_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::Clone {
            url, destination, ..
        }) = self.active_modal.clone()
        else {
            return;
        };
        let dest_path = PathBuf::from(destination.trim());
        let url_trimmed = url.trim().to_string();
        if url_trimmed.is_empty() || destination.trim().is_empty() {
            self.status_error = Some("Clone URL and destination folder are required".to_string());
            cx.notify();
            return;
        }

        self.active_modal = None;
        let adapter = self.workspace.remote_adapter();
        let dest_for_open = dest_path.clone();

        self.spawn_remote_job(
            format!("Cloning {url_trimmed}"),
            false,
            move |cancel, progress_cb| {
                adapter
                    .clone_repo(&url_trimmed, &dest_path, cancel, Some(progress_cb))
                    .map(|_| Some(dest_for_open))
            },
            cx,
        );
    }

    pub fn trigger_fetch(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let repo_path = session.tab.root_path.clone();
        let remote_opt = session.primary_remote_name();
        let adapter = self.workspace.remote_adapter();
        let label = match &remote_opt {
            Some(r) => format!("Fetching {r}"),
            None => "Fetching all remotes".to_string(),
        };

        self.spawn_remote_job(
            label,
            false,
            move |cancel, progress_cb| {
                adapter
                    .fetch(
                        &repo_path,
                        remote_opt.as_deref(),
                        true,
                        cancel,
                        Some(progress_cb),
                    )
                    .map(|()| None)
            },
            cx,
        );
    }

    pub fn trigger_pull(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let Some(remote_name) = session.primary_remote_name() else {
            self.status_error =
                Some("No remote configured — click Remotes to add 'origin'".to_string());
            cx.notify();
            return;
        };
        let repo_path = session.tab.root_path.clone();
        let branch = session.tab.active_branch.clone();
        let strategy = session.pull_strategy;
        let adapter = self.workspace.remote_adapter();

        self.spawn_remote_job(
            format!("Pulling {remote_name}/{branch}"),
            false,
            move |cancel, progress_cb| {
                adapter
                    .pull(
                        &repo_path,
                        &remote_name,
                        &branch,
                        strategy,
                        cancel,
                        Some(progress_cb),
                    )
                    .map(|()| None)
            },
            cx,
        );
    }

    pub fn trigger_push(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let Some(remote_name) = session.primary_remote_name() else {
            self.status_error =
                Some("No remote configured — click Remotes to add 'origin'".to_string());
            cx.notify();
            return;
        };
        let repo_path = session.tab.root_path.clone();
        let branch = session.tab.active_branch.clone();
        let mode = session.push_mode;
        let adapter = self.workspace.remote_adapter();

        self.spawn_remote_job(
            format!("Pushing {remote_name}/{branch}"),
            true,
            move |cancel, progress_cb| {
                adapter
                    .push(
                        &repo_path,
                        &remote_name,
                        &branch,
                        mode,
                        cancel,
                        Some(progress_cb),
                    )
                    .map(|()| None)
            },
            cx,
        );
    }

    // --- Hito 2.4 & 3.3: Multi-Provider Hosting Workspaces & Pull/Merge Requests (OCP) ---

    fn require_provider_pat(
        &mut self,
        provider: HostingProviderKind,
        cx: &mut Context<Self>,
    ) -> Option<RedactedSecret> {
        match self.workspace.provider_pat(provider) {
            Ok(Some(secret)) => Some(secret),
            Ok(None) => {
                let host = provider.host().to_string();
                self.status_error = Some(format!(
                    "No {} PAT found in OS Keyring — save a '{host}' PAT to sync workspaces & PRs",
                    provider.label()
                ));
                self.active_modal = Some(ActiveModal::PatCredentials {
                    host,
                    username: "x-access-token".to_string(),
                    token: Zeroizing::new(String::new()),
                    active_field: 2,
                });
                cx.notify();
                None
            }
            Err(err) => {
                self.status_error = Some(err.to_string());
                cx.notify();
                None
            }
        }
    }

    pub fn select_workspace_provider(
        &mut self,
        next_provider: HostingProviderKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(ActiveModal::GitHubWorkspace {
            provider,
            active_field,
            ..
        }) = self.active_modal.as_mut()
        {
            *provider = next_provider;
            *active_field = if next_provider == HostingProviderKind::AzureDevOps {
                1
            } else {
                0
            };
            cx.notify();
        }
    }

    pub fn open_github_workspace_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        let detected = self.workspace.active_tab().and_then(|s| s.hosted_repo());
        let default_provider = detected
            .as_ref()
            .map(|h| h.provider)
            .unwrap_or_else(|| self.workspace.workspace_provider());
        let default_azure_org = detected
            .as_ref()
            .filter(|h| h.provider == HostingProviderKind::AzureDevOps)
            .and_then(|h| h.owner.split('/').next())
            .unwrap_or("")
            .to_string();

        self.active_modal = Some(ActiveModal::GitHubWorkspace {
            provider: default_provider,
            azure_org: default_azure_org,
            filter: String::new(),
            active_field: if default_provider == HostingProviderKind::AzureDevOps {
                1
            } else {
                0
            },
        });
        self.modal_focus.focus(window, cx);
        if self.workspace.github_workspace_repos().is_empty()
            && default_provider != HostingProviderKind::AzureDevOps
            && self
                .workspace
                .provider_pat(default_provider)
                .ok()
                .flatten()
                .is_some()
        {
            self.trigger_sync_github_workspace(cx);
        }
        cx.notify();
    }

    pub fn open_create_pr_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        if session.hosted_repo().is_none() {
            self.status_error = Some(
                "Active repository does not have a GitHub, GitLab, or Azure DevOps remote"
                    .to_string(),
            );
            cx.notify();
            return;
        }
        let default_base = if session
            .refs
            .iter()
            .any(|r| r.name == "develop" || r.name == "origin/develop")
        {
            "develop".to_string()
        } else {
            "main".to_string()
        };
        let default_title = session
            .commits
            .first()
            .map(|c| c.subject.clone())
            .unwrap_or_default();

        self.active_modal = Some(ActiveModal::CreatePullRequest {
            title: default_title,
            body: String::new(),
            base_branch: default_base,
            draft: false,
            active_field: 1,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn toggle_create_pr_draft(&mut self, cx: &mut Context<Self>) {
        if let Some(ActiveModal::CreatePullRequest { draft, .. }) = self.active_modal.as_mut() {
            *draft = !*draft;
            cx.notify();
        }
    }

    pub fn trigger_sync_github_workspace(&mut self, cx: &mut Context<Self>) {
        let (provider, azure_org) = match &self.active_modal {
            Some(ActiveModal::GitHubWorkspace {
                provider,
                azure_org,
                ..
            }) => (*provider, azure_org.clone()),
            _ => (self.workspace.workspace_provider(), String::new()),
        };

        let Some(pat) = self.require_provider_pat(provider, cx) else {
            return;
        };
        let label = provider.label();
        self.status_error = None;
        self.status_notice = Some(format!("Syncing {label} workspace repositories..."));
        cx.notify();

        let bg_task = cx.background_executor().spawn(async move {
            if provider == HostingProviderKind::AzureDevOps {
                AzureDevOpsProvider::new().list_org_repos(&pat, &azure_org)
            } else {
                provider_for(provider).list_workspace_repos(&pat)
            }
        });

        cx.spawn(async move |this, cx| {
            let outcome = bg_task.await;
            let _ = this.update(cx, |shell, cx| {
                match outcome {
                    Ok(repos) => {
                        let count = repos.len();
                        shell.workspace.set_hosting_workspace_repos(provider, repos);
                        shell.status_error = None;
                        shell.status_notice = Some(format!("Synced {count} {label} repositories"));
                    }
                    Err(CoreError::AuthenticationRequired { host }) => {
                        shell.status_error = Some(format!(
                            "{label} rejected the stored PAT for '{host}' — please update it"
                        ));
                        shell.active_modal = Some(ActiveModal::PatCredentials {
                            host,
                            username: "x-access-token".to_string(),
                            token: Zeroizing::new(String::new()),
                            active_field: 2,
                        });
                    }
                    Err(err) => {
                        shell.status_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn clone_github_repo_into_workspace(
        &mut self,
        url: String,
        destination: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = None;
        let adapter = self.workspace.remote_adapter();
        let label = format!(
            "Cloning {}",
            destination
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("repository")
        );

        self.spawn_remote_job(
            label,
            false,
            move |cancel, progress_cb| {
                adapter
                    .clone_repo(&url, &destination, cancel, Some(progress_cb))
                    .map(|tab| Some(tab.root_path))
            },
            cx,
        );
    }

    pub fn trigger_refresh_pull_requests(&mut self, cx: &mut Context<Self>) {
        let Some(hosted) = self.workspace.active_tab().and_then(|s| s.hosted_repo()) else {
            self.status_error = Some(
                "Active repository does not have a GitHub, GitLab, or Azure DevOps remote"
                    .to_string(),
            );
            cx.notify();
            return;
        };
        let Some(pat) = self.require_provider_pat(hosted.provider, cx) else {
            return;
        };

        let provider = hosted.provider;
        let provider_label = provider.label();
        let owner = hosted.owner;
        let repo = hosted.repo;
        self.status_error = None;
        self.status_notice = Some(format!(
            "Loading open {provider_label} PRs/MRs for {owner}/{repo}..."
        ));
        cx.notify();

        let owner_bg = owner.clone();
        let repo_bg = repo.clone();
        let bg_task = cx.background_executor().spawn(async move {
            provider_for(provider).list_pull_requests(&pat, &owner_bg, &repo_bg)
        });

        cx.spawn(async move |this, cx| {
            let outcome = bg_task.await;
            let _ = this.update(cx, |shell, cx| {
                match outcome {
                    Ok(prs) => {
                        let count = prs.len();
                        shell.workspace.set_active_pull_requests(prs);
                        shell.status_error = None;
                        shell.status_notice = Some(format!(
                            "Loaded {count} open {provider_label} PR/MR(s) for {owner}/{repo}"
                        ));
                    }
                    Err(CoreError::AuthenticationRequired { host }) => {
                        shell.status_error = Some(format!(
                            "{provider_label} rejected the stored PAT for '{host}' — please update it"
                        ));
                        shell.active_modal = Some(ActiveModal::PatCredentials {
                            host,
                            username: "x-access-token".to_string(),
                            token: Zeroizing::new(String::new()),
                            active_field: 2,
                        });
                    }
                    Err(err) => {
                        shell.status_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn submit_create_pr_modal(&mut self, cx: &mut Context<Self>) {
        let Some(ActiveModal::CreatePullRequest {
            title,
            body,
            base_branch,
            draft,
            ..
        }) = self.active_modal.clone()
        else {
            return;
        };
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let Some(hosted) = session.hosted_repo() else {
            self.status_error = Some(
                "Active repository does not have a GitHub, GitLab, or Azure DevOps remote"
                    .to_string(),
            );
            cx.notify();
            return;
        };
        let head_branch = session.tab.active_branch.clone();
        if title.trim().is_empty() || base_branch.trim().is_empty() {
            self.status_error =
                Some("Pull Request title and base branch are required".to_string());
            cx.notify();
            return;
        }
        let provider = hosted.provider;
        let provider_label = provider.label();
        let owner = hosted.owner;
        let repo = hosted.repo;
        let Some(pat) = self.require_provider_pat(provider, cx) else {
            return;
        };

        let body_opt = (!body.trim().is_empty()).then(|| body.trim().to_string());
        let input = CreatePullRequestInput {
            title: title.trim().to_string(),
            body: body_opt,
            head_branch,
            base_branch: base_branch.trim().to_string(),
            draft,
        };

        self.active_modal = None;
        self.status_error = None;
        self.status_notice = Some(format!(
            "Creating {provider_label} PR/MR in {owner}/{repo}..."
        ));
        cx.notify();

        let owner_bg = owner.clone();
        let repo_bg = repo.clone();
        let bg_task = cx.background_executor().spawn(async move {
            provider_for(provider).create_pull_request(&pat, &owner_bg, &repo_bg, &input)
        });

        cx.spawn(async move |this, cx| {
            let outcome = bg_task.await;
            let _ = this.update(cx, |shell, cx| {
                match outcome {
                    Ok(pr) => {
                        let pr_num = pr.number;
                        if let Some(session) = shell.workspace.active_tab_mut() {
                            session.pull_requests.insert(0, pr);
                            session.selected_commit_index = None;
                            session.clear_inline_diff();
                            session.selected_pr_number = Some(pr_num);
                        }
                        shell.status_error = None;
                        shell.status_notice = Some(format!(
                            "Created {provider_label} #{pr_num} in {owner}/{repo}"
                        ));
                    }
                    Err(CoreError::AuthenticationRequired { host }) => {
                        shell.status_error = Some(format!(
                            "{provider_label} rejected the stored PAT for '{host}' — please update it"
                        ));
                        shell.active_modal = Some(ActiveModal::PatCredentials {
                            host,
                            username: "x-access-token".to_string(),
                            token: Zeroizing::new(String::new()),
                            active_field: 2,
                        });
                    }
                    Err(err) => {
                        shell.status_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_checkout_pr(&mut self, pr_number: u64, cx: &mut Context<Self>) {
        let Some(session) = self.workspace.active_tab() else {
            return;
        };
        let provider = session
            .hosted_repo()
            .map(|h| h.provider)
            .unwrap_or(HostingProviderKind::GitHub);
        let remote_name = session
            .primary_remote_name()
            .unwrap_or_else(|| "origin".to_string());
        let repo_path = session.tab.root_path.clone();

        self.status_error = None;
        self.status_notice = Some(format!("Fetching & checking out #{pr_number}..."));
        cx.notify();

        let bg_task = cx.background_executor().spawn(async move {
            checkout_hosted_pr(&repo_path, &remote_name, provider, pr_number)
        });

        cx.spawn(async move |this, cx| {
            let outcome = bg_task.await;
            let _ = this.update(cx, |shell, cx| {
                match outcome {
                    Ok(local_branch) => {
                        shell.workspace.refresh_active();
                        shell.status_error = None;
                        shell.status_notice =
                            Some(format!("Checked out #{pr_number} on '{local_branch}'"));
                    }
                    Err(err) => {
                        shell.status_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_merge_pr(
        &mut self,
        pr_number: u64,
        method: PullRequestMergeMethod,
        cx: &mut Context<Self>,
    ) {
        let Some(hosted) = self.workspace.active_tab().and_then(|s| s.hosted_repo()) else {
            return;
        };
        let provider = hosted.provider;
        let provider_label = provider.label();
        let owner = hosted.owner;
        let repo = hosted.repo;
        let Some(pat) = self.require_provider_pat(provider, cx) else {
            return;
        };

        self.status_error = None;
        self.status_notice = Some(format!(
            "Merging {provider_label} #{pr_number} ({method:?})..."
        ));
        cx.notify();

        let owner_bg = owner.clone();
        let repo_bg = repo.clone();
        let bg_task = cx.background_executor().spawn(async move {
            provider_for(provider).merge_pull_request(&pat, &owner_bg, &repo_bg, pr_number, method)
        });

        cx.spawn(async move |this, cx| {
            let outcome = bg_task.await;
            let _ = this.update(cx, |shell, cx| {
                match outcome {
                    Ok(()) => {
                        if let Some(session) = shell.workspace.active_tab_mut() {
                            session.pull_requests.retain(|p| p.number != pr_number);
                            if session.selected_pr_number == Some(pr_number) {
                                session.selected_pr_number = None;
                            }
                        }
                        shell.status_error = None;
                        shell.status_notice = Some(format!(
                            "Merged {provider_label} #{pr_number} in {owner}/{repo}"
                        ));
                    }
                    Err(CoreError::AuthenticationRequired { host }) => {
                        shell.status_error = Some(format!(
                            "{provider_label} rejected the stored PAT for '{host}' — please update it"
                        ));
                        shell.active_modal = Some(ActiveModal::PatCredentials {
                            host,
                            username: "x-access-token".to_string(),
                            token: Zeroizing::new(String::new()),
                            active_field: 2,
                        });
                    }
                    Err(err) => {
                        shell.status_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // --- Hito 3.2: Visual 3-Way Conflict Resolver Handlers ---

    pub fn open_next_conflict(&mut self, cx: &mut Context<Self>) {
        match self.workspace.open_next_conflict_active() {
            Ok(Some(path)) => {
                self.status_error = None;
                self.status_notice = Some(format!("Resolving conflicts in '{}'", path.display()));
            }
            Ok(None) => {
                self.status_error = None;
                self.status_notice = Some("No conflicted files remain".to_string());
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn resolve_conflict_block(
        &mut self,
        conflict_index: usize,
        choice: ConflictResolutionChoice,
        cx: &mut Context<Self>,
    ) {
        match self
            .workspace
            .resolve_conflict_block_active(conflict_index, choice)
        {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn resolve_all_conflicts(
        &mut self,
        choice: ConflictResolutionChoice,
        cx: &mut Context<Self>,
    ) {
        match self.workspace.resolve_all_conflict_blocks_active(choice) {
            Ok(()) => self.status_error = None,
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn checkout_conflict_side(&mut self, ours: bool, cx: &mut Context<Self>) {
        let side_label = if ours { "Current (--ours)" } else { "Incoming (--theirs)" };
        match self.workspace.checkout_conflict_side_active(ours) {
            Ok(Some(next_path)) => {
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Applied {side_label} & staged — next conflict: '{}'",
                    next_path.display()
                ));
            }
            Ok(None) => {
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Applied {side_label} & staged — all conflicts resolved!"
                ));
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub fn mark_conflict_resolved(&mut self, cx: &mut Context<Self>) {
        match self.workspace.mark_conflict_resolved_active() {
            Ok(Some(next_path)) => {
                self.status_error = None;
                self.status_notice = Some(format!(
                    "Marked resolved & staged — next conflict: '{}'",
                    next_path.display()
                ));
            }
            Ok(None) => {
                self.status_error = None;
                self.status_notice =
                    Some("All conflicts resolved & staged! Click Continue to finish.".to_string());
            }
            Err(err) => self.status_error = Some(err.to_string()),
        }
        cx.notify();
    }

    // --- Hito 3.1: Global Shortcuts, Command Palette (Ctrl+K) & DAG Commit Search (Ctrl+F) ---

    pub fn handle_global_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if self.startup_splash.is_some()
            && matches!(key, "escape" | "space" | "enter")
        {
            self.dismiss_startup_splash(cx);
            return;
        }
        if key == "escape" && self.theme_menu_open {
            self.theme_menu_open = false;
            cx.notify();
            return;
        }
        let ctrl_or_cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        if ctrl_or_cmd && key.eq_ignore_ascii_case("k") {
            self.open_command_palette(window, cx);
        } else if ctrl_or_cmd && key.eq_ignore_ascii_case("f") {
            self.open_commit_search(window, cx);
        }
    }

    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.active_modal = Some(ActiveModal::CommandPalette {
            query: String::new(),
            selected_index: 0,
        });
        self.modal_focus.focus(window, cx);
        cx.notify();
    }

    pub fn execute_palette_action(
        &mut self,
        action: CommandAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_modal = None;
        match action {
            CommandAction::Fetch => self.trigger_fetch(cx),
            CommandAction::Pull => self.trigger_pull(cx),
            CommandAction::Push => self.trigger_push(cx),
            CommandAction::RefreshRepo => self.refresh_active_repo(cx),
            CommandAction::Undo => self.trigger_undo(cx),
            CommandAction::Redo => self.trigger_redo(cx),
            CommandAction::StashPush => self.trigger_stash_push(cx),
            CommandAction::StashPopLatest => self.trigger_stash_pop(0, cx),
            CommandAction::OpenCreateBranch => self.open_create_branch_modal(window, cx),
            CommandAction::OpenRemotes => self.open_remotes_modal(window, cx),
            CommandAction::OpenGitHubWorkspace => self.open_github_workspace_modal(window, cx),
            CommandAction::OpenSshKeys => self.open_ssh_keys_modal(window, cx),
            CommandAction::OpenPatVault => self.open_pat_modal(None, window, cx),
            CommandAction::OpenCloneRepo => self.open_new_tab(window, cx),
            CommandAction::OpenLocalRepo => self.prompt_open_repository(cx),
            CommandAction::ToggleTheme => self.toggle_theme(cx),
            CommandAction::SetTheme(mode) => self.set_theme_mode(mode, cx),
            CommandAction::OpenCommitSearch => self.open_commit_search(window, cx),
            CommandAction::OpenNextConflict => self.open_next_conflict(cx),
            CommandAction::RefreshPullRequests => self.trigger_refresh_pull_requests(cx),
            CommandAction::OpenCreatePullRequest => self.open_create_pr_modal(window, cx),
            CommandAction::SwitchTab(idx) => self.select_tab(idx, cx),
            CommandAction::CheckoutBranch(name) => self.checkout_branch(&name, cx),
        }
        cx.notify();
    }

    pub fn open_commit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.focused_text_field = Some("commit_search");
        if let Some(session) = self.workspace.active_tab_mut() {
            session.clear_inline_diff();
            session.commit_search_open = true;
            self.commit_search_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn close_commit_search(&mut self, cx: &mut Context<Self>) {
        if self.focused_text_field == Some("commit_search") {
            self.focused_text_field = None;
        }
        self.text_cursors.clear_field("commit_search");
        if let Some(session) = self.workspace.active_tab_mut() {
            session.clear_commit_search();
            cx.notify();
        }
    }

    pub fn step_commit_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let next_idx = self
            .workspace
            .active_tab_mut()
            .and_then(|s| s.step_commit_search(forward));
        if let Some(commit_idx) = next_idx {
            self.workspace.select_commit_active(commit_idx);
            self.graph_scroll_handle
                .scroll_to_item(commit_idx + 1, ScrollStrategy::Center);
            cx.notify();
        }
    }

    pub fn handle_commit_search_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        self.focused_text_field = Some("commit_search");
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close_commit_search(cx);
            return;
        }
        if key == "enter" {
            let forward = !event.keystroke.modifiers.shift;
            self.step_commit_search(forward, cx);
            return;
        }
        let clip = Self::read_clipboard_line(cx);
        let Some(mut next_q) = self
            .workspace
            .active_tab()
            .map(|s| s.commit_search_query.clone())
        else {
            return;
        };
        let prev_q = next_q.clone();
        match self.text_cursors.handle_key(
            "commit_search",
            &mut next_q,
            event,
            clip.as_deref(),
            false,
        ) {
            TextKeyOutcome::Changed => {
                if next_q != prev_q {
                    let first_match = self
                        .workspace
                        .active_tab_mut()
                        .and_then(|s| s.update_commit_search(next_q));
                    if let Some(commit_idx) = first_match {
                        self.workspace.select_commit_active(commit_idx);
                        self.graph_scroll_handle
                            .scroll_to_item(commit_idx + 1, ScrollStrategy::Center);
                    }
                }
                cx.notify();
            }
            TextKeyOutcome::CopyRequested => {
                cx.write_to_clipboard(ClipboardItem::new_string(next_q));
            }
            TextKeyOutcome::Unhandled => {}
        }
    }

    fn spawn_remote_job<F>(&mut self, label: String, is_push: bool, work: F, cx: &mut Context<Self>)
    where
        F: FnOnce(
                CancellationToken,
                Arc<dyn Fn(RemoteProgress) + Send + Sync>,
            ) -> Result<Option<PathBuf>, CoreError>
            + Send
            + 'static,
    {
        if self.remote_job.is_some() {
            return;
        }

        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new("Connecting to remote...".to_string()));
        self.status_error = None;
        self.status_notice = None;
        self.remote_job = Some(ActiveRemoteJob {
            label: label.clone(),
            progress: Arc::clone(&progress),
            cancel: Arc::clone(&cancel),
        });
        cx.notify();

        let worker_cancel = Arc::clone(&cancel);
        let worker_progress = Arc::clone(&progress);
        let bg_task = cx.background_executor().spawn(async move {
            let cb: Arc<dyn Fn(RemoteProgress) + Send + Sync> = Arc::new(move |p: RemoteProgress| {
                if let Ok(mut guard) = worker_progress.lock() {
                    *guard = p.phase;
                }
            });
            work(worker_cancel, cb)
        });

        // UI progress refresher while background Git operation runs.
        let ticker_cancel = Arc::clone(&cancel);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if ticker_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let still_running = this
                    .update(cx, |shell, cx| {
                        if shell.remote_job.is_some() {
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !still_running {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let outcome = bg_task.await;
            let _ = this.update(cx, |shell, cx| {
                shell.remote_job = None;
                match outcome {
                    Ok(Some(cloned_path)) => {
                        shell.open_repository_path(cloned_path, cx);
                        shell.status_notice = Some(format!("{label} completed"));
                    }
                    Ok(None) => {
                        if is_push {
                            shell
                                .workspace
                                .record_remote_push_barrier_active(label.clone());
                        }
                        shell.workspace.refresh_active();
                        shell.status_notice = Some(format!("{label} completed"));
                    }
                    Err(CoreError::AuthenticationRequired { host }) => {
                        shell.status_error = Some(format!(
                            "Authentication required for '{host}' — save an HTTPS PAT or verify ssh-agent"
                        ));
                        shell.active_modal = Some(ActiveModal::PatCredentials {
                            host,
                            username: "x-access-token".to_string(),
                            token: Zeroizing::new(String::new()),
                            active_field: 2,
                        });
                    }
                    Err(CoreError::HostKeyVerificationRequired { host, fingerprint }) => {
                        shell.active_modal = Some(ActiveModal::SshHostKeyPrompt {
                            host,
                            detail: fingerprint,
                        });
                    }
                    Err(CoreError::Cancelled) => {
                        shell.status_notice = Some(format!("{label} cancelled"));
                    }
                    Err(err) => {
                        shell.status_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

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

    fn render_remote_progress_banner(
        &self,
        theme: GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let job = self.remote_job.as_ref()?;
        let phase = job
            .progress
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "Working...".to_string());

        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_1p5()
                .bg(theme.accent_soft)
                .border_b_1()
                .border_color(theme.accent_primary)
                .text_xs()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(div().text_color(theme.text_primary).child(job.label.clone()))
                        .child(div().text_color(theme.text_secondary).child(phase)),
                )
                .child(
                    div()
                        .id("cancel-remote-job-btn")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .text_color(theme.git_deleted)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _win, cx| {
                            this.cancel_remote_job(cx);
                        }))
                        .child("Cancel"),
                ),
        )
    }

    fn render_notice_banner(
        &self,
        theme: GpuiTheme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let msg = self.status_notice.clone()?;
        Some(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_1()
                .bg(theme.bg_elevated)
                .border_b_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .child(div().text_color(theme.git_added).child(msg))
                .child(
                    div()
                        .id("dismiss-notice-btn")
                        .px_2()
                        .text_color(theme.text_muted)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _win, cx| {
                            this.status_notice = None;
                            cx.notify();
                        }))
                        .child("×"),
                ),
        )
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prefetch_active_tab_avatars(cx);
        let theme = self.resolved_theme();
        let win_size = window.viewport_size();

        let mut root = div()
            .id("nigito-shell-root")
            .track_focus(&self.root_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_global_key(event, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.handle_panel_resize_move(event, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.finish_panel_resize(cx);
                }),
            )
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .font_family(self.ui_font_family.clone())
            .bg(theme.bg_canvas)
            .text_color(theme.text_primary)
            .child(render_tab_bar(self, theme, cx))
            .child(render_toolbar(self, self.workspace.active_tab(), theme, cx));

        if let Some(in_prog_banner) = self.render_in_progress_banner(theme, cx) {
            root = root.child(in_prog_banner);
        }
        if let Some(progress_banner) = self.render_remote_progress_banner(theme, cx) {
            root = root.child(progress_banner);
        }
        if let Some(error_banner) = self.render_error_banner(theme, cx) {
            root = root.child(error_banner);
        }
        if let Some(notice_banner) = self.render_notice_banner(theme, cx) {
            root = root.child(notice_banner);
        }
        if let Some(security_banner) = self.render_security_banner(theme) {
            root = root.child(security_banner);
        }

        if !self.new_tab_open
            && let Some(session) = self.workspace.active_tab()
        {
            let left_w = self.workspace.left_panel_width();
            let right_w = self.workspace.right_panel_width();
            let resizing_left = self.resizing_panel == Some(ResizeTarget::Left);
            let resizing_right = self.resizing_panel == Some(ResizeTarget::Right);

            let center_pane = if let Some(ref conflict) = session.selected_conflict {
                render_conflict_viewport(conflict, theme, cx).into_any_element()
            } else if let (Some(diff), Some((_, source))) =
                (&session.selected_diff, &session.selected_diff_target)
            {
                render_diff_viewport(diff, source, session.diff_view_mode, theme, cx)
                    .into_any_element()
            } else {
                render_graph_viewport(self, session, theme, cx).into_any_element()
            };

            let left_resize_handle = div()
                .id("left-panel-resize-handle")
                .w(px(5.0))
                .flex_shrink_0()
                .h_full()
                .cursor_col_resize()
                .bg(if resizing_left {
                    theme.accent_primary
                } else {
                    theme.bg_canvas
                })
                .hover(move |s| s.bg(theme.accent_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, _win, cx| {
                        this.start_panel_resize(ResizeTarget::Left, cx);
                    }),
                );

            let right_resize_handle = div()
                .id("right-panel-resize-handle")
                .w(px(5.0))
                .flex_shrink_0()
                .h_full()
                .cursor_col_resize()
                .bg(if resizing_right {
                    theme.accent_primary
                } else {
                    theme.bg_canvas
                })
                .hover(move |s| s.bg(theme.accent_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, _win, cx| {
                        this.start_panel_resize(ResizeTarget::Right, cx);
                    }),
                );

            root = root.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(render_refs_sidebar(self, session, left_w, theme, cx))
                    .child(left_resize_handle)
                    .child(center_pane)
                    .child(right_resize_handle)
                    .child(render_inspector_panel(self, session, right_w, theme, cx)),
            );
        } else {
            root = root.child(render_welcome_view(self, theme, cx));
        }

        root = root.child(render_status_bar(
            &self.workspace,
            self.workspace.active_tab(),
            theme,
        ));

        if let Some(ref menu) = self.context_menu {
            let active_branch = self
                .workspace
                .active_tab()
                .map(|s| s.tab.active_branch.clone())
                .unwrap_or_else(|| "HEAD".to_string());
            root = root.child(render_commit_context_menu(
                menu,
                &active_branch,
                win_size,
                theme,
                cx,
            ));
        }

        if let Some(ref bmenu) = self.branch_context_menu {
            let active_branch = self
                .workspace
                .active_tab()
                .map(|s| s.tab.active_branch.clone())
                .unwrap_or_else(|| "HEAD".to_string());
            let hosted_repo = self
                .workspace
                .active_tab()
                .and_then(|s| s.hosted_repo());
            root = root.child(render_branch_context_menu(
                bmenu,
                &active_branch,
                hosted_repo.as_ref(),
                win_size,
                theme,
                cx,
            ));
        }

        if self.theme_menu_open {
            root = root.child(render_theme_dropdown(self, theme, cx));
        }

        if let Some(modal) = self.active_modal.clone() {
            root = root.child(render_active_modal(self, &modal, theme, cx));
        }

        if let Some(ref splash) = self.startup_splash {
            root = root.child(render_startup_splash(splash, theme, cx));
        }

        root
    }
}
