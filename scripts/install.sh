#!/usr/bin/env bash
# Ozark Wayfinder installer — macOS / Linux
# Installs the binary, creates a vault + config, and wires MCP clients.
# Core server needs nothing else. Optional qmd (semantic search) is offered.
set -euo pipefail

REPO="nosliwhtes/ozark-wayfinder-mcp"
BIN_DIR="${WAYFINDER_BIN_DIR:-$HOME/.local/bin}"
VAULT="${WAYFINDER_VAULT:-$HOME/Wayfinder}"
VERSION="${WAYFINDER_VERSION:-latest}"
WITH_QMD=1
NO_CLIENTS=0

say() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

while [ "$#" -gt 0 ]; do
  case "$1" in
    --with-qmd) WITH_QMD=1 ;;
    --no-qmd) WITH_QMD=0 ;;
    --no-clients) NO_CLIENTS=1 ;;
    --vault) shift; [ "$#" -gt 0 ] || die "--vault needs a path"; VAULT="$1" ;;
    -h|--help)
      cat <<EOF
Usage: install.sh [--no-qmd] [--no-clients] [--vault PATH]
  --no-qmd       skip qmd (semantic search); default installs Node 20.17+ privately and qmd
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

# Dependency: qmd (semantic search) — installed by default; skip with --no-qmd.
# qmd needs Node >= 20.17. Distro Node is frequently 18.x and its npm cannot run
# qmd's postinstall, so a runnable check and a user-local Node bootstrap come
# first; package managers are only the fallback.
node_ok() {
  command -v node >/dev/null 2>&1 || return 1
  v="$(node -p 'process.versions.node' 2>/dev/null)" || return 1
  major="${v%%.*}"; rest="${v#*.}"; minor="${rest%%.*}"
  [ "$major" -gt 20 ] 2>/dev/null || { [ "$major" -eq 20 ] 2>/dev/null && [ "${minor:-0}" -ge 17 ] 2>/dev/null; }
}

install_node_tarball() {
  os="$(uname -s)"; arch="$(uname -m)"
  case "$os:$arch" in
    Linux:x86_64) plat=linux-x64 ;;
    Linux:aarch64|Linux:arm64) plat=linux-arm64 ;;
    Darwin:x86_64) plat=darwin-x64 ;;
    Darwin:arm64) plat=darwin-arm64 ;;
    *) return 1 ;;
  esac
  ver=v22.14.0
  say "installing private Node $ver ($plat) into $HOME/.local/node (no sudo)..."
  mkdir -p "$HOME/.local/node"
  if ! curl -fsSL "https://nodejs.org/dist/$ver/node-$ver-$plat.tar.gz" \
      | tar -xz -C "$HOME/.local/node" --strip-components=1; then
    return 1
  fi
  ln -sf "$HOME/.local/node/bin/node" "$BIN_DIR/node"
  ln -sf "$HOME/.local/node/bin/npm" "$BIN_DIR/npm"
  ln -sf "$HOME/.local/node/bin/npx" "$BIN_DIR/npx"
  hash -r 2>/dev/null || true
  node_ok
}

install_node_pkg() {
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
  export PATH="$BIN_DIR:$HOME/.local/bin:$PATH"
  if command -v qmd >/dev/null 2>&1 && qmd --version >/dev/null 2>&1; then
    # qmd on this box may be shadowed by an old distro Node; give it a
    # private runtime rather than trusting a version string that boots.
    if ! node_ok; then install_node_tarball || say "warning: Node 20.17+ bootstrap failed"; fi
    say "qmd already installed"
  else
    if ! node_ok; then
      install_node_tarball || install_node_pkg || true
    fi
    if node_ok && command -v npm >/dev/null 2>&1; then
      say "installing qmd via npm (user prefix, no sudo)..."
      npm install -g @tobilu/qmd --prefix "$HOME/.local" >/dev/null 2>&1 \
        || npm install -g @tobilu/qmd >/dev/null 2>&1 || true
      hash -r 2>/dev/null || true
      if command -v qmd >/dev/null 2>&1 && qmd --version >/dev/null 2>&1; then
        say "qmd $(qmd --version 2>/dev/null) installed"
      else
        say "qmd install failed; rerun later: npm install -g @tobilu/qmd --prefix \$HOME/.local"
      fi
    else
      say "qmd skipped: Node 20.17+ unavailable. Install Node from nodejs.org, then: npm install -g @tobilu/qmd --prefix \$HOME/.local"
    fi
  fi
fi

say "creating vault at $VAULT"
INIT_ARGS=(init --vault "$VAULT")
[ "$WITH_QMD" -eq 1 ] && INIT_ARGS+=(--qmd) || INIT_ARGS+=(--no-qmd)
INIT_LOG=$("$BIN_DIR/wayfinder" "${INIT_ARGS[@]}" 2>&1) || true
if [ -n "$INIT_LOG" ]; then
  printf '%s\n' "$INIT_LOG" | grep -E '^(qmd|obsidian|schedule): ' || true
fi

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

say ""
say "done. restart ChatGPT desktop (or Claude) to load the server."
say "open your vault: $BIN_DIR/wayfinder open"
say "check it: $BIN_DIR/wayfinder doctor"
[ "$WITH_QMD" -eq 1 ] || say "semantic search skipped (--no-qmd); later: npm install -g @tobilu/qmd && wayfinder refresh"
say "put Markdown in $VAULT/00 - Inbox/ (or anywhere in the vault)"
