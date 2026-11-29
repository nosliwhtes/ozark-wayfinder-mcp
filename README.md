# Ozark Wayfinder

Local, cited recall over your own Markdown notes, exposed to the ChatGPT desktop app / Codex and Claude Desktop as an MCP server over stdio. Nothing leaves the machine: one static Rust binary, no daemon, no account, no cloud index.

A question comes back as a passage with a `path:line` citation and a SHA-256 revision, plus a tier (`curated`, `unclassified`, `episodic`) and provenance counts. The model answers from the citation instead of from vibes.

- **Core requirements: none.** SQLite, hashing and crypto are compiled in. No Python, no daemon.
- **Installed for you by default:** `qmd` semantic search (with a private Node 20.17+ runtime when none exists — no sudo, no system Node changes), the Obsidian desktop app, and a weekly librarian job that tidies the vault and refreshes the index. Every layer degrades with a printed reason instead of failing the install.

## Install

**Linux / macOS**

```sh
curl -fsSL https://raw.githubusercontent.com/nosliwhtes/ozark-wayfinder-mcp/main/scripts/install.sh | sh
```

`--no-qmd` skips semantic search, `--no-clients` skips client wiring, `--vault /path` picks a different vault. Or clone and run `./scripts/install.sh` to inspect first.

**Windows (PowerShell)**

```powershell
irm https://raw.githubusercontent.com/nosliwhtes/ozark-wayfinder-mcp/main/scripts/install.ps1 -OutFile install.ps1; ./install.ps1
```

`-NoQmd` skips semantic search, `-NoClients` skips wiring, `-Vault` picks a vault.

Both installers: download the release binary for your platform, set up `qmd` (and Node when missing or too old), install Obsidian, create a starter vault in `~/Wayfinder`, write a config, add the binary to `PATH`, schedule the weekly librarian pass (systemd user timer, launchd agent, or Task Scheduler), and register the MCP server with ChatGPT desktop / Codex (`~/.codex/config.toml`) and Claude Desktop when present. The vault starts as an empty scaffold built from `templates/stack` — no example notes, so everything in it is yours.

## Use

Put Markdown anywhere in the vault (`~/Wayfinder` by default), restart the app, then ask it something your notes answer. The model calls `recall` and gets citations back.

```sh
wayfinder doctor          # config, vault counts, backend status
wayfinder deps            # optional backend status
wayfinder deps --install  # install qmd when npm is available
wayfinder print-config    # client snippets
wayfinder init --vault ~/notes
```

Tools exposed: `recall`, `open_passage` (re-read a passage and detect a changed file), `checkpoint` (propose a new note), `health`.

## Config

`wayfinder init` writes `~/.config/ozark-wayfinder/config.toml` (macOS: `~/Library/Application Support/ozark-wayfinder/config.toml`, Windows: `%APPDATA%\ozark-wayfinder\config.toml`). Override the path with `WAYFINDER_CONFIG`.

```toml
vault_root = "/home/you/Wayfinder"
curated_roots = ["curated"]
imported_roots = ["imports", "sources"]
excluded_roots = ["restricted", "private"]
max_files = 5000
max_file_bytes = 1048576
enable_checkpoint = true
checkpoint_profile_id = "local"
```

`enable_mnemosyne` / `mnemosyne_db` and `qmd_workspace` / `qmd_command` are off until you set them. Scan limits and roots are validated at startup; unknown keys are rejected.

## Guarantees

- Read-only retrieval; the vault is never modified by `recall` or `open_passage`.
- `checkpoint` returns a preview and never overwrites an existing note.
- Hidden files skipped, symlinks refused at publish, per-file byte cap, bounded file budget, deterministic ordering.
- Optional backends never block core recall; failures show up as `degraded`/`disabled`, not errors.
- stdout carries JSON-RPC frames only; diagnostics go to stderr.

## Build

```sh
cargo build --release
cargo test
```

MIT.
