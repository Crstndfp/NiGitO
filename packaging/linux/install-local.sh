#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN_SRC="$REPO_ROOT/target/release/nigito"

if [[ ! -x "$BIN_SRC" ]]; then
  echo "Building NiGiTo release binary..."
  cargo build --release -p nigito --manifest-path "$REPO_ROOT/Cargo.toml"
fi

mkdir -p "$HOME/.local/bin" \
         "$HOME/.local/share/applications" \
         "$HOME/.local/share/icons/hicolor/scalable/apps"

install -m755 "$BIN_SRC" "$HOME/.local/bin/nigito"
install -m644 "$REPO_ROOT/packaging/linux/nigito.desktop" "$HOME/.local/share/applications/nigito.desktop"
install -m644 "$REPO_ROOT/packaging/linux/nigito.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/nigito.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$HOME/.local/share/applications" || true
fi

echo "Installed NiGiTo to $HOME/.local/bin/nigito and registered desktop entry."
