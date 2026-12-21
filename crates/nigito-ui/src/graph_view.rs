use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, BorderStyle, Bounds, Context, Corners, Edges, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, PathBuilder, Pixels,
    StatefulInteractiveElement, Styled, Window, canvas, div, img, point, px, quad, size,
    uniform_list,
};
use nigito_core::{BranchRef, RefScope};
use nigito_graph::GraphRow;
use nigito_session::TabSession;

use crate::avatars::{author_color_index, author_initials};
use crate::context_menu::DraggedBranch;
use crate::shell::NiGiToShell;
use crate::text_input::render_single_line_text;
use crate::theme::GpuiTheme;

/// Fixed uniform row height (in pixels) required by `uniform_list` for O(1) viewport virtualization.
pub const GRAPH_ROW_HEIGHT: f32 = 30.0;
const LANE_SPACING: f32 = 16.0;
const LANE_LEFT_PAD: f32 = 12.0;

#[inline]
fn lane_center_x(origin_x: Pixels, lane: usize) -> Pixels {
    origin_x + px(LANE_LEFT_PAD + (lane as f32) * LANE_SPACING)
}

#[inline]
fn graph_column_width(max_lanes: usize) -> f32 {
    let raw = LANE_LEFT_PAD * 2.0 + (max_lanes.saturating_sub(1) as f32) * LANE_SPACING + 12.0;
    raw.clamp(48.0, 224.0)
}

/// Paints the top `// WIP` virtual row's dashed connector into `HEAD` lane and hollow WIP node.
fn render_wip_graph_cell(
    head_lane: usize,
    head_color_index: usize,
    col_width: f32,
    theme: GpuiTheme,
) -> impl IntoElement {
    let connector_color = theme.lane_color(head_color_index);
    let node_border = theme.git_modified;
    let node_bg = theme.bg_canvas;

    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _cx| {
            let x = lane_center_x(bounds.origin.x, head_lane);
            let mid_y = bounds.origin.y + bounds.size.height * 0.5;
            let bottom_y = bounds.origin.y + bounds.size.height;

            // Dashed vertical line connecting // WIP down to the checked-out HEAD commit.
            let mut dash = PathBuilder::stroke(px(1.75)).dash_array(&[px(3.0), px(3.0)]);
            dash.move_to(point(x, mid_y + px(5.0)));
            dash.line_to(point(x, bottom_y));
            if let Ok(path) = dash.build() {
                window.paint_path(path, connector_color);
            }

            // Hollow WIP node circle.
            let r = px(5.0);
            let node_bounds = Bounds::centered_at(point(x, mid_y), size(r * 2.0, r * 2.0));
            window.paint_quad(quad(
                node_bounds,
                Corners::all(r),
                node_bg,
                Edges::all(px(2.0)),
                node_border,
                BorderStyle::Solid,
            ));
        },
    )
    .w(px(col_width))
    .h(px(GRAPH_ROW_HEIGHT))
}

