use gpui::{IntoElement, ParentElement, Styled, div, px};
use nigito_session::TabSession;

use crate::theme::GpuiTheme;

/// Renders the compact Linear/Zed bottom status bar with repo path, security audit badge, and transport mode.
pub fn render_status_bar(active: Option<&TabSession>, theme: GpuiTheme) -> impl IntoElement {
    let left_label = active
        .map(|s| s.tab.root_path.display().to_string())
        .unwrap_or_else(|| "Ready — Open a local Git repository".to_string());

    let (audit_label, audit_color) = match active {
        Some(session) if !session.security_findings.is_empty() => (
            format!("Config Audit: {} warning(s)", session.security_findings.len()),
            theme.git_warning,
        ),
        Some(_) => ("Config Audit: OK".to_string(), theme.git_added),
        None => ("Security: Ready".to_string(), theme.text_muted),
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(26.0))
        .px_3()
        .bg(theme.bg_sidebar)
        .border_t_1()
        .border_color(theme.border_subtle)
        .text_xs()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(div().text_color(theme.text_muted).child(left_label))
                .child(div().text_color(audit_color).child(audit_label)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .text_color(theme.text_muted)
                .child("SSH / HTTPS (PAT)")
                .child("100%"),
        )
}
