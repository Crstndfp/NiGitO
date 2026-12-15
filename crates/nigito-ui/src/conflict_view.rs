use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Rgba, StatefulInteractiveElement,
    Styled, div, px,
};
use nigito_core::{ConflictBlock, ConflictFile, ConflictResolutionChoice, ConflictSegment};

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

const MAX_CLEAN_PREVIEW_LINES: usize = 16;
const CLEAN_EDGE_LINES: usize = 6;

fn render_clean_code_line(lineno: u32, text: &str, theme: GpuiTheme) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .px_3()
        .py_0p5()
        .gap_2()
        .text_xs()
        .bg(theme.bg_canvas)
        .child(
            div()
                .w(px(40.0))
                .text_color(theme.text_muted)
                .child(lineno.to_string()),
        )
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_color(theme.text_secondary)
                .child(if text.is_empty() {
                    " ".to_string()
                } else {
                    text.to_string()
                }),
        )
}

fn render_clean_segment(
    start_line: u32,
    lines: &[String],
    theme: GpuiTheme,
) -> impl IntoElement {
    let mut container = div().flex().flex_col();

    if lines.len() <= MAX_CLEAN_PREVIEW_LINES {
        for (offset, line) in lines.iter().enumerate() {
            container = container.child(render_clean_code_line(
                start_line + (offset as u32),
                line,
                theme,
            ));
        }
        return container;
    }

    for (offset, line) in lines.iter().take(CLEAN_EDGE_LINES).enumerate() {
        container = container.child(render_clean_code_line(
            start_line + (offset as u32),
            line,
            theme,
        ));
    }

    let hidden = lines.len() - (CLEAN_EDGE_LINES * 2);
    container = container.child(
        div()
            .px_3()
            .py_1()
            .bg(theme.bg_sidebar)
            .border_y_1()
            .border_color(theme.border_subtle)
            .text_xs()
            .text_color(theme.text_muted)
            .child(format!("⋯ {hidden} unchanged lines ⋯")),
    );

    let tail_start_offset = lines.len() - CLEAN_EDGE_LINES;
    for (rel, line) in lines[tail_start_offset..].iter().enumerate() {
        let offset = tail_start_offset + rel;
        container = container.child(render_clean_code_line(
            start_line + (offset as u32),
            line,
            theme,
        ));
    }

    container
}

fn render_side_section(
    header_title: String,
    accent_color: Rgba,
    lines: &[String],
    empty_placeholder: &'static str,
    theme: GpuiTheme,
) -> impl IntoElement {
    let mut block = div()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(theme.border_subtle)
        .child(
            div()
                .px_3()
                .py_1()
                .bg(theme.bg_sidebar)
                .text_xs()
                .text_color(accent_color)
                .child(header_title),
        );

    if lines.is_empty() {
        block = block.child(
            div()
                .px_3()
                .py_1()
                .bg(theme.bg_canvas)
                .text_xs()
                .text_color(theme.text_muted)
                .child(empty_placeholder),
        );
    } else {
        for line in lines {
            block = block.child(
                div()
                    .px_3()
                    .py_0p5()
                    .bg(theme.bg_canvas)
                    .text_xs()
                    .text_color(theme.text_primary)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(if line.is_empty() {
                        " ".to_string()
                    } else {
                        line.clone()
                    }),
            );
        }
    }

    block
}

fn render_conflict_card(
    block: &ConflictBlock,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let idx = block.index;

    div()
        .mx_3()
        .my_2()
        .rounded_md()
        .overflow_hidden()
        .border_1()
        .border_color(theme.git_warning)
        .bg(theme.bg_elevated)
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_1p5()
                .bg(theme.bg_elevated)
                .text_xs()
                .child(
                    div()
                        .text_color(theme.git_warning)
                        .child(format!("Conflict #{} · line {}", idx + 1, block.start_line)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .id(("conflict-ours-btn", idx))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(theme.git_added)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_color(theme.git_added)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.resolve_conflict_block(
                                        idx,
                                        ConflictResolutionChoice::Ours,
                                        cx,
                                    );
                                }))
                                .child("Accept Current"),
                        )
                        .child(
                            div()
                                .id(("conflict-theirs-btn", idx))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(theme.accent_primary)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_color(theme.accent_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.resolve_conflict_block(
                                        idx,
                                        ConflictResolutionChoice::Theirs,
                                        cx,
                                    );
                                }))
                                .child("Accept Incoming"),
                        )
                        .child(
                            div()
                                .id(("conflict-both-ours-btn", idx))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(theme.border_strong)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.resolve_conflict_block(
                                        idx,
                                        ConflictResolutionChoice::BothOursFirst,
                                        cx,
                                    );
                                }))
                                .child("Accept Both (Current → Incoming)"),
                        )
                        .child(
                            div()
                                .id(("conflict-both-theirs-btn", idx))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_color(theme.text_secondary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.resolve_conflict_block(
                                        idx,
                                        ConflictResolutionChoice::BothTheirsFirst,
                                        cx,
                                    );
                                }))
                                .child("Accept Both (Incoming → Current)"),
                        ),
                ),
        )
        .child(render_side_section(
            format!("Current (Ours) · <<<<<<< {}", block.ours_label),
            theme.git_added,
            &block.ours_lines,
            "(empty — no lines on Current side)",
            theme,
        ))
        .when_some(block.base_lines.as_ref(), |el, base_lines| {
            let base_lbl = block.base_label.as_deref().unwrap_or("base");
            el.child(render_side_section(
                format!("Common Ancestor (Base) · ||||||| {base_lbl}"),
                theme.text_muted,
                base_lines,
                "(empty — no lines in Base ancestor)",
                theme,
            ))
        })
        .child(render_side_section(
            format!("Incoming (Theirs) · >>>>>>> {}", block.theirs_label),
            theme.accent_primary,
            &block.theirs_lines,
            "(empty — no lines on Incoming side)",
            theme,
        ))
}