/// Paints a single commit row's pass-through rails, incoming/outgoing cubic Bezier curves,
/// and anti-aliased commit node directly on GPU.
fn render_commit_graph_cell(row: GraphRow, col_width: f32, theme: GpuiTheme) -> impl IntoElement {
    let node_color = theme.lane_color(row.color_index);
    let halo_bg = theme.bg_canvas;

    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _cx| {
            let top_y = bounds.origin.y;
            let mid_y = bounds.origin.y + bounds.size.height * 0.5;
            let bottom_y = bounds.origin.y + bounds.size.height;
            let h = bounds.size.height;

            // 1. Uninterrupted vertical rails for parallel active branches.
            for rail in &row.pass_through_lanes {
                let x = lane_center_x(bounds.origin.x, rail.lane);
                let mut builder = PathBuilder::stroke(px(2.0));
                builder.move_to(point(x, top_y));
                builder.line_to(point(x, bottom_y));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, theme.lane_color(rail.color_index));
                }
            }

            // 2. Top-half incoming edges (row r-1 -> node center).
            for edge in &row.incoming_edges {
                let x_from = lane_center_x(bounds.origin.x, edge.from_lane);
                let x_to = lane_center_x(bounds.origin.x, edge.to_lane);
                let mut builder = PathBuilder::stroke(px(2.0));
                builder.move_to(point(x_from, top_y));
                if edge.from_lane == edge.to_lane {
                    builder.line_to(point(x_to, mid_y));
                } else {
                    builder.cubic_bezier_to(
                        point(x_to, mid_y),
                        point(x_from, top_y + h * 0.34),
                        point(x_to, top_y + h * 0.16),
                    );
                }
                if let Ok(path) = builder.build() {
                    window.paint_path(path, theme.lane_color(edge.color_index));
                }
            }

            // 3. Bottom-half outgoing edges (node center -> parent lanes in row r+1).
            for edge in &row.outgoing_edges {
                let x_from = lane_center_x(bounds.origin.x, edge.from_lane);
                let x_to = lane_center_x(bounds.origin.x, edge.to_lane);
                let mut builder = PathBuilder::stroke(px(2.0));
                builder.move_to(point(x_from, mid_y));
                if edge.from_lane == edge.to_lane {
                    builder.line_to(point(x_to, bottom_y));
                } else {
                    builder.cubic_bezier_to(
                        point(x_to, bottom_y),
                        point(x_from, top_y + h * 0.84),
                        point(x_to, top_y + h * 0.66),
                    );
                }
                if let Ok(path) = builder.build() {
                    window.paint_path(path, theme.lane_color(edge.color_index));
                }
            }

            // 4. Commit node circle (hollow ring for merge commits, solid filled dot for regular commits).
            let cx_node = lane_center_x(bounds.origin.x, row.lane);
            let r = if row.is_merge { px(5.25) } else { px(4.5) };
            let node_bounds = Bounds::centered_at(point(cx_node, mid_y), size(r * 2.0, r * 2.0));
            let (fill_color, border_color, border_w) = if row.is_merge {
                (halo_bg, node_color, px(2.0))
            } else {
                (node_color, halo_bg, px(1.5))
            };
            window.paint_quad(quad(
                node_bounds,
                Corners::all(r),
                fill_color,
                Edges::all(border_w),
                border_color,
                BorderStyle::Solid,
            ));
        },
    )
    .w(px(col_width))
    .h(px(GRAPH_ROW_HEIGHT))
}

/// Renders compact GitKraken/Linear-style branch & tag pills for a commit row (max 2 + `+N` badge).
/// Local & Remote branch pills are draggable onto other commits/branches to Merge or Rebase.
fn render_ref_pills(
    commit_idx: usize,
    refs: &[BranchRef],
    lane_color_index: usize,
    theme: GpuiTheme,
) -> impl IntoElement {
    let lane_accent = theme.lane_color(lane_color_index);
    let mut strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w(px(176.0))
        .overflow_hidden();

    for (pill_ix, branch) in refs.iter().take(2).enumerate() {
        let prefix = match branch.scope {
            RefScope::Local if branch.is_head => "✓ ",
            RefScope::Local => "",
            RefScope::Remote => "↗ ",
            RefScope::Tag => "# ",
        };
        let label = format!("{prefix}{}", branch.name);
        let pill_bg = if branch.is_head {
            theme.accent_soft
        } else {
            theme.bg_elevated
        };
        let pill_border = match branch.scope {
            RefScope::Local => lane_accent,
            RefScope::Remote => theme.border_strong,
            RefScope::Tag => theme.git_modified,
        };
        let text_color = if branch.is_head {
            theme.text_primary
        } else {
            theme.text_secondary
        };

        let is_draggable_branch = matches!(branch.scope, RefScope::Local | RefScope::Remote);
        let drag_payload = DraggedBranch {
            branch_name: branch.name.clone(),
            accent: pill_border,
            bg: theme.bg_sidebar,
            text: theme.text_primary,
        };

        let pill = div()
            .id(("graph-pill", commit_idx * 8 + pill_ix))
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .bg(pill_bg)
            .border_1()
            .border_color(pill_border)
            .text_xs()
            .text_color(text_color)
            .whitespace_nowrap()
            .when(is_draggable_branch, |el| {
                el.cursor_move().on_drag(drag_payload, |info, _pos, _win, cx| {
                    cx.new(|_| info.clone())
                })
            })
            .child(label);

        strip = strip.child(pill);
    }

    if refs.len() > 2 {
        strip = strip.child(
            div()
                .px_1()
                .py_0p5()
                .rounded_sm()
                .bg(theme.bg_elevated)
                .text_xs()
                .text_color(theme.text_muted)
                .child(format!("+{}", refs.len() - 2)),
        );
    }

    strip
}

