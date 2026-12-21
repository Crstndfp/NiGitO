//! Native GPUI presentation layer for NiGiTo (Linear / Zed aesthetic, Light & Dark themes).

pub mod avatars;
pub mod conflict_view;
pub mod context_menu;
pub mod diff_view;
pub mod graph_view;
pub mod inspector;
pub mod modals;
pub mod refs_sidebar;
pub mod shell;
pub mod splash;
pub mod status_bar;
pub mod tab_bar;
pub mod text_input;
pub mod theme;
pub mod toolbar;
pub mod welcome;

use std::path::PathBuf;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use nigito_session::{JsonFileSettingsStore, SettingsStore, WorkspaceManager};

use crate::shell::NiGiToShell;

/// Boots the native GPUI desktop application on Wayland/X11 (Linux) or Metal (macOS).
pub fn launch_desktop_app(initial_repos: Vec<PathBuf>) {
    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("NiGiTo".into()),
                ..Default::default()
            }),
            app_id: Some("NiGiTo".into()),
            ..Default::default()
        };

        let settings_store = JsonFileSettingsStore::for_default_location();
        let persisted = settings_store.load();

        let mut workspace = WorkspaceManager::new();
        workspace.restore_from_settings(&persisted);

        for path in &initial_repos {
            if let Err(err) = workspace.open_local_repository(path) {
                tracing::warn!(path = %path.display(), error = %err, "skipping invalid initial repository");
            }
        }

        if let Err(err) = settings_store.save(&workspace.to_settings()) {
            tracing::warn!(error = %err, "failed to persist initial workspace settings");
        }

        cx.open_window(options, |_, cx| {
            cx.new(|cx| NiGiToShell::new(workspace, settings_store, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
