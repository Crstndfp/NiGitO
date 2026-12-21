use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rgba,
};
use nigito_core::{
    CommitOid, HostingProviderKind, PullStrategy, PushMode, RefScope, RemoteTransport, ResetMode,
};
use nigito_session::{build_palette_commands, filter_palette_commands};
use zeroize::Zeroizing;

use crate::shell::NiGiToShell;
use crate::text_input::render_single_line_by_char_index;
use crate::theme::GpuiTheme;

/// Modal dialogs rendered in the Linear/Zed workspace overlay.
#[derive(Debug, Clone)]
pub enum ActiveModal {
    Clone {
        url: String,
        destination: String,
        active_field: u8,
    },
    CreateBranch {
        name: String,
        base_ref: String,
        base_picker_open: bool,
    },
    RenameBranch {
        old_name: String,
        new_name: String,
    },
    Remotes {
        new_name: String,
        new_url: String,
        active_field: u8,
    },
    PatCredentials {
        host: String,
        username: String,
        token: Zeroizing<String>,
        active_field: u8,
    },
    SshHostKeyPrompt {
        host: String,
        detail: String,
    },
    CreateBranchAt {
        name: String,
        target: CommitOid,
    },
    CreateTagAt {
        name: String,
        message: String,
        target: CommitOid,
        active_field: u8,
    },
    ConfirmHardReset {
        target: CommitOid,
        subject: String,
    },
    BranchDropAction {
        source_branch: String,
        target_label: String,
        target_ref: String,
    },
    SshKeys {
        new_key_name: String,
        comment: String,
        passphrase: Zeroizing<String>,
        test_host: String,
        active_field: u8,
    },
    GitHubWorkspace {
        provider: HostingProviderKind,
        azure_org: String,
        filter: String,
        active_field: u8,
    },
    CreatePullRequest {
        title: String,
        body: String,
        base_branch: String,
        draft: bool,
        active_field: u8,
    },
    CommandPalette {
        query: String,
        selected_index: usize,
    },
}

fn render_input_box_with_caret(
    modal_cursor: (usize, bool),
    id: &'static str,
    label: &'static str,
    value_display: String,
    placeholder: &'static str,
    _is_empty: bool,
    is_focused: bool,
    field_idx: u8,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(div().text_xs().text_color(theme.text_muted).child(label))
                .child(
                    div()
                        .id((id, 99usize))
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.bg_elevated)
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.select_modal_field(field_idx, window, cx);
                            this.paste_into_modal_field(cx);
                        }))
                        .child("Paste"),
                ),
        )
        .child(
            div()
                .id(id)
                .px_2p5()
                .py_1p5()
                .rounded_md()
                .bg(theme.bg_canvas)
                .border_1()
                .border_color(if is_focused {
                    theme.accent_primary
                } else {
                    theme.border_subtle
                })
                .text_xs()
                .overflow_hidden()
                .cursor_text()
                .on_click(cx.listener(move |this, _ev, window, cx| {
                    this.select_modal_field(field_idx, window, cx);
                }))
                .child(render_single_line_by_char_index(
                    &value_display,
                    placeholder,
                    modal_cursor.0,
                    is_focused,
                    modal_cursor.1,
                    theme,
                )),
        )
}

