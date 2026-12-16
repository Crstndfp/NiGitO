use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, Render,
    Rgba, StatefulInteractiveElement, Styled, Window, div, px,
};
use nigito_core::{CommitOid, HostedRepoRef, HostingProviderKind, RefScope, ResetMode};

use crate::shell::NiGiToShell;
use crate::theme::GpuiTheme;

/// Payload carried during native GPUI drag-and-drop of a branch pill or sidebar branch.
#[derive(Debug, Clone)]
pub struct DraggedBranch {
    pub branch_name: String,
    pub accent: Rgba,
    pub bg: Rgba,
    pub text: Rgba,
}

impl Render for DraggedBranch {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(self.bg)
            .border_1()
            .border_color(self.accent)
            .shadow_md()
            .text_xs()
            .text_color(self.text)
            .child(format!("⇄ {}", self.branch_name))
    }
}

/// State of the floating right-click context menu anchored over a sidebar `LOCAL` / `REMOTE` branch.
#[derive(Debug, Clone)]
pub struct BranchContextMenu {
    pub branch_name: String,
    pub scope: RefScope,
    pub is_head: bool,
    pub target: CommitOid,
    pub position: Point<Pixels>,
}

/// State of the floating right-click context menu anchored over the Commit DAG.
#[derive(Debug, Clone)]
pub struct CommitContextMenu {
    pub commit_idx: usize,
    pub oid: CommitOid,
    pub subject: String,
    pub local_branches: Vec<(String, bool)>,
    pub remote_branches: Vec<String>,
    pub tags: Vec<String>,
    pub position: Point<Pixels>,
}

fn menu_item(
    id: (&'static str, usize),
    label: String,
    accent_color: Option<Rgba>,
    theme: GpuiTheme,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .overflow_hidden()
        .px_2p5()
        .py_1()
        .rounded_sm()
        .hover(move |s| s.bg(theme.bg_hover))
        .text_xs()
        .text_color(accent_color.unwrap_or(theme.text_primary))
        .cursor_pointer()
        .on_click(on_click)
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(label),
        )
}

fn hosted_branch_url(hosted: &HostedRepoRef, branch_name: &str) -> String {
    let clean_branch = branch_name
        .split_once('/')
        .filter(|(prefix, _)| *prefix == "origin" || *prefix == "upstream")
        .map(|(_, rest)| rest)
        .unwrap_or(branch_name);
    match hosted.provider {
        HostingProviderKind::GitHub => {
            format!("https://github.com/{}/{}/tree/{clean_branch}", hosted.owner, hosted.repo)
        }
        HostingProviderKind::GitLab => {
            format!("https://gitlab.com/{}/{}/-/tree/{clean_branch}", hosted.owner, hosted.repo)
        }
        HostingProviderKind::AzureDevOps => format!(
            "https://dev.azure.com/{}/_git/{}?version=GB{clean_branch}",
            hosted.owner, hosted.repo
        ),
    }
}