/// Renders the center virtualized commit DAG viewport (`// WIP` + GPU `UniformList` of commits).
pub fn render_graph_viewport(
    shell: &NiGiToShell,
    session: &TabSession,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let total_items = 1 + session.commits.len();
    let loaded_commits = session.commits.len();
    let has_more = session.has_more_commits;
    let scroll_handle = shell.graph_scroll_handle();

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(30.0))
        .px_3()
        .border_b_1()
        .border_color(theme.border_subtle)
        .text_xs()
        .text_color(theme.text_muted)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(div().w(px(176.0)).child("BRANCH / TAG"))
                .child(div().w(px(graph_column_width(session.max_lanes()))).child("GRAPH"))
                .child("COMMIT MESSAGE"),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(format!("{loaded_commits} commits"))
                .when(has_more, |el| {
                    el.child(
                        div()
                            .id("load-more-commits-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(move |s| s.bg(theme.bg_hover).text_color(theme.text_primary))
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.load_more_commits(cx);
                            }))
                            .child("Load +500"),
                    )
                }),
        );

    let list = uniform_list(
        "commit-dag-list",
        total_items,
        cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
            let mut items = Vec::with_capacity(range.len());
            let Some(tab_session) = this.workspace().active_tab() else {
                return items;
            };
            let col_w = graph_column_width(tab_session.max_lanes());

            for row_ix in range {
                if row_ix == 0 {
                    // Virtual // WIP row
                    let is_selected = tab_session.selected_commit_index.is_none();
                    let head_lane = tab_session.head_lane();
                    let head_color = tab_session.head_color_index();
                    let wip_count = tab_session.tab.wip_count;

                    items.push(
                        div()
                            .id("graph-row-wip")
                            .flex()
                            .flex_row()
                            .items_center()
                            .h(px(GRAPH_ROW_HEIGHT))
                            .px_3()
                            .gap_3()
                            .bg(if is_selected {
                                theme.bg_active
                            } else {
                                theme.bg_canvas
                            })
                            .hover(move |s| s.bg(theme.bg_hover))
                            .border_b_1()
                            .border_color(theme.border_subtle)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.select_wip(cx);
                            }))
                            .child(div().w(px(176.0)))
                            .child(render_wip_graph_cell(head_lane, head_color, col_w, theme))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(theme.bg_elevated)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .text_xs()
                                            .text_color(theme.git_modified)
                                            .child("// WIP"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_secondary)
                                            .child(if wip_count == 0 {
                                                "Working tree clean".to_string()
                                            } else {
                                                format!("{wip_count} uncommitted file change(s)")
                                            }),
                                    ),
                            ),
                    );
                    continue;
                }

                let commit_idx = row_ix - 1;
                let (Some(commit), Some(graph_row)) = (
                    tab_session.commits.get(commit_idx),
                    tab_session.graph_rows.get(commit_idx),
                ) else {
                    continue;
                };

                let is_selected = tab_session.selected_commit_index == Some(commit_idx);
                let is_search_match = tab_session.is_commit_search_match(commit_idx);
                let row_refs = tab_session
                    .refs_by_commit
                    .get(&commit.oid)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);

                items.push(
                    div()
                        .id(("graph-row", commit_idx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(GRAPH_ROW_HEIGHT))
                        .px_3()
                        .gap_3()
                        .bg(if is_selected {
                            theme.bg_active
                        } else if is_search_match {
                            theme.accent_soft
                        } else {
                            theme.bg_canvas
                        })
                        .hover(move |s| s.bg(theme.bg_hover))
                        .drag_over::<DraggedBranch>(move |style, _dragged, _win, _cx| {
                            style.bg(theme.accent_soft)
                        })
                        .on_drop(cx.listener(move |this, dragged: &DraggedBranch, window, cx| {
                            this.handle_branch_drop_on_commit(
                                dragged.branch_name.clone(),
                                commit_idx,
                                window,
                                cx,
                            );
                        }))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, _win, cx| {
                            this.close_context_menu(cx);
                            this.select_commit(commit_idx, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, _win, cx| {
                                this.open_commit_context_menu(commit_idx, event.position, cx);
                            }),
                        )
                        .child(render_ref_pills(
                            commit_idx,
                            row_refs,
                            graph_row.color_index,
                            theme,
                        ))
                        .child(render_commit_graph_cell(graph_row.clone(), col_w, theme))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .flex_1()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.text_primary)
                                        .child(commit.subject.clone()),
                                )
                                .when_some(commit.body_preview.clone(), |el, preview| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .child(preview),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .child({
                                    if let Some(avatar_path) =
                                        this.avatar_path_for_email(&commit.author.email)
                                    {
                                        img(avatar_path.clone())
                                            .size(px(18.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .into_any_element()
                                    } else {
                                        let badge_bg =
                                            theme.lane_color(author_color_index(&commit.author.email));
                                        let initials = author_initials(&commit.author.name);
                                        div()
                                            .size(px(18.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .bg(badge_bg)
                                            .text_color(theme.bg_canvas)
                                            .text_xs()
                                            .child(initials)
                                            .into_any_element()
                                    }
                                })
                                .child(
                                    div()
                                        .w(px(108.0))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_color(theme.text_secondary)
                                        .child(commit.author.name.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(58.0))
                                        .text_color(theme.text_muted)
                                        .child(commit.oid.short().to_string()),
                                ),
                        ),
                );
            }

            items
        }),
    )
    .track_scroll(&scroll_handle)
    .flex_1()
    .size_full();

    let search_bar = session.commit_search_open.then(|| {
        let search_focus = shell.commit_search_focus_handle();
        let query = session.commit_search_query.clone();
        let is_empty = query.is_empty();
        let search_focused = shell.is_field_focused("commit_search");
        let (search_cursor, search_sel) = shell.text_cursor_state("commit_search", &query);
        let match_count = session.commit_search_matches.len();
        let counter_label = if is_empty {
            "Type to search commits".to_string()
        } else if match_count == 0 {
            "0 matches".to_string()
        } else {
            let pos = session.commit_search_cursor.map(|c| c + 1).unwrap_or(1);
            format!("{pos}/{match_count}")
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_1p5()
            .bg(theme.bg_elevated)
            .border_b_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .id("commit-search-input")
                    .track_focus(&search_focus)
                    .flex_1()
                    .px_2p5()
                    .py_1()
                    .rounded_md()
                    .bg(theme.bg_canvas)
                    .border_1()
                    .border_color(theme.accent_primary)
                    .text_xs()
                    .text_color(if is_empty {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .cursor_text()
                    .on_click(cx.listener(|this, _ev, window, cx| {
                        this.open_commit_search(window, cx);
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _win, cx| {
                        this.handle_commit_search_key(event, cx);
                    }))
                    .child(render_single_line_text(
                        &query,
                        false,
                        "Search commits by message, author, or SHA... (Enter: next, Esc: close)",
                        search_cursor,
                        search_focused,
                        search_sel,
                        theme,
                    )),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(counter_label),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("commit-search-prev-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_sidebar)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.step_commit_search(false, cx);
                            }))
                            .child("▲"),
                    )
                    .child(
                        div()
                            .id("commit-search-next-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(theme.bg_sidebar)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.step_commit_search(true, cx);
                            }))
                            .child("▼"),
                    )
                    .child(
                        div()
                            .id("commit-search-close-btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .hover(move |s| s.text_color(theme.text_primary))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.close_commit_search(cx);
                            }))
                            .child("×"),
                    ),
            )
    });

    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .overflow_hidden()
        .bg(theme.bg_canvas)
        .children(search_bar)
        .child(header)
        .child(list)
}