/// Renders the currently open modal card inside the main workspace container.
pub fn render_active_modal(
    shell: &NiGiToShell,
    modal: &ActiveModal,
    theme: GpuiTheme,
    cx: &mut Context<NiGiToShell>,
) -> impl IntoElement {
    let focus = shell.modal_focus_handle();
    let modal_cursor = shell.active_modal_cursor_char_state();

    let card_body = match modal {
        ActiveModal::Clone {
            url,
            destination,
            active_field,
        } => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child("Clone Remote Repository (SSH / HTTPS)"),
            )
            .child(render_input_box_with_caret(modal_cursor, 
                "clone-url-input",
                "REMOTE URL (git@host:org/repo.git or https://host/org/repo.git)",
                url.clone(),
                "https://github.com/org/repo.git",
                url.is_empty(),
                *active_field == 0,
                0,
                theme,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap_2()
                    .child(div().flex_1().child(render_input_box_with_caret(modal_cursor, 
                        "clone-dest-input",
                        "LOCAL DESTINATION DIRECTORY",
                        destination.clone(),
                        "/home/cflores/Sources/repos/my-repo",
                        destination.is_empty(),
                        *active_field == 1,
                        1,
                        theme,
                        cx,
                    )))
                    .child(
                        div()
                            .id("clone-browse-btn")
                            .px_2p5()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.bg_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(move |s| s.bg(theme.bg_hover))
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.prompt_clone_destination(cx);
                            }))
                            .child("Browse..."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(cancel_button(theme, cx))
                    .child(
                        div()
                            .id("clone-submit-btn")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.accent_primary)
                            .text_xs()
                            .text_color(theme.accent_text_on_solid)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.submit_clone_modal(cx);
                            }))
                            .child("Clone Repository"),
                    ),
            )
            .into_any_element(),

        ActiveModal::CreateBranch {
            name,
            base_ref,
            base_picker_open,
        } => {
            let mut branch_options: Vec<(String, RefScope, bool)> = shell
                .workspace()
                .active_tab()
                .map(|s| {
                    s.refs
                        .iter()
                        .filter(|r| matches!(r.scope, RefScope::Local | RefScope::Remote))
                        .map(|r| (r.name.clone(), r.scope, r.is_head))
                        .collect()
                })
                .unwrap_or_default();
            if branch_options.is_empty() && !base_ref.is_empty() {
                branch_options.push((base_ref.clone(), RefScope::Local, true));
            }
            let current_is_head = branch_options
                .iter()
                .any(|(b, _, is_h)| b == base_ref && *is_h);

            let mut picker_list = div()
                .id("create-branch-base-list")
                .flex()
                .flex_col()
                .gap_0p5()
                .max_h(px(180.0))
                .overflow_y_scroll()
                .p_1()
                .rounded_md()
                .bg(theme.bg_canvas)
                .border_1()
                .border_color(theme.border_strong);

            for (idx, (b_name, scope, is_head)) in branch_options.into_iter().enumerate() {
                let selected = b_name == *base_ref;
                let pick_name = b_name.clone();
                let prefix = if is_head {
                    "●"
                } else if scope == RefScope::Remote {
                    "☁"
                } else {
                    "⑂"
                };
                picker_list = picker_list.child(
                    div()
                        .id(("create-branch-base-opt", idx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(if selected {
                            theme.accent_soft
                        } else {
                            theme.bg_canvas
                        })
                        .hover(move |s| s.bg(theme.bg_hover))
                        .text_xs()
                        .text_color(if selected {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, win, cx| {
                            this.select_create_branch_base(pick_name.clone(), win, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(format!("{prefix} {b_name}")),
                        )
                        .when(selected, |el| {
                            el.child(div().text_color(theme.accent_primary).child("✓"))
                        }),
                );
            }

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child("Create & Checkout Branch"),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child("BASE BRANCH"),
                        )
                        .child(
                            div()
                                .id("create-branch-base-toggle")
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.bg_canvas)
                                .border_1()
                                .border_color(if *base_picker_open {
                                    theme.accent_primary
                                } else {
                                    theme.border_subtle
                                })
                                .hover(move |s| s.border_color(theme.border_strong))
                                .text_xs()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.toggle_create_branch_base_picker(cx);
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(if current_is_head {
                                            format!("● {base_ref} (current)")
                                        } else {
                                            format!("⑂ {base_ref}")
                                        }),
                                )
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child(if *base_picker_open { "▴" } else { "▾" }),
                                ),
                        )
                        .when(*base_picker_open, |el| el.child(picker_list)),
                )
                .child(render_input_box_with_caret(
                    modal_cursor,
                    "branch-name-input",
                    "NEW BRANCH NAME",
                    name.clone(),
                    "feature/my-new-branch",
                    name.is_empty(),
                    true,
                    0,
                    theme,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .child(cancel_button(theme, cx))
                        .child(
                            div()
                                .id("branch-submit-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.accent_primary)
                                .text_xs()
                                .text_color(theme.accent_text_on_solid)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.submit_create_branch_modal(cx);
                                }))
                                .child("Create Branch"),
                        ),
                )
                .into_any_element()
        }

        ActiveModal::RenameBranch { old_name, new_name } => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(format!("Rename Branch '{old_name}'")),
            )
            .child(render_input_box_with_caret(modal_cursor, 
                "rename-branch-input",
                "NEW BRANCH NAME",
                new_name.clone(),
                "feature/renamed-branch",
                new_name.is_empty(),
                true,
                0,
                theme,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(cancel_button(theme, cx))
                    .child(
                        div()
                            .id("rename-branch-submit-btn")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.accent_primary)
                            .text_xs()
                            .text_color(theme.accent_text_on_solid)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.submit_rename_branch_modal(cx);
                            }))
                            .child("Rename Branch"),
                    ),
            )
            .into_any_element(),

        ActiveModal::Remotes {
            new_name,
            new_url,
            active_field,
        } => {
            let remotes = shell
                .workspace()
                .active_tab()
                .map(|s| s.remotes.as_slice())
                .unwrap_or(&[]);
            let pull_strategy = shell
                .workspace()
                .active_tab()
                .map(|s| s.pull_strategy)
                .unwrap_or(PullStrategy::Rebase);
            let push_mode = shell
                .workspace()
                .active_tab()
                .map(|s| s.push_mode)
                .unwrap_or(PushMode::SetUpstream);

            let mut remote_rows = div().flex().flex_col().gap_1();
            if remotes.is_empty() {
                remote_rows = remote_rows.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("No remotes configured yet."),
                );
            } else {
                for (idx, rem) in remotes.iter().enumerate() {
                    let rem_name = rem.name.clone();
                    let badge = match rem.transport {
                        RemoteTransport::Ssh => "SSH",
                        RemoteTransport::Https => "HTTPS",
                        RemoteTransport::LocalPath => "LOCAL",
                        RemoteTransport::Unknown => "GIT",
                    };
                    remote_rows = remote_rows.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px_2p5()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.bg_canvas)
                            .border_1()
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
                                            .px_1p5()
                                            .rounded_sm()
                                            .bg(theme.accent_soft)
                                            .text_color(theme.text_primary)
                                            .child(badge),
                                    )
                                    .child(
                                        div()
                                            .text_color(theme.text_primary)
                                            .child(rem.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_color(theme.text_muted)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(rem.fetch_url.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("remove-remote-btn", idx))
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .text_color(theme.git_deleted)
                                    .hover(move |s| s.bg(theme.bg_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _ev, _win, cx| {
                                        this.remove_remote(&rem_name, cx);
                                    }))
                                    .child("Remove"),
                            ),
                    );
                }
            }

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child("Remotes & Pull / Push Policies"),
                )
                .child(remote_rows)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(div().w(px(120.0)).child(render_input_box_with_caret(modal_cursor, 
                            "remote-name-input",
                            "ALIAS",
                            new_name.clone(),
                            "origin",
                            new_name.is_empty(),
                            *active_field == 0,
                            0,
                            theme,
                            cx,
                        )))
                        .child(div().flex_1().child(render_input_box_with_caret(modal_cursor, 
                            "remote-url-input",
                            "SSH OR HTTPS URL",
                            new_url.clone(),
                            "git@github.com:org/repo.git",
                            new_url.is_empty(),
                            *active_field == 1,
                            1,
                            theme,
                            cx,
                        ))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .child(
                            div()
                                .id("add-remote-submit-btn")
                                .px_2p5()
                                .py_1()
                                .rounded_md()
                                .bg(theme.bg_elevated)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.submit_add_remote(cx);
                                }))
                                .child("+ Add Remote"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .text_xs()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(div().text_color(theme.text_muted).child("Pull Strategy:"))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_1()
                                        .child(strategy_pill(
                                            "pull-rebase",
                                            "Rebase",
                                            pull_strategy == PullStrategy::Rebase,
                                            theme,
                                            cx.listener(|this, _e, _w, cx| {
                                                this.set_pull_strategy(PullStrategy::Rebase, cx);
                                            }),
                                        ))
                                        .child(strategy_pill(
                                            "pull-merge",
                                            "Merge",
                                            pull_strategy == PullStrategy::Merge,
                                            theme,
                                            cx.listener(|this, _e, _w, cx| {
                                                this.set_pull_strategy(PullStrategy::Merge, cx);
                                            }),
                                        ))
                                        .child(strategy_pill(
                                            "pull-ff",
                                            "FF-Only",
                                            pull_strategy == PullStrategy::FastForwardOnly,
                                            theme,
                                            cx.listener(|this, _e, _w, cx| {
                                                this.set_pull_strategy(
                                                    PullStrategy::FastForwardOnly,
                                                    cx,
                                                );
                                            }),
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(div().text_color(theme.text_muted).child("Push Mode:"))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_1()
                                        .child(strategy_pill(
                                            "push-upstream",
                                            "Set Upstream",
                                            push_mode == PushMode::SetUpstream,
                                            theme,
                                            cx.listener(|this, _e, _w, cx| {
                                                this.set_push_mode(PushMode::SetUpstream, cx);
                                            }),
                                        ))
                                        .child(strategy_pill(
                                            "push-normal",
                                            "Normal",
                                            push_mode == PushMode::Normal,
                                            theme,
                                            cx.listener(|this, _e, _w, cx| {
                                                this.set_push_mode(PushMode::Normal, cx);
                                            }),
                                        ))
                                        .child(strategy_pill(
                                            "push-lease",
                                            "Force-With-Lease",
                                            push_mode == PushMode::ForceWithLease,
                                            theme,
                                            cx.listener(|this, _e, _w, cx| {
                                                this.set_push_mode(PushMode::ForceWithLease, cx);
                                            }),
                                        )),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .pt_2()
                        .child(cancel_button(theme, cx)),
                )
                .into_any_element()
        }

        ActiveModal::PatCredentials {
            host,
            username,
            token,
            active_field,
        } => {
            let masked_token = "•".repeat(token.chars().count());
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child("HTTPS Personal Access Token (OS Keyring Vault)"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child("Stored in KWallet / Secret Service (never in .git/config or URLs) and injected via ephemeral 0700 Unix-socket GIT_ASKPASS."),
                )
                .child(render_input_box_with_caret(modal_cursor, 
                    "pat-host-input",
                    "HTTPS HOSTNAME",
                    host.clone(),
                    "github.com (or dev.azure.com, gitlab.com)",
                    host.is_empty(),
                    *active_field == 0,
                    0,
                    theme,
                    cx,
                ))
                .child(render_input_box_with_caret(modal_cursor, 
                    "pat-user-input",
                    "USERNAME (leave empty for universal 'x-access-token')",
                    username.clone(),
                    "x-access-token",
                    username.is_empty(),
                    *active_field == 1,
                    1,
                    theme,
                    cx,
                ))
                .child(render_input_box_with_caret(modal_cursor, 
                    "pat-token-input",
                    "PERSONAL ACCESS TOKEN (MASKED)",
                    masked_token,
                    "Click Paste or Ctrl+V to enter PAT",
                    token.is_empty(),
                    *active_field == 2,
                    2,
                    theme,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .pt_2()
                        .child(
                            div()
                                .id("pat-delete-btn")
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.bg_elevated)
                                .text_xs()
                                .text_color(theme.git_deleted)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.delete_pat_from_modal(cx);
                                }))
                                .child("Delete Stored PAT"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(cancel_button(theme, cx))
                                .child(
                                    div()
                                        .id("pat-save-btn")
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(theme.accent_primary)
                                        .text_xs()
                                        .text_color(theme.accent_text_on_solid)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _ev, _win, cx| {
                                            this.submit_pat_modal(cx);
                                        }))
                                        .child("Save to Keyring"),
                                ),
                        ),
                )
                .into_any_element()
        }

        ActiveModal::SshHostKeyPrompt { host, detail } => {
            let trust_host = host.clone();
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.git_warning)
                        .child(format!("Untrusted SSH Host Key: {host}")),
                )
                .child(
                    div()
                        .p_2p5()
                        .rounded_md()
                        .bg(theme.bg_canvas)
                        .border_1()
                        .border_color(theme.git_warning)
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(detail.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("StrictHostKeyChecking blocked an unknown or changed server fingerprint. Only trust this host if you recognize it."),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .child(cancel_button(theme, cx))
                        .child(
                            div()
                                .id("ssh-trust-host-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.git_warning)
                                .text_xs()
                                .text_color(theme.bg_canvas)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.trust_ssh_host(&trust_host, cx);
                                }))
                                .child("Trust Host & Add to known_hosts"),
                        ),
                )
                .into_any_element()
        }

        ActiveModal::CreateBranchAt { name, target } => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(format!("Create & Checkout Branch at {}", target.short())),
            )
            .child(render_input_box_with_caret(modal_cursor, 
                "branch-at-name-input",
                "NEW BRANCH NAME",
                name.clone(),
                "feature/from-commit",
                name.is_empty(),
                true,
                0,
                theme,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(cancel_button(theme, cx))
                    .child(
                        div()
                            .id("branch-at-submit-btn")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.accent_primary)
                            .text_xs()
                            .text_color(theme.accent_text_on_solid)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.submit_create_branch_at_modal(cx);
                            }))
                            .child("Create & Checkout"),
                    ),
            )
            .into_any_element(),

        ActiveModal::CreateTagAt {
            name,
            message,
            target,
            active_field,
        } => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(format!("Create Tag at {}", target.short())),
            )
            .child(render_input_box_with_caret(modal_cursor, 
                "tag-name-input",
                "TAG NAME",
                name.clone(),
                "v0.2.0",
                name.is_empty(),
                *active_field == 0,
                0,
                theme,
                cx,
            ))
            .child(render_input_box_with_caret(modal_cursor, 
                "tag-msg-input",
                "ANNOTATION MESSAGE (optional — leave empty for lightweight tag)",
                message.clone(),
                "Release notes summary",
                message.is_empty(),
                *active_field == 1,
                1,
                theme,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(cancel_button(theme, cx))
                    .child(
                        div()
                            .id("tag-submit-btn")
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.accent_primary)
                            .text_xs()
                            .text_color(theme.accent_text_on_solid)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _ev, _win, cx| {
                                this.submit_create_tag_at_modal(cx);
                            }))
                            .child("Create Tag"),
                    ),
            )
            .into_any_element(),

        ActiveModal::ConfirmHardReset { target, subject } => {
            let reset_oid = target.clone();
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.git_deleted)
                        .child(format!("Confirm Hard Reset to {}", target.short())),
                )
                .child(
                    div()
                        .p_2p5()
                        .rounded_md()
                        .bg(theme.bg_canvas)
                        .border_1()
                        .border_color(theme.git_deleted)
                        .text_xs()
                        .text_color(theme.text_primary)
                        .child(subject.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child("Warning: `git reset --hard` discards all uncommitted staged and unstaged changes in tracked files. (Commit movement is recorded in reflog/UndoLedger)."),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .child(cancel_button(theme, cx))
                        .child(
                            div()
                                .id("confirm-hard-reset-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.git_deleted)
                                .text_xs()
                                .text_color(theme.accent_text_on_solid)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.close_modal(cx);
                                    this.trigger_reset_head(reset_oid.clone(), ResetMode::Hard, cx);
                                }))
                                .child("Reset --hard"),
                        ),
                )
                .into_any_element()
        }

        ActiveModal::BranchDropAction {
            source_branch,
            target_label,
            target_ref,
        } => {
            let active_branch = shell
                .workspace()
                .active_tab()
                .map(|s| s.tab.active_branch.clone())
                .unwrap_or_else(|| "HEAD".to_string());
            let src_for_merge = source_branch.clone();
            let tgt_for_rebase = target_ref.clone();

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(format!(
                            "Dropped '{}' onto '{}'",
                            source_branch, target_label
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(format!(
                            "Active checked-out branch is '{active_branch}'. Choose how to integrate:"
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .child(cancel_button(theme, cx))
                        .child(
                            div()
                                .id("drop-rebase-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.bg_elevated)
                                .border_1()
                                .border_color(theme.border_strong)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.close_modal(cx);
                                    this.trigger_rebase_onto(&tgt_for_rebase, cx);
                                }))
                                .child(format!("Rebase '{active_branch}' onto '{target_label}'")),
                        )
                        .child(
                            div()
                                .id("drop-merge-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.accent_primary)
                                .text_xs()
                                .text_color(theme.accent_text_on_solid)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                    this.close_modal(cx);
                                    this.trigger_merge_into_head(&src_for_merge, cx);
                                }))
                                .child(format!("Merge '{source_branch}' into '{active_branch}'")),
                        ),
                )
                .into_any_element()
        }

        ActiveModal::SshKeys {
            new_key_name,
            comment,
            passphrase,
            test_host,
            active_field,
        } => {
            let keys = shell.workspace().list_ssh_keys();
            let repo_bound = shell.workspace().active_repo_ssh_binding().cloned();
            let global_bound = shell.workspace().default_ssh_key().cloned();
            let has_active_repo = shell.workspace().active_tab().is_some();
            let masked_pass = "•".repeat(passphrase.chars().count());

            let mut key_rows = div()
                .id("ssh-keys-modal-scroll")
                .flex()
                .flex_col()
                .gap_1p5()
                .max_h(px(190.0))
                .overflow_y_scroll();

            if keys.is_empty() {
                key_rows = key_rows.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("No SSH keypairs found in ~/.config/nigito/ssh/ or ~/.ssh/."),
                );
            } else {
                for (idx, k) in keys.into_iter().enumerate() {
                    let is_repo_active = repo_bound.as_ref() == Some(&k.private_key_path);
                    let is_global_active = global_bound.as_ref() == Some(&k.private_key_path);
                    let pub_for_copy = k.public_key_openssh.clone();
                    let priv_for_repo = k.private_key_path.clone();
                    let priv_for_global = k.private_key_path.clone();
                    let del_name = k.name.clone();
                    let is_managed = k.is_managed;

                    key_rows = key_rows.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px_2p5()
                            .py_1p5()
                            .rounded_md()
                            .bg(theme.bg_canvas)
                            .border_1()
                            .border_color(if is_repo_active || is_global_active {
                                theme.accent_primary
                            } else {
                                theme.border_subtle
                            })
                            .text_xs()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .flex_1()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .px_1()
                                                    .rounded_sm()
                                                    .bg(theme.accent_soft)
                                                    .text_color(theme.text_primary)
                                                    .child(if is_managed {
                                                        "NiGiTo"
                                                    } else {
                                                        "~/.ssh"
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_color(theme.text_primary)
                                                    .child(k.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_color(theme.text_muted)
                                                    .child(k.algorithm),
                                            )
                                            .when(k.has_stored_passphrase, |el| {
                                                el.child(
                                                    div()
                                                        .text_color(theme.git_added)
                                                        .child("[Keyring]"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_color(theme.text_muted)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(k.fingerprint),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(("ssh-copy-pub", idx))
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(theme.bg_elevated)
                                            .hover(move |s| s.bg(theme.bg_hover))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                this.copy_text_to_clipboard(
                                                    pub_for_copy.clone(),
                                                    "Copied OpenSSH public key (.pub) to clipboard",
                                                    cx,
                                                );
                                            }))
                                            .child("Copy .pub"),
                                    )
                                    .when(has_active_repo, |el| {
                                        el.child(
                                            div()
                                                .id(("ssh-bind-repo", idx))
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(if is_repo_active {
                                                    theme.accent_primary
                                                } else {
                                                    theme.bg_elevated
                                                })
                                                .text_color(if is_repo_active {
                                                    theme.accent_text_on_solid
                                                } else {
                                                    theme.text_secondary
                                                })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                    let next = (!is_repo_active)
                                                        .then(|| priv_for_repo.clone());
                                                    this.bind_ssh_key_to_active_repo(next, cx);
                                                }))
                                                .child(if is_repo_active {
                                                    "✓ Repo"
                                                } else {
                                                    "Bind Repo"
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("ssh-bind-global", idx))
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(if is_global_active {
                                                theme.accent_primary
                                            } else {
                                                theme.bg_elevated
                                            })
                                            .text_color(if is_global_active {
                                                theme.accent_text_on_solid
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                let next = (!is_global_active)
                                                    .then(|| priv_for_global.clone());
                                                this.bind_global_ssh_key(next, cx);
                                            }))
                                            .child(if is_global_active {
                                                "✓ Global"
                                            } else {
                                                "Global"
                                            }),
                                    )
                                    .when(is_managed, |el| {
                                        el.child(
                                            div()
                                                .id(("ssh-del-key", idx))
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .text_color(theme.git_deleted)
                                                .hover(move |s| s.bg(theme.bg_hover))
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                    this.delete_managed_ssh_key(&del_name, cx);
                                                }))
                                                .child("×"),
                                        )
                                    }),
                            ),
                    );
                }
            }

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.text_primary)
                                .child("Integrated SSH Key Manager (ed25519 + OS Keyring)"),
                        )
                        .child(
                            div()
                                .id("ssh-use-agent-btn")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.bg_elevated)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.reset_ssh_to_system_agent(cx);
                                }))
                                .child("Use System ssh-agent"),
                        ),
                )
                .child(key_rows)
                .child(
                    // Test SSH Connection Row
                    div()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .child(div().flex_1().child(render_input_box_with_caret(modal_cursor, 
                            "ssh-test-host-input",
                            "TEST SSH HOST (uses bound key or ssh-agent)",
                            test_host.clone(),
                            "github.com",
                            test_host.is_empty(),
                            *active_field == 3,
                            3,
                            theme,
                            cx,
                        )))
                        .child(
                            div()
                                .id("ssh-test-conn-btn")
                                .px_3()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.bg_elevated)
                                .border_1()
                                .border_color(theme.border_strong)
                                .hover(move |s| s.bg(theme.bg_hover))
                                .text_xs()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.trigger_test_ssh_connection(cx);
                                }))
                                .child("Test SSH"),
                        ),
                )
                .child(
                    // Generate New ed25519 Keypair Form
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(div().flex_1().child(render_input_box_with_caret(modal_cursor, 
                                    "ssh-new-name-input",
                                    "NEW KEY FILENAME",
                                    new_key_name.clone(),
                                    "nigito_ed25519",
                                    new_key_name.is_empty(),
                                    *active_field == 0,
                                    0,
                                    theme,
                                    cx,
                                )))
                                .child(div().flex_1().child(render_input_box_with_caret(modal_cursor, 
                                    "ssh-comment-input",
                                    "COMMENT / EMAIL",
                                    comment.clone(),
                                    "dev@nigito",
                                    comment.is_empty(),
                                    *active_field == 1,
                                    1,
                                    theme,
                                    cx,
                                ))),
                        )
                        .child(render_input_box_with_caret(modal_cursor, 
                            "ssh-passphrase-input",
                            "OPTIONAL PASSPHRASE (MASKED — encrypted via 0700 socket & stored in Keyring)",
                            masked_pass,
                            "Leave empty for passwordless key, or enter passphrase",
                            passphrase.is_empty(),
                            *active_field == 2,
                            2,
                            theme,
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .pt_1()
                                .child(cancel_button(theme, cx))
                                .child(
                                    div()
                                        .id("ssh-generate-btn")
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(theme.accent_primary)
                                        .text_xs()
                                        .text_color(theme.accent_text_on_solid)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _ev, _win, cx| {
                                            this.submit_generate_ssh_key(cx);
                                        }))
                                        .child("+ Generate ed25519 Key"),
                                ),
                        ),
                )
                .into_any_element()
        }

        ActiveModal::GitHubWorkspace {
            provider,
            azure_org,
            filter,
            active_field,
        } => {
            let selected_provider = *provider;
            let provider_label = selected_provider.label();
            let repos_root = shell.default_repos_root();
            let query = filter.trim().to_ascii_lowercase();
            let all_repos = shell.workspace().github_workspace_repos();
            let filtered: Vec<_> = all_repos
                .iter()
                .filter(|r| {
                    query.is_empty()
                        || r.full_name.to_ascii_lowercase().contains(&query)
                        || r.description
                            .as_deref()
                            .is_some_and(|d| d.to_ascii_lowercase().contains(&query))
                })
                .collect();

            let mut repo_rows = div()
                .id("github-workspace-list-scroll")
                .flex()
                .flex_col()
                .gap_1p5()
                .max_h(px(300.0))
                .overflow_y_scroll();

            if all_repos.is_empty() {
                repo_rows = repo_rows.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(theme.bg_canvas)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(format!(
                            "Click '↻ Sync {provider_label}' to list repositories using your OS Keyring PAT ({}).",
                            selected_provider.host()
                        )),
                );
            } else if filtered.is_empty() {
                repo_rows = repo_rows.child(
                    div()
                        .p_3()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("No repositories match your filter."),
                );
            } else {
                for (idx, repo) in filtered.into_iter().enumerate() {
                    let local_path = repos_root.join(&repo.name);
                    let exists_locally = local_path.join(".git").exists();
                    let open_path = local_path.clone();
                    let ssh_url = repo.ssh_url.clone();
                    let https_url = repo.https_url.clone();
                    let clone_dest_ssh = local_path.clone();
                    let clone_dest_https = local_path;
                    let visibility_label = if repo.is_private { "Private" } else { "Public" };
                    let visibility_color = if repo.is_private {
                        theme.git_warning
                    } else {
                        theme.git_added
                    };

                    repo_rows = repo_rows.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_2p5()
                            .py_2()
                            .rounded_md()
                            .bg(theme.bg_canvas)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .flex_1()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_primary)
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(repo.full_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .px_1()
                                                    .rounded_sm()
                                                    .bg(theme.bg_elevated)
                                                    .text_xs()
                                                    .text_color(visibility_color)
                                                    .child(visibility_label),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_muted)
                                                    .child(repo.default_branch.clone()),
                                            ),
                                    )
                                    .when_some(repo.description.clone(), |el, desc| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.text_muted)
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(desc),
                                        )
                                    }),
                            )
                            .child(if exists_locally {
                                div()
                                    .id(("gh-open-repo-btn", idx))
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme.accent_primary)
                                    .text_xs()
                                    .text_color(theme.accent_text_on_solid)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _ev, _win, cx| {
                                        this.close_modal(cx);
                                        this.open_repository_path(open_path.clone(), cx);
                                    }))
                                    .child("Open Tab")
                                    .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(("gh-clone-ssh-btn", idx))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(theme.bg_elevated)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(move |s| s.bg(theme.bg_hover))
                                            .text_xs()
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                this.clone_github_repo_into_workspace(
                                                    ssh_url.clone(),
                                                    clone_dest_ssh.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child("Clone SSH"),
                                    )
                                    .child(
                                        div()
                                            .id(("gh-clone-https-btn", idx))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(theme.bg_elevated)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(move |s| s.bg(theme.bg_hover))
                                            .text_xs()
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _ev, _win, cx| {
                                                this.clone_github_repo_into_workspace(
                                                    https_url.clone(),
                                                    clone_dest_https.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child("Clone HTTPS"),
                                    )
                                    .into_any_element()
                            }),
                    );
                }
            }

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.text_primary)
                                .child("Hosting Workspace Synchronization"),
                        )
                        .child(
                            div()
                                .id("gh-sync-repos-btn")
                                .px_2p5()
                                .py_1()
                                .rounded_md()
                                .bg(theme.accent_primary)
                                .text_xs()
                                .text_color(theme.accent_text_on_solid)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.trigger_sync_github_workspace(cx);
                                }))
                                .child(format!("↻ Sync {provider_label}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .child(strategy_pill(
                            "ws-provider-github",
                            "GitHub",
                            selected_provider == HostingProviderKind::GitHub,
                            theme,
                            cx.listener(|this, _e, _w, cx| {
                                this.select_workspace_provider(HostingProviderKind::GitHub, cx);
                            }),
                        ))
                        .child(strategy_pill(
                            "ws-provider-gitlab",
                            "GitLab",
                            selected_provider == HostingProviderKind::GitLab,
                            theme,
                            cx.listener(|this, _e, _w, cx| {
                                this.select_workspace_provider(HostingProviderKind::GitLab, cx);
                            }),
                        ))
                        .child(strategy_pill(
                            "ws-provider-ado",
                            "Azure DevOps",
                            selected_provider == HostingProviderKind::AzureDevOps,
                            theme,
                            cx.listener(|this, _e, _w, cx| {
                                this.select_workspace_provider(HostingProviderKind::AzureDevOps, cx);
                            }),
                        )),
                )
                .when(selected_provider == HostingProviderKind::AzureDevOps, |el| {
                    el.child(render_input_box_with_caret(modal_cursor, 
                        "ado-org-input",
                        "AZURE DEVOPS ORGANIZATION (dev.azure.com/<org>)",
                        azure_org.clone(),
                        "my-organization",
                        azure_org.is_empty(),
                        *active_field == 1,
                        1,
                        theme,
                        cx,
                    ))
                })
                .child(render_input_box_with_caret(modal_cursor, 
                    "gh-workspace-filter-input",
                    "FILTER REPOSITORIES (clone target: ~/Sources/repos/<name>)",
                    filter.clone(),
                    "Type to filter by name or description...",
                    filter.is_empty(),
                    *active_field == 0,
                    0,
                    theme,
                    cx,
                ))
                .child(repo_rows)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .pt_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(format!(
                                    "{} repositories cached ({})",
                                    all_repos.len(),
                                    shell.workspace().workspace_provider().label()
                                )),
                        )
                        .child(cancel_button(theme, cx)),
                )
                .into_any_element()
        }

        ActiveModal::CreatePullRequest {
            title,
            body,
            base_branch,
            draft,
            active_field,
        } => {
            let head_branch = shell
                .workspace()
                .active_tab()
                .map(|s| s.tab.active_branch.clone())
                .unwrap_or_else(|| "HEAD".to_string());
            let is_draft = *draft;

            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(format!("Create Pull Request from '{head_branch}'")),
                )
                .child(render_input_box_with_caret(modal_cursor, 
                    "pr-base-branch-input",
                    "BASE BRANCH",
                    base_branch.clone(),
                    "develop",
                    base_branch.is_empty(),
                    *active_field == 0,
                    0,
                    theme,
                    cx,
                ))
                .child(render_input_box_with_caret(modal_cursor, 
                    "pr-title-input",
                    "PULL REQUEST TITLE",
                    title.clone(),
                    "feat: describe your changes",
                    title.is_empty(),
                    *active_field == 1,
                    1,
                    theme,
                    cx,
                ))
                .child(render_input_box_with_caret(modal_cursor, 
                    "pr-body-input",
                    "DESCRIPTION (optional)",
                    body.clone(),
                    "Summary of changes and testing notes...",
                    body.is_empty(),
                    *active_field == 2,
                    2,
                    theme,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .pt_2()
                        .child(
                            div()
                                .id("pr-draft-toggle-btn")
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(if is_draft {
                                    theme.accent_soft
                                } else {
                                    theme.bg_elevated
                                })
                                .border_1()
                                .border_color(if is_draft {
                                    theme.accent_primary
                                } else {
                                    theme.border_subtle
                                })
                                .text_xs()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _ev, _win, cx| {
                                    this.toggle_create_pr_draft(cx);
                                }))
                                .child(if is_draft {
                                    "[x] Draft Pull Request"
                                } else {
                                    "[ ] Draft Pull Request"
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(cancel_button(theme, cx))
                                .child(
                                    div()
                                        .id("pr-create-submit-btn")
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(theme.accent_primary)
                                        .text_xs()
                                        .text_color(theme.accent_text_on_solid)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _ev, _win, cx| {
                                            this.submit_create_pr_modal(cx);
                                        }))
                                        .child("Create Pull Request"),
                                ),
                        ),
                )
                .into_any_element()
        }

        ActiveModal::CommandPalette {
            query,
            selected_index,
        } => {
            let all_commands = build_palette_commands(shell.workspace());
            let filtered = filter_palette_commands(&all_commands, query);
            let clamped_selected = if filtered.is_empty() {
                0
            } else {
                (*selected_index).min(filtered.len() - 1)
            };

            let mut list = div()
                .id("command-palette-list")
                .flex()
                .flex_col()
                .gap_0p5()
                .max_h(px(320.0))
                .overflow_y_scroll();

            if filtered.is_empty() {
                list = list.child(
                    div()
                        .p_3()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("No matching commands."),
                );
            } else {
                for (idx, cmd) in filtered.into_iter().enumerate() {
                    let is_selected = idx == clamped_selected;
                    let action = cmd.action.clone();
                    list = list.child(
                        div()
                            .id(("palette-cmd-row", idx))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_2p5()
                            .py_1p5()
                            .rounded_md()
                            .bg(if is_selected {
                                theme.accent_soft
                            } else {
                                theme.bg_canvas
                            })
                            .border_1()
                            .border_color(if is_selected {
                                theme.accent_primary
                            } else {
                                theme.bg_canvas
                            })
                            .hover(move |s| s.bg(theme.bg_hover))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _ev, window, cx| {
                                this.execute_palette_action(action.clone(), window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(theme.bg_elevated)
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .child(cmd.category),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_primary)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(cmd.title.clone()),
                                    ),
                            )
                            .when_some(cmd.shortcut, |el, shortcut| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(theme.bg_elevated)
                                        .text_xs()
                                        .text_color(theme.text_secondary)
                                        .child(shortcut),
                                )
                            }),
                    );
                }
            }

            div()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.text_primary)
                                .child("Command Palette"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child("↑/↓ navigate · Enter run · Esc close"),
                        ),
                )
                .child(render_input_box_with_caret(modal_cursor, 
                    "command-palette-input",
                    "TYPE A COMMAND, BRANCH, OR TAB NAME",
                    query.clone(),
                    "e.g. fetch, pull, branch, theme, github, ssh...",
                    query.is_empty(),
                    true,
                    0,
                    theme,
                    cx,
                ))
                .child(list)
                .into_any_element()
        }
    };

    div()
        .id("modal-backdrop")
        .track_focus(&focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            this.handle_modal_key(event, window, cx);
        }))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .bg(rgba(0x0000_0088))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _win, cx| {
                this.close_modal(cx);
            }),
        )
        .child(
            div()
                .id("modal-dialog-card")
                .occlude()
                .w(px(560.0))
                .max_h(px(640.0))
                .overflow_y_scroll()
                .p_5()
                .rounded_lg()
                .bg(theme.bg_elevated)
                .border_1()
                .border_color(theme.border_strong)
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(card_body),
        )
}

fn cancel_button(theme: GpuiTheme, cx: &mut Context<NiGiToShell>) -> impl IntoElement {
    div()
        .id("modal-close-btn")
        .px_3()
        .py_1p5()
        .rounded_md()
        .bg(theme.bg_elevated)
        .border_1()
        .border_color(theme.border_subtle)
        .hover(move |s| s.bg(theme.bg_hover))
        .text_xs()
        .text_color(theme.text_secondary)
        .cursor_pointer()
        .on_click(cx.listener(|this, _ev, _win, cx| {
            this.close_modal(cx);
        }))
        .child("Close")
}

fn strategy_pill(
    id: &'static str,
    label: &'static str,
    active: bool,
    theme: GpuiTheme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py_0p5()
        .rounded_sm()
        .bg(if active {
            theme.accent_primary
        } else {
            theme.bg_elevated
        })
        .text_color(if active {
            theme.accent_text_on_solid
        } else {
            theme.text_secondary
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
}
