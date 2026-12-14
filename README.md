# NiGiTo

A fast, secure, native desktop Git client built in **Rust** with **GPUI**, combining a 3-pane Git workflow (multi-repo tabs, virtualized commit DAG, refs sidebar, staging & inline diff inspector) with a **Linear / Zed** visual aesthetic and **Light / Dark** themes.

## Architecture (Hexagonal Cargo Workspace)

- `crates/nigito-core`: Pure domain models, value objects, ports (traits), errors, Undo/Redo ledger, and semantic Light/Dark design tokens.
- `crates/nigito-graph`: Deterministic incremental DAG lane and Bezier curve layout engine (zero UI dependencies).
- `crates/nigito-git`: Hybrid Git engine (`gitoxide`/`gix` for fast reads + sanitized `git` CLI for remote/write operations).
- `crates/nigito-security`: OS Keyring PAT storage (KWallet / Secret Service on Linux, Keychain on macOS), ephemeral `GIT_ASKPASS`, `.git/config` safety auditing, and secret redaction.
- `crates/nigito-session`: Multi-tab repository session lifecycle, debounced file watching, and async task cancellation.
- `crates/nigito-ui`: Native GPUI presentation layer (Linear/Zed aesthetic, Light/Dark themes).
- `apps/nigito`: Desktop application binary entrypoint.

## Prerequisites (CachyOS / Arch Linux)

```bash
sudo pacman -S --needed \
    base-devel rustup git pkgconf \
    fontconfig freetype2 libxcb libxkbcommon wayland \
    libxcursor libxi vulkan-icd-loader
rustup default stable
```

## Build & Test

```bash
# Run all workspace unit tests
cargo test --workspace

# Run the desktop application
cargo run -p nigito
```
