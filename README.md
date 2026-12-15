# NiGiTo

A fast, secure, native desktop Git client built in **Rust** with **GPUI 0.3**, combining a 3-pane Git workflow (multi-repo tabs, GPU-virtualized commit DAG, refs/stash sidebar, staging & inline diff inspector) with a **Linear / Zed** visual aesthetic and **Light / Dark** themes.

## Phase 1 Capabilities

- **Multi-Repository Tabs & XDG Persistence**: Open multiple repositories in isolated tabs with atomic workspace persistence (`~/.config/nigito/settings.json`) and MRU recent repositories.
- **High-Scale Commit DAG (`gix` + GPU `UniformList`)**: Pure-Rust `gitoxide` (`gix`) paginated revwalk (`commit-graph` + 4 MB object cache) paired with deterministic incremental lane & cubic Bezier rendering at 120 FPS.
- **Staging (`Path` | `Tree`), Inline Diff & Commit Composer**: Whole-file stage/unstage/discard, virtualized inline unified diff viewer (including untracked files), 72-character summary counter, `Amend`, and debounced background worktree watcher.
- **Remote Actions (SSH & HTTPS PAT) + Security by Design**:
  - **SSH**: System `ssh-agent` + `~/.ssh/config` with `StrictHostKeyChecking=yes` and interactive `known_hosts` verification dialog.
  - **HTTPS PAT Vault**: Stored natively via FreeDesktop Secret Service / KWallet6 (`oo7`) and injected through a one-shot `0700` Unix domain socket `GIT_ASKPASS` bridge with 128-bit capability nonces and `zeroize` memory scrubbing (never stored in `.git/config`, URLs, argv, or plaintext env vars).
  - **Repository Config Audit**: Scans `.git/config` on open for untrusted execution directives (`core.sshCommand`, `core.fsmonitor`, `core.hooksPath`).
  - **Async Cancellable Transfers**: Non-blocking `Clone`, `Fetch`, `Pull` (`Rebase` / `Merge` / `FF-Only`), `Push` (`Set Upstream` / `Normal` / `Force-With-Lease`), and remote management.
- **`Stash / Pop` & Lossless `Undo / Redo`**: `reflog`-verified `UndoLedger` with `RemoteSafetyBarrier` protection after `Push`.

## Architecture (Hexagonal Cargo Workspace)

- `crates/nigito-core`: Pure domain models, value objects, segregated SOLID ports (traits), errors, `UndoLedger`, and semantic Light/Dark `ThemeTokens`.
- `crates/nigito-graph`: Deterministic incremental DAG lane and Bezier curve layout engine (zero UI dependencies).
- `crates/nigito-git`: Hybrid Git engine (`gix 0.91` for fast reads + sanitized zero-shell `git` CLI for staging, stash, history, and remotes).
- `crates/nigito-security`: OS Keyring PAT vault (`oo7`), ephemeral `0700` Unix-socket `GIT_ASKPASS` IPC, SSH `known_hosts` guard, `.git/config` auditor, and URL credential redactor.
- `crates/nigito-session`: Multi-tab `WorkspaceManager`, XDG settings store, `Path`/`Tree` builder, and per-tab state orchestration.
- `crates/nigito-ui`: Native GPUI 0.3 presentation layer (`tab_bar`, `toolbar`, `refs_sidebar`, `graph_view`, `diff_view`, `inspector`, `modals`, `welcome`, `status_bar`).
- `apps/nigito`: Desktop binary entrypoint (plus `<1ms` internal `GIT_ASKPASS` IPC client mode when `NIGITO_ASKPASS_SOCK` is present).

## Prerequisites (CachyOS / Arch Linux)

```bash
sudo pacman -S --needed \
    base-devel rustup git openssh pkgconf \
    fontconfig freetype2 libxcb libxkbcommon wayland \
    libxcursor libxi vulkan-icd-loader
rustup default stable
```
*(Ensure a Secret Service provider such as KDE `kwallet6` or `gnome-keyring` is running for persistent HTTPS PAT storage).*

## Build, Test & Run

```bash
# Run all workspace unit tests
cargo test --workspace

# Launch NiGiTo
cargo run -p nigito
```
