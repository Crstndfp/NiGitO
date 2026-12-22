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

## Phase 2 Capabilities

- **Hunk-Level Staging & Side-by-Side Diff**: Per-hunk `Stage Hunk`, `Unstage Hunk`, and `Discard Hunk` (`git apply --cached` / `--reverse` via `stdin`), virtualized `Inline` | `Side-by-Side` Diff Viewer, and historical commit changed files with read-only diffs.
- **Interactive Commit DAG**: Right-click floating context menu (`Checkout`, `Delete Branch`, `Create Branch/Tag`, `Merge`, `Rebase`, `Cherry-Pick`, `Revert`, `Reset Soft/Mixed/Hard...`, `Copy Full SHA`), native drag-and-drop branch pills across DAG & sidebar, and an In-Progress Sequencer Banner (`Continue` / `Abort`).
- **Integrated `ed25519` SSH Key Manager**: Discover `~/.ssh/` and NiGiTo-managed `~/.config/nigito/ssh/` (`0700`/`0600`) keys, generate new `ed25519` keypairs with zero-argv passphrase encryption over `0700` Unix-socket `SSH_ASKPASS`, store passphrases in OS Keyring, bind keys globally or per-repository, copy `.pub`, and test SSH connectivity asynchronously.
- **GitHub Workspaces & Pull Requests (`HostingProviderPort`)**: Zero-argv GitHub REST API v3 client (`curl --proto '=https' --tlsv1.2 --config -` via `stdin`), workspace repository sync modal with 1-click `Open Tab` / `Clone SSH` / `Clone HTTPS`, collapsible `PULL REQUESTS` sidebar section, and full PR Inspector (`Checkout PR Locally`, `Squash`/`Merge`/`Rebase`, `Create PR`, `Copy URL`).

## Phase 3 Capabilities

- **Command Palette (`Ctrl+K`) & DAG Commit Search (`Ctrl+F`)**: Linear/Zed-inspired keyboard-first Command Palette with multi-token filtering (Git actions, security vaults, theme toggle, dynamic tab switching, branch checkout, conflict jump) and live DAG commit search by message, author, or SHA with `N/M` match stepping.
- **Visual 2-Way & `diff3` Conflict Resolver**: Dedicated conflict inspector for unmerged files (`<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`), per-block `Accept Current` / `Accept Incoming` / `Accept Both` (both orders), bulk resolution, atomic file writes with path/symlink guards, binary & `DU`/`UD` stage checkout (`Take --ours` / `Take --theirs`), zero-marker guard on `Mark Resolved & Stage`, and live conflict counters in the Sequencer Banner.
- **Multi-Provider Hosting (`GitHub`, `GitLab`, `Azure DevOps`)**: Polymorphic `HostingProviderPort` (OCP/DIP) supporting GitHub REST v3, GitLab API v4 (`PRIVATE-TOKEN`, nested subgroups, Merge Requests), and Azure DevOps REST 7.1 (`Basic` Base64 PAT auth, org workspace sync, Pull Requests) — all via zero-argv `curl --config -` over `stdin`.
- **Full Right-Click Branch Context Menu**: Right-click `LOCAL` & `REMOTE` branches in the sidebar or DAG for `Checkout`, `Rename...`, `Merge`, `Rebase`, `Delete (-d)`, `Force Delete (-D)`, `Checkout Remote as Local`, authenticated `Delete Remote Branch`, and `Copy Branch Name`.
- **CachyOS / Arch Linux Native Packaging & Release Tuning**: Optimized `[profile.release]` (`lto = "thin"`, `strip = true`, `codegen-units = 1`, `panic = "abort"`), SVG icon, FreeDesktop `.desktop` entry (`packaging/linux/nigito.desktop`), user installer (`packaging/linux/install-local.sh`), and Arch `PKGBUILD` (`packaging/arch/PKGBUILD`).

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

# Launch NiGiTo (dev)
cargo run -p nigito

# Build optimized release binary & install locally on CachyOS / Arch Linux
cargo build --release -p nigito
./packaging/linux/install-local.sh

# Or build an Arch Linux package
cd packaging/arch && makepkg -si
```


## License

NiGiTo is licensed under **Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International (`CC-BY-NC-SA-4.0`)**. See [LICENSE](LICENSE) for full terms.

- Free to use, study, modify, and share for **non-commercial purposes**.
- **Commercial use / monetization is not permitted** without explicit permission from the author.
- Any derivative work or reuse of the codebase must remain **open source under the same license (ShareAlike)**.
