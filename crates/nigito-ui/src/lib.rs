//! Native GPUI presentation layer for NiGiTo (Linear / Zed aesthetic, Light & Dark themes).

pub mod shell;
pub mod theme;

use std::path::PathBuf;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use nigito_session::WorkspaceManager;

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
            ..Default::default()
        };

        let mut workspace = WorkspaceManager::new();
        for path in &initial_repos {
            if let Err(err) = workspace.open_local_repository(path) {
                tracing::warn!(path = %path.display(), error = %err, "skipping invalid initial repository");
            }
        }

        cx.open_window(options, |_, cx| {
            cx.new(|_| NiGiToShell::new(workspace))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
