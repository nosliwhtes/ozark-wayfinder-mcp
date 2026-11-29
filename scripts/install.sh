#!/usr/bin/env bash
# Ozark Wayfinder installer — macOS / Linux
# Installs the binary, creates a vault + config, and wires MCP clients.
# Core server needs nothing else. Optional qmd (semantic search) is offered.
set -euo pipefail

REPO="nosliwhtes/ozark-wayfinder-mcp"
BIN_DIR="${WAYFINDER_BIN_DIR:-$HOME/.local/bin}"
VAULT="${WAYFINDER_VAULT:-$HOME/Wayfinder}"
VERSION="${WAYFINDER_VERSION:-latest}"
WITH_QMD=0
NO_CLIENTS=0

say() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

while [ "$#" -gt 0 ]; do
  case "$1" in
    --with-qmd) WITH_QMD=1 ;;
    --no-clients) NO_CLIENTS=1 ;;
    --vault) shift; [ "$#" -gt 0 ] || die "--vault needs a path"; VAULT="$1" ;;
    -h|--help)
      cat <<EOF
Usage: install.sh [--with-qmd] [--no-clients] [--vault PATH]
  --with-qmd     also install qmd via npm (needs Node 18+)
  --no-clients   skip writing MCP client configuration
Vault default: $VAULT
EOF
      exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

say() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) TARGET="aarch64-apple-darwin" ;;
  Darwin-x86_64) TARGET="x86_64-apple-darwin" ;;
  Linux-x86_64) TARGET="x86_64-unknown-linux-musl" ;;
  Linux-aarch64) TARGET="aarch64-unknown-linux-musl" ;;
  *) die "unsupported platform: $(uname -s) $(uname -m)" ;;
esac

command -v curl >/dev/null || die "curl is required"
command -v install >/dev/null || die "install (coreutils) is required"

mkdir -p "$BIN_DIR"
if [ -n "${WAYFINDER_URL:-}" ]; then
  URL="$WAYFINDER_URL"
elif [ "$VERSION" = "latest" ]; then
  URL="https://github.com/$REPO/releases/latest/download/wayfinder-$TARGET.tar.gz"
else
  URL="https://github.com/$REPO/releases/download/$VERSION/wayfinder-$TARGET.tar.gz"
fi

say "downloading wayfinder ($TARGET)..."
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
BINARY="$TMP/wayfinder"
if ! curl -fsSL "$URL" -o "$TMP/wayfinder.tar.gz"; then
  command -v cargo >/dev/null || die "download failed and cargo is not installed: $URL"
  say "download failed; building from source with cargo..."
  SRC="$TMP/src"
  if [ -f "$(dirname "$0")/../Cargo.toml" ]; then
    cp -R "$(cd "$(dirname "$0")/.." && pwd)" "$SRC"
  else
    git clone --depth 1 "https://github.com/$REPO" "$SRC" || die "clone failed"
  fi
  ( cd "$SRC" && cargo build --release --locked ) || die "cargo build failed"
  BINARY="$SRC/target/release/wayfinder"
else
  tar -xzf "$TMP/wayfinder.tar.gz" -C "$TMP" || die "archive is corrupt"
fi
install -m 0755 "$BINARY" "$BIN_DIR/wayfinder"
"$BIN_DIR/wayfinder" version

say "creating vault at $VAULT"
"$BIN_DIR/wayfinder" init --vault "$VAULT" >/dev/null

# PATH hint
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) say "note: add $BIN_DIR to PATH to run 'wayfinder' directly" ;;
esac

# Client wiring (idempotent, JSON merged with python3 when present).
if [ "$NO_CLIENTS" -eq 0 ]; then
  BIN_PATH="$BIN_DIR/wayfinder"
  CODEX_DIR="$HOME/.codex"
  CODEX_CFG="$CODEX_DIR/config.toml"
  mkdir -p "$CODEX_DIR"
  if ! grep -q '^\[mcp_servers\.ozark-wayfinder\]' "$CODEX_CFG" 2>/dev/null; then
    {
      printf '\n[mcp_servers.ozark-wayfinder]\ncommand = "%s"\nargs = ["serve"]\n' "$BIN_PATH"
    } >> "$CODEX_CFG"
    say "wired ChatGPT desktop / Codex: $CODEX_CFG"
  else
    say "ChatGPT desktop / Codex already configured"
  fi

  case "$(uname -s)" in
    Darwin) CLAUDE_CFG="$HOME/Library/Application Support/Claude/claude_desktop_config.json" ;;
    *) CLAUDE_CFG="$HOME/.config/Claude/claude_desktop_config.json" ;;
  esac
  if [ -d "$(dirname "$CLAUDE_CFG")" ]; then
    if command -v python3 >/dev/null; then
      python3 - "$CLAUDE_CFG" "$BIN_PATH" <<'PY' || say "could not merge Claude config; add the printed JSON manually"
import json, sys, pathlib
path, binary = pathlib.Path(sys.argv[1]), sys.argv[2]
data = json.loads(path.read_text()) if path.exists() else {}
data.setdefault("mcpServers", {})["ozark-wayfinder"] = {"command": binary, "args": ["serve"]}
path.write_text(json.dumps(data, indent=2) + "\n")
PY
      say "wired Claude Desktop: $CLAUDE_CFG"
    else
      say "Claude Desktop detected; add this to $CLAUDE_CFG:"
      printf '  "ozark-wayfinder": {"command": "%s", "args": ["serve"]}\n' "$BIN_PATH"
    fi
  fi
fi

# Optional dependency: qmd
install_node() {
  if command -v brew >/dev/null; then
    say "installing Node via Homebrew..." && brew install node
  elif command -v apt-get >/dev/null; then
    say "installing Node via apt..." || return 1
    if [ "$(id -u)" = 0 ]; then
      apt-get update && apt-get install -y nodejs npm
    elif sudo -n true 2>/dev/null; then
      sudo apt-get update && sudo apt-get install -y nodejs npm
    elif command -v pkexec >/dev/null; then
      pkexec sh -c 'apt-get update && apt-get install -y nodejs npm'
    else
      return 1
    fi
  elif command -v dnf >/dev/null; then
    say "installing Node via dnf..." && sudo dnf install -y nodejs npm
  elif command -v pacman >/dev/null; then
    say "installing Node via pacman..." && sudo pacman -S --noconfirm nodejs npm
  else
    return 1
  fi
}

if [ "$WITH_QMD" -eq 1 ]; then
  if command -v qmd >/dev/null; then
    say "qmd already installed"
  else
    command -v npm >/dev/null || install_node || true
    if command -v npm >/dev/null; then
      say "installing qmd via npm..."
      npm install -g @tobilu/qmd || say "qmd install failed; rerun: npm install -g @tobilu/qmd"
    else
      say "qmd skipped: no package manager could install Node 18+. Install Node, then: npm install -g @tobilu/qmd"
    fi
  fi
fi

say ""
say "done. restart ChatGPT desktop (or Claude) to load the server."
say "check it: $BIN_DIR/wayfinder doctor"
say "put Markdown in $VAULT/curated/"