/// Renders the center Visual Conflict Resolver (`Ours` / `Theirs` / `Both` + `diff3` + whole-file stage checkout).
pub fn render_conflict_viewport(
    conflict: &ConflictFile,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let path_label = conflict.path.display().to_string();
    let remaining = conflict.conflict_count();
    let can_mark_resolved = conflict.can_mark_resolved();
    let is_special = conflict.is_binary || !conflict.exists_on_disk;

    let (badge_label, badge_color) = if is_special {
        ("Unmerged (Binary / Delete Conflict)".to_string(), theme.git_warning)
    } else if remaining == 0 {
        ("0 Conflicts · Ready to Stage".to_string(), theme.git_added)
    } else {
        (format!("{remaining} Conflict(s) Remaining"), theme.git_deleted)
    };

    let header = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .min_h(px(36.0))
        .px_3()
        .py_1()
        .bg(theme.bg_panel)
        .border_b_1()
        .border_color(theme.border_subtle)
        .text_xs()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .overflow_hidden()
                .child(
                    div()
                        .id("conflict-back-graph-btn")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _win, cx| {
                            this.clear_diff(cx);
                        }))
                        .child("← Graph"),
                )
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .text_color(badge_color)
                        .child(badge_label),
                )
                .child(
                    div()
                        .text_color(theme.text_primary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(path_label),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .when(!is_special && remaining > 0, |el| {
                    el.child(
                        div()
                            .id("conflict-all-ours-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_color(theme.git_added)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.resolve_all_conflicts(ConflictResolutionChoice::Ours, cx);
                            }))
                            .child("All Current"),
                    )
                    .child(
                        div()
                            .id("conflict-all-theirs-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_color(theme.accent_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.resolve_all_conflicts(ConflictResolutionChoice::Theirs, cx);
                            }))
                            .child("All Incoming"),
                    )
                    .child(
                        div()
                            .id("conflict-all-both-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.resolve_all_conflicts(
                                    ConflictResolutionChoice::BothOursFirst,
                                    cx,
                                );
                            }))
                            .child("All Both"),
                    )
                })
                .child(
                    div()
                        .id("conflict-checkout-ours-btn")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _win, cx| {
                            this.checkout_conflict_side(true, cx);
                        }))
                        .child("Take --ours"),
                )
                .child(
                    div()
                        .id("conflict-checkout-theirs-btn")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _win, cx| {
                            this.checkout_conflict_side(false, cx);
                        }))
                        .child("Take --theirs"),
                )
                .when(can_mark_resolved, |el| {
                    el.child(
                        div()
                            .id("conflict-mark-resolved-btn")
                            .px_2p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.accent_primary)
                            .text_color(theme.accent_text_on_solid)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.mark_conflict_resolved(cx);
                            }))
                            .child("✓ Mark Resolved & Stage"),
                    )
                }),
        );

    let mut body = div()
        .id("conflict-resolver-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .overflow_y_scroll()
        .py_2();

    if is_special {
        let explanation = if !conflict.exists_on_disk {
            "This path was deleted on one side and modified or deleted on the other (Delete/Modify conflict). Choose whether to keep the Current (--ours) or Incoming (--theirs) state:"
        } else {
            "Binary file has conflicting versions in the Git index and cannot be merged line-by-line. Choose which side to check out and stage:"
        };
        body = body.child(
            div()
                .m_4()
                .p_4()
                .rounded_md()
                .bg(theme.bg_elevated)
                .border_1()
                .border_color(theme.git_warning)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_primary)
                        .child(explanation),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("special-conflict-ours-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(theme.git_added)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.git_added)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.checkout_conflict_side(true, cx);
                                }))
                                .child("Keep Current Side (--ours) & Stage"),
                        )
                        .child(
                            div()
                                .id("special-conflict-theirs-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(theme.accent_primary)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.accent_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.checkout_conflict_side(false, cx);
                                }))
                                .child("Keep Incoming Side (--theirs) & Stage"),
                        ),
                ),
        );
    } else {
        if can_mark_resolved {
            body = body.child(
                div()
                    .mx_3()
                    .mb_2()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(theme.bg_elevated)
                    .border_1()
                    .border_color(theme.git_added)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .child(
                        div()
                            .text_color(theme.git_added)
                            .child("All conflict blocks in this file are resolved. Stage it to mark as resolved in Git."),
                    )
                    .child(
                        div()
                            .id("conflict-banner-mark-resolved-btn")
                            .px_2p5()
                            .py_1()
                            .rounded_sm()
                            .bg(theme.accent_primary)
                            .text_color(theme.accent_text_on_solid)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.mark_conflict_resolved(cx);
                            }))
                            .child("✓ Mark Resolved & Stage"),
                    ),
            );
        }

        for seg in &conflict.segments {
            match seg {
                ConflictSegment::Clean { start_line, lines } => {
                    body = body.child(render_clean_segment(*start_line, lines, theme));
                }
                ConflictSegment::Conflict(block) => {
                    body = body.child(render_conflict_card(block, theme, cx));
                }
            }
        }
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .overflow_hidden()
        .bg(theme.bg_canvas)
        .child(header)
        .child(body)
}
