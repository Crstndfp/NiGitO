use gpui::{IntoElement, ParentElement, Styled, div, px};
use nigito_session::TabSession;

use crate::theme::GpuiTheme;

/// Renders the right contextual Inspector:
/// - `// WIP` mode: Unstaged / Staged file lists + Commit Composer (wired to `gix` status & diff in Hito 3).
/// - Historical Commit mode: full Commit Details (SHA, author, refs, parents, subject & body).
pub fn render_inspector_panel(session: &TabSession, theme: GpuiTheme) -> impl IntoElement {
    if let Some(commit) = session.selected_commit() {
        let refs_on_commit = session
            .refs_by_commit
            .get(&commit.oid)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let mut refs_row = div().flex().flex_row().flex_wrap().gap_1();
        for branch in refs_on_commit {
            refs_row = refs_row.child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(theme.accent_soft)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_primary)
                    .child(branch.name.clone()),
            );
        }

        let parents_label = if commit.parents.is_empty() {
            "Root commit (no parents)".to_string()
        } else {
            commit
                .parents
                .iter()
                .map(|p| p.short())
                .collect::<Vec<_>>()
                .join(", ")
        };

        return div()
            .flex()
            .flex_col()
            .w(px(340.0))
            .h_full()
            .p_3()
            .gap_3()
            .bg(theme.bg_panel)
            .border_l_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .pb_2()
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("COMMIT DETAILS"),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .text_xs()
                            .text_color(theme.text_primary)
                            .child(commit.oid.short().to_string()),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(commit.subject.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(
                        commit
                            .body_preview
                            .clone()
                            .unwrap_or_else(|| "No extended commit description.".to_string()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2p5()
                    .rounded_md()
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.text_muted)
                            .child(format!("Author: {} <{}>", commit.author.name, commit.author.email)),
                    )
                    .child(
                        div()
                            .text_color(theme.text_muted)
                            .child(format!("Parents: {parents_label}")),
                    )
                    .child(
                        div()
                            .text_color(theme.text_muted)
                            .child(format!("SHA: {}", commit.oid.as_str())),
                    ),
            )
            .child(refs_row)
            .child(
                div()
                    .mt_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child("Changed files & inline diff viewer arrive in Hito 3."),
            );
    }

    // // WIP Staging & Commit Composer mode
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
                        .child(format!(
                            "Working Tree on {} (Path | Tree)",
                            session.tab.active_branch
                        )),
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