/// Renders the floating Linear/Zed right-click context menu over the workspace.
pub fn render_commit_context_menu(
    menu: &CommitContextMenu,
    active_branch: &str,
    window_size: gpui::Size<Pixels>,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let menu_w = px(348.0);
    let max_x = (window_size.width - menu_w - px(12.0)).max(px(8.0));
    let max_y = (window_size.height - px(460.0)).max(px(8.0));
    let left = menu.position.x.min(max_x).max(px(8.0));
    let top = menu.position.y.min(max_y).max(px(8.0));

    let oid = menu.oid.clone();
    let short_oid = oid.short().to_string();
    let preferred_ref = menu
        .local_branches
        .first()
        .map(|(n, _)| n.clone())
        .or_else(|| menu.remote_branches.first().cloned())
        .unwrap_or_else(|| oid.as_str().to_string());
    let preferred_display = menu
        .local_branches
        .first()
        .map(|(n, _)| n.clone())
        .or_else(|| menu.remote_branches.first().cloned())
        .unwrap_or_else(|| short_oid.clone());

    let mut card = div()
        .id("dag-context-menu-card")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _win, cx| {
                cx.stop_propagation();
            }),
        )
        .on_mouse_down_out(cx.listener(|this, _ev, _win, cx| {
            this.close_context_menu(cx);
        }))
        .absolute()
        .left(left)
        .top(top)
        .w(menu_w)
        .max_h(px(520.0))
        .overflow_y_scroll()
        .p_1p5()
        .flex()
        .flex_col()
        .gap_0p5()
        .rounded_md()
        .bg(theme.bg_sidebar)
        .border_1()
        .border_color(theme.border_strong)
        .shadow_lg()
        .child(
            div()
                .px_2p5()
                .py_1()
                .border_b_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .text_color(theme.text_muted)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(format!("{short_oid} — {}", menu.subject)),
        );

    // Local branch checkout / rename / delete / copy actions on this commit
    for (idx, (branch_name, is_head)) in menu.local_branches.iter().enumerate() {
        let b_rename = branch_name.clone();
        let b_copy = branch_name.clone();
        if !*is_head {
            let b_checkout = branch_name.clone();
            let b_delete = branch_name.clone();
            let b_force_delete = branch_name.clone();
            card = card
                .child(menu_item(
                    ("ctx-checkout-branch", idx),
                    format!("Checkout '{branch_name}'"),
                    Some(theme.accent_primary),
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.checkout_branch(&b_checkout, cx);
                    }),
                ))
                .child(menu_item(
                    ("ctx-rename-branch", idx),
                    format!("Rename '{branch_name}'..."),
                    None,
                    theme,
                    cx.listener(move |this, _ev, window, cx| {
                        this.close_context_menu(cx);
                        this.open_rename_branch_modal(b_rename.clone(), window, cx);
                    }),
                ))
                .child(menu_item(
                    ("ctx-delete-branch", idx),
                    format!("Delete Branch '{branch_name}' (-d)"),
                    Some(theme.git_deleted),
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.delete_local_branch(&b_delete, cx);
                    }),
                ))
                .child(menu_item(
                    ("ctx-force-delete-branch", idx),
                    format!("Force Delete '{branch_name}' (-D)"),
                    Some(theme.git_deleted),
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.force_delete_local_branch(&b_force_delete, cx);
                    }),
                ));
        } else {
            card = card.child(menu_item(
                ("ctx-rename-head-branch", idx),
                format!("Rename '{branch_name}'..."),
                None,
                theme,
                cx.listener(move |this, _ev, window, cx| {
                    this.close_context_menu(cx);
                    this.open_rename_branch_modal(b_rename.clone(), window, cx);
                }),
            ));
        }
        card = card.child(menu_item(
            ("ctx-copy-branch-name", idx),
            format!("Copy Branch Name '{branch_name}'"),
            Some(theme.text_secondary),
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.copy_text_to_clipboard(b_copy.clone(), "Copied branch name to clipboard", cx);
            }),
        ));
    }

    // Remote branch checkout & remote delete actions on this commit
    for (idx, remote_branch) in menu.remote_branches.iter().enumerate() {
        let rb_checkout = remote_branch.clone();
        let rb_delete = remote_branch.clone();
        card = card
            .child(menu_item(
                ("ctx-checkout-remote-branch", idx),
                format!("Checkout Remote '{remote_branch}'"),
                Some(theme.accent_primary),
                theme,
                cx.listener(move |this, _ev, _win, cx| {
                    this.close_context_menu(cx);
                    this.checkout_remote_branch(&rb_checkout, cx);
                }),
            ))
            .child(menu_item(
                ("ctx-delete-remote-branch", idx),
                format!("Delete Remote '{remote_branch}'"),
                Some(theme.git_deleted),
                theme,
                cx.listener(move |this, _ev, _win, cx| {
                    this.close_context_menu(cx);
                    this.trigger_delete_remote_branch(&rb_delete, cx);
                }),
            ));
    }

    // Create Branch & Tag at this commit
    let oid_branch = oid.clone();
    let oid_tag = oid.clone();
    card = card
        .child(menu_item(
            ("ctx-create-branch", 0),
            format!("Create Branch at {short_oid}..."),
            None,
            theme,
            cx.listener(move |this, _ev, window, cx| {
                this.close_context_menu(cx);
                this.open_create_branch_at_modal(oid_branch.clone(), window, cx);
            }),
        ))
        .child(menu_item(
            ("ctx-create-tag", 0),
            format!("Create Tag at {short_oid}..."),
            None,
            theme,
            cx.listener(move |this, _ev, window, cx| {
                this.close_context_menu(cx);
                this.open_create_tag_at_modal(oid_tag.clone(), window, cx);
            }),
        ));

    for (idx, tag_name) in menu.tags.iter().enumerate() {
        let t_del = tag_name.clone();
        card = card.child(menu_item(
            ("ctx-delete-tag", idx),
            format!("Delete Tag '{tag_name}'"),
            Some(theme.git_deleted),
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.delete_tag(&t_del, cx);
            }),
        ));
    }

    // Divider
    card = card.child(div().my_0p5().h(px(1.0)).bg(theme.border_subtle));

    // Merge, Rebase, Cherry-Pick, Revert
    let merge_ref = preferred_ref.clone();
    let rebase_ref = preferred_ref;
    let oid_cherry = oid.clone();
    let oid_revert = oid.clone();
    card = card
        .child(menu_item(
            ("ctx-merge", 0),
            format!("Merge '{preferred_display}' into '{active_branch}'"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_merge_into_head(&merge_ref, cx);
            }),
        ))
        .child(menu_item(
            ("ctx-rebase", 0),
            format!("Rebase '{active_branch}' onto '{preferred_display}'"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_rebase_onto(&rebase_ref, cx);
            }),
        ))
        .child(menu_item(
            ("ctx-cherry-pick", 0),
            format!("Cherry-Pick {short_oid}"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_cherry_pick(oid_cherry.clone(), cx);
            }),
        ))
        .child(menu_item(
            ("ctx-revert", 0),
            format!("Revert Commit {short_oid}"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_revert_commit(oid_revert.clone(), cx);
            }),
        ));

    // Divider + Reset Soft / Mixed / Hard
    let oid_soft = oid.clone();
    let oid_mixed = oid.clone();
    let oid_hard = oid.clone();
    let subj_hard = menu.subject.clone();
    card = card
        .child(div().my_0p5().h(px(1.0)).bg(theme.border_subtle))
        .child(menu_item(
            ("ctx-reset-soft", 0),
            format!("Reset '{active_branch}' → Soft (keep staged)"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_reset_head(oid_soft.clone(), ResetMode::Soft, cx);
            }),
        ))
        .child(menu_item(
            ("ctx-reset-mixed", 0),
            format!("Reset '{active_branch}' → Mixed (keep unstaged)"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_reset_head(oid_mixed.clone(), ResetMode::Mixed, cx);
            }),
        ))
        .child(menu_item(
            ("ctx-reset-hard", 0),
            format!("Reset '{active_branch}' → Hard..."),
            Some(theme.git_warning),
            theme,
            cx.listener(move |this, _ev, window, cx| {
                this.close_context_menu(cx);
                this.open_confirm_hard_reset_modal(oid_hard.clone(), subj_hard.clone(), window, cx);
            }),
        ));

    // Divider + Copy SHA
    let sha_to_copy = oid.as_str().to_string();
    card.when(true, |el| {
        el.child(div().my_0p5().h(px(1.0)).bg(theme.border_subtle))
            .child(menu_item(
                ("ctx-copy-sha", 0),
                "Copy Full Commit SHA".to_string(),
                Some(theme.text_secondary),
                theme,
                cx.listener(move |this, _ev, _win, cx| {
                    this.close_context_menu(cx);
                    this.copy_text_to_clipboard(sha_to_copy.clone(), "Copied full commit SHA", cx);
                }),
            ))
    })
}

/// Renders the full, scrollable right-click context menu for a `LOCAL` or `REMOTE` branch in the Refs sidebar.
pub fn render_branch_context_menu(
    menu: &BranchContextMenu,
    active_branch: &str,
    hosted_repo: Option<&HostedRepoRef>,
    window_size: gpui::Size<Pixels>,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let menu_w = px(348.0);
    let max_x = (window_size.width - menu_w - px(12.0)).max(px(8.0));
    let max_y = (window_size.height - px(480.0)).max(px(8.0));
    let left = menu.position.x.min(max_x).max(px(8.0));
    let top = menu.position.y.min(max_y).max(px(8.0));

    let name = menu.branch_name.clone();
    let short_sha = menu.target.short().to_string();
    let scope_badge = match menu.scope {
        RefScope::Local => "LOCAL BRANCH",
        RefScope::Remote => "REMOTE BRANCH",
        RefScope::Tag => "TAG",
    };

    let mut card = div()
        .id("branch-context-menu-card")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _win, cx| {
                cx.stop_propagation();
            }),
        )
        .on_mouse_down_out(cx.listener(|this, _ev, _win, cx| {
            this.close_context_menu(cx);
        }))
        .absolute()
        .left(left)
        .top(top)
        .w(menu_w)
        .max_h(px(520.0))
        .overflow_y_scroll()
        .p_1p5()
        .flex()
        .flex_col()
        .gap_0p5()
        .rounded_md()
        .bg(theme.bg_sidebar)
        .border_1()
        .border_color(theme.border_strong)
        .shadow_lg()
        .child(
            div()
                .px_2p5()
                .py_1()
                .border_b_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .text_color(theme.text_muted)
                .overflow_hidden()
                .whitespace_nowrap()
                .child(format!("{scope_badge} · {name}")),
        );

    // 1. Remote sync actions (Pull / Push)
    if menu.scope == RefScope::Local && menu.is_head {
        card = card
            .child(menu_item(
                ("bctx-pull", 0),
                format!("⇣ Pull '{name}'"),
                Some(theme.accent_primary),
                theme,
                cx.listener(|this, _ev, _win, cx| {
                    this.close_context_menu(cx);
                    this.trigger_pull(cx);
                }),
            ))
            .child(menu_item(
                ("bctx-push", 0),
                format!("⇡ Push '{name}'"),
                None,
                theme,
                cx.listener(|this, _ev, _win, cx| {
                    this.close_context_menu(cx);
                    this.trigger_push(cx);
                }),
            ))
            .child(div().my_0p5().h(px(1.0)).bg(theme.border_subtle));
    }

    // 2. Tip commit & history actions (Create branch, Create tag, Reset, Revert)
    let oid_branch = menu.target.clone();
    let oid_tag = menu.target.clone();
    let oid_soft = menu.target.clone();
    let oid_mixed = menu.target.clone();
    let oid_hard = menu.target.clone();
    let oid_revert = menu.target.clone();
    let hard_subject = format!("Tip of {name} ({short_sha})");
    card = card
        .child(menu_item(
            ("bctx-create-branch-here", 0),
            format!("⑂ Create branch here ({short_sha})..."),
            None,
            theme,
            cx.listener(move |this, _ev, window, cx| {
                this.close_context_menu(cx);
                this.open_create_branch_at_modal(oid_branch.clone(), window, cx);
            }),
        ))
        .child(menu_item(
            ("bctx-create-tag-here", 0),
            format!("🏷 Create tag at {short_sha}..."),
            None,
            theme,
            cx.listener(move |this, _ev, window, cx| {
                this.close_context_menu(cx);
                this.open_create_tag_at_modal(oid_tag.clone(), window, cx);
            }),
        ))
        .child(menu_item(
            ("bctx-reset-soft", 0),
            format!("↺ Reset '{active_branch}' → Soft ({short_sha})"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_reset_head(oid_soft.clone(), ResetMode::Soft, cx);
            }),
        ))
        .child(menu_item(
            ("bctx-reset-mixed", 0),
            format!("↺ Reset '{active_branch}' → Mixed ({short_sha})"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_reset_head(oid_mixed.clone(), ResetMode::Mixed, cx);
            }),
        ))
        .child(menu_item(
            ("bctx-reset-hard", 0),
            format!("⚠ Reset '{active_branch}' → Hard ({short_sha})..."),
            Some(theme.git_warning),
            theme,
            cx.listener(move |this, _ev, window, cx| {
                this.close_context_menu(cx);
                this.open_confirm_hard_reset_modal(
                    oid_hard.clone(),
                    hard_subject.clone(),
                    window,
                    cx,
                );
            }),
        ))
        .child(menu_item(
            ("bctx-revert-tip", 0),
            format!("↶ Revert tip commit ({short_sha})"),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.trigger_revert_commit(oid_revert.clone(), cx);
            }),
        ));

    // 3. Hosting PR/MR shortcut when hosted on GitHub / GitLab / Azure DevOps
    if let Some(hosted) = hosted_repo {
        let pr_label = match hosted.provider {
            HostingProviderKind::GitLab => format!("⑂ Start Merge Request from '{name}'..."),
            _ => format!("⑂ Start Pull Request from '{name}'..."),
        };
        card = card
            .child(div().my_0p5().h(px(1.0)).bg(theme.border_subtle))
            .child(menu_item(
                ("bctx-start-pr", 0),
                pr_label,
                Some(theme.accent_primary),
                theme,
                cx.listener(|this, _ev, window, cx| {
                    this.close_context_menu(cx);
                    this.open_create_pr_modal(window, cx);
                }),
            ));
    }

    card = card.child(div().my_0p5().h(px(1.0)).bg(theme.border_subtle));

    // 4. Branch-specific management actions
    match menu.scope {
        RefScope::Local => {
            if !menu.is_head {
                let b_checkout = name.clone();
                card = card.child(menu_item(
                    ("bctx-checkout", 0),
                    format!("✓ Checkout '{name}'"),
                    Some(theme.accent_primary),
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.checkout_branch(&b_checkout, cx);
                    }),
                ));
            }

            let b_rename = name.clone();
            card = card.child(menu_item(
                ("bctx-rename", 0),
                format!("✎ Rename '{name}'..."),
                None,
                theme,
                cx.listener(move |this, _ev, window, cx| {
                    this.close_context_menu(cx);
                    this.open_rename_branch_modal(b_rename.clone(), window, cx);
                }),
            ));

            if !menu.is_head {
                let b_merge = name.clone();
                let b_rebase = name.clone();
                let b_del = name.clone();
                let b_force_del = name.clone();
                card = card
                    .child(menu_item(
                        ("bctx-merge", 0),
                        format!("⇄ Merge '{name}' into '{active_branch}'"),
                        None,
                        theme,
                        cx.listener(move |this, _ev, _win, cx| {
                            this.close_context_menu(cx);
                            this.trigger_merge_into_head(&b_merge, cx);
                        }),
                    ))
                    .child(menu_item(
                        ("bctx-rebase", 0),
                        format!("⇄ Rebase '{active_branch}' onto '{name}'"),
                        None,
                        theme,
                        cx.listener(move |this, _ev, _win, cx| {
                            this.close_context_menu(cx);
                            this.trigger_rebase_onto(&b_rebase, cx);
                        }),
                    ))
                    .child(menu_item(
                        ("bctx-delete", 0),
                        format!("× Delete '{name}' (-d)"),
                        Some(theme.git_deleted),
                        theme,
                        cx.listener(move |this, _ev, _win, cx| {
                            this.close_context_menu(cx);
                            this.delete_local_branch(&b_del, cx);
                        }),
                    ))
                    .child(menu_item(
                        ("bctx-force-delete", 0),
                        format!("× Force Delete '{name}' (-D)"),
                        Some(theme.git_deleted),
                        theme,
                        cx.listener(move |this, _ev, _win, cx| {
                            this.close_context_menu(cx);
                            this.force_delete_local_branch(&b_force_del, cx);
                        }),
                    ));
            }
        }
        RefScope::Remote => {
            let rb_checkout = name.clone();
            let rb_merge = name.clone();
            let rb_rebase = name.clone();
            let rb_delete = name.clone();
            card = card
                .child(menu_item(
                    ("bctx-remote-checkout", 0),
                    format!("✓ Checkout '{name}' as Local Branch"),
                    Some(theme.accent_primary),
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.checkout_remote_branch(&rb_checkout, cx);
                    }),
                ))
                .child(menu_item(
                    ("bctx-remote-merge", 0),
                    format!("⇄ Merge '{name}' into '{active_branch}'"),
                    None,
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.trigger_merge_into_head(&rb_merge, cx);
                    }),
                ))
                .child(menu_item(
                    ("bctx-remote-rebase", 0),
                    format!("⇄ Rebase '{active_branch}' onto '{name}'"),
                    None,
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.trigger_rebase_onto(&rb_rebase, cx);
                    }),
                ))
                .child(menu_item(
                    ("bctx-remote-delete", 0),
                    format!("× Delete Remote Branch '{name}'"),
                    Some(theme.git_deleted),
                    theme,
                    cx.listener(move |this, _ev, _win, cx| {
                        this.close_context_menu(cx);
                        this.trigger_delete_remote_branch(&rb_delete, cx);
                    }),
                ));
        }
        RefScope::Tag => {
            let t_del = name.clone();
            card = card.child(menu_item(
                ("bctx-tag-delete", 0),
                format!("× Delete Tag '{name}'"),
                Some(theme.git_deleted),
                theme,
                cx.listener(move |this, _ev, _win, cx| {
                    this.close_context_menu(cx);
                    this.delete_tag(&t_del, cx);
                }),
            ));
        }
    }

    // 5. Navigation & Copy actions
    let copy_name = name.clone();
    let copy_sha = menu.target.as_str().to_string();
    let jump_target = menu.target.clone();
    card = card
        .child(div().my_0p5().h(px(1.0)).bg(theme.border_subtle))
        .child(menu_item(
            ("bctx-jump-commit", 0),
            "Jump to Tip Commit in Graph".to_string(),
            None,
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.jump_to_commit(&jump_target, cx);
            }),
        ))
        .child(menu_item(
            ("bctx-copy-name", 0),
            "Copy Branch Name".to_string(),
            Some(theme.text_secondary),
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.copy_text_to_clipboard(copy_name.clone(), "Copied branch name to clipboard", cx);
            }),
        ))
        .child(menu_item(
            ("bctx-copy-sha", 0),
            format!("Copy Commit SHA ({short_sha})"),
            Some(theme.text_secondary),
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.copy_text_to_clipboard(copy_sha.clone(), "Copied commit SHA to clipboard", cx);
            }),
        ));

    if let Some(hosted) = hosted_repo {
        let link = hosted_branch_url(hosted, &name);
        card = card.child(menu_item(
            ("bctx-copy-link", 0),
            format!("Copy Link to Branch ({})", hosted.provider.label()),
            Some(theme.text_secondary),
            theme,
            cx.listener(move |this, _ev, _win, cx| {
                this.close_context_menu(cx);
                this.copy_text_to_clipboard(link.clone(), "Copied branch URL to clipboard", cx);
            }),
        ));
    }

    card
}
