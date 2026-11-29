//! Ozark Wayfinder — local, cited recall over your own Markdown as an MCP server.

use ozark_wayfinder_mcp::error::{Result, WfError};
use ozark_wayfinder_mcp::{health, librarian, mcp, obsidian, scaffold, settings, setup};
use settings::Settings;
use std::path::{Path, PathBuf};

const USAGE: &str = "\
wayfinder — local, cited recall over your Markdown (MCP stdio server)

USAGE:
  wayfinder serve [--config PATH]     Run the MCP server on stdin/stdout
  wayfinder init [--vault PATH] [--user NAME] [--minimal]
                 [--qmd|--no-qmd] [--obsidian|--no-obsidian] [--schedule|--no-schedule]
                                      Create config, Obsidian vault, qmd index, weekly
                                      librarian timer and client snippets
  wayfinder setup [--vault PATH] [--qmd] [--obsidian] [--no-schedule]
                                      Add optional layers to an existing vault (all on by default)
  wayfinder librarian [--vault PATH] [--dry-run] [--json]
                                      Index audit pass: missing indexes, untyped notes,
                                      stale inbox, broken links, today's daily note
  wayfinder refresh [--vault PATH]    Librarian pass, then re-embed the vault index
                                      (this is what the weekly timer runs)
  wayfinder open [--vault PATH]       Open the vault in Obsidian
  wayfinder doctor [--json]           Check config, scope, clients and optional backends
  wayfinder deps [--install]          Check required and optional dependencies
  wayfinder print-config              Print MCP client configuration for this machine
  wayfinder version                   Print version

Required: none beyond this binary (SQLite, hashing and crypto are bundled).
Default install layers: qmd semantic index (private Node 20.17+ when needed), Obsidian, weekly librarian.
Optional: mnemosyne (episodic memory DB, read-only).
";

fn main() {
    if let Err(error) = run() {
        eprintln!("wayfinder: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "serve".into());
    let mut config: Option<PathBuf> = None;
    let mut vault: Option<PathBuf> = None;
    let mut json_out = false;
    let mut install = false;
    let mut owner: Option<String> = None;
    let mut minimal = false;
    let mut rest = Vec::new();
    let mut want_qmd: Option<bool> = None;
    let mut want_obsidian: Option<bool> = None;
    let mut want_schedule: Option<bool> = None;
    let mut dry_run = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => config = args.next().map(PathBuf::from),
            "--vault" => vault = args.next().map(PathBuf::from),
            "--json" => json_out = true,
            "--install" => install = true,
            "--user" | "--owner" => owner = args.next(),
            "--minimal" => minimal = true,
            "--qmd" => want_qmd = Some(true),
            "--no-qmd" => want_qmd = Some(false),
            "--obsidian" => want_obsidian = Some(true),
            "--no-obsidian" => want_obsidian = Some(false),
            "--schedule" => want_schedule = Some(true),
            "--no-schedule" => want_schedule = Some(false),
            "--dry-run" => dry_run = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            other => rest.push(other.to_string()),
        }
    }
    if let Some(extra) = rest.first() {
        return Err(WfError::InvalidInput(format!("unexpected argument: {extra}")));
    }
    let layers = Layers {
        qmd: want_qmd.unwrap_or(!minimal),
        obsidian: want_obsidian.unwrap_or(!minimal),
        schedule: want_schedule.unwrap_or(!minimal),
    };
    let config_path = config.clone().unwrap_or_else(settings::config_path);

    match command.as_str() {
        "serve" => {
            let settings = settings::load_from(&config_path)?;
            eprintln!(
                "wayfinder {} serving MCP over stdio (vault: {})",
                env!("CARGO_PKG_VERSION"),
                settings.vault_root.display()
            );
            mcp::serve(&settings).map_err(WfError::Io)
        }
        "init" => {
            let (settings, path) = init(vault, owner.as_deref(), minimal, &config_path, layers)?;
            println!("config: {}", path.display());
            println!("vault:  {}", settings.vault_root.display());
            apply_layers(&settings.vault_root, layers);
            println!("\nopen it: wayfinder open");
            print_config(&path);
            print_deps_summary();
            Ok(())
        }
        "setup" => {
            let (settings, path) = init(vault, owner.as_deref(), minimal, &config_path, layers)?;
            println!("config: {}", path.display());
            println!("vault:  {}", settings.vault_root.display());
            apply_layers(&settings.vault_root, layers);
            println!("\nopen it: wayfinder open");
            print_deps_summary();
            Ok(())
        }
        "librarian" => {
            let root = vault
                .map(|path| path.canonicalize().map_err(WfError::Io))
                .transpose()?
                .unwrap_or_else(|| settings::config_path().parent().map(|p| p.join("vault")).unwrap_or_default());
            let root = if root.is_dir() { root } else { settings::load_from(&config_path)?.vault_root };
            let summary = librarian::run(&root, dry_run)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_default());
            } else {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_default());
                if !dry_run {
                    println!("\nreport: {}", root.join("00 - Inbox/Librarian Report.md").display());
                }
            }
            Ok(())
        }
        "refresh" => {
            let root = vault
                .map(|path| path.canonicalize().map_err(WfError::Io))
                .transpose()?
                .unwrap_or_else(|| settings::config_path().parent().map(|p| p.join("vault")).unwrap_or_default());
            let root = if root.is_dir() { root } else { settings::load_from(&config_path)?.vault_root };
            let summary = librarian::run(&root, false)?;
            println!("librarian: {} findings, report written", summary["findings"].as_u64().unwrap_or(0));
            let indexed = setup::ensure_qmd(&root);
            println!(
                "index: {}{}",
                indexed["status"].as_str().unwrap_or("unknown"),
                indexed["collection"].as_str().map(|c| format!(" ({c})")).unwrap_or_default()
            );
            Ok(())
        }
        "doctor" => doctor(&config_path, json_out),
        "open" => {
            let root = vault
                .map(|path| path.canonicalize().map_err(WfError::Io))
                .transpose()?
                .unwrap_or_else(|| settings::load_from(&config_path).map(|s| s.vault_root).unwrap_or_default());
            let root = if root.is_dir() { root } else { settings::load_from(&config_path)?.vault_root };
            let via = obsidian::launch(&root)?;
            println!("opened {} in {via}", root.display());
            Ok(())
        }
        "deps" => deps(install, json_out),
        "print-config" => {
            print_config(&config_path);
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("wayfinder {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(WfError::InvalidInput(format!(
            "unknown command: {other}\n\n{USAGE}"
        ))),
    }
}

fn resolve_vault(vault: Option<PathBuf>) -> Result<PathBuf> {
    let candidate = match vault {
        Some(path) => path,
        None => std::env::current_dir()?.join("wayfinder-vault"),
    };
    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        std::env::current_dir()?.join(candidate)
    };
    std::fs::create_dir_all(&absolute)?;
    absolute.canonicalize().map_err(WfError::Io)
}

#[derive(Clone, Copy)]
struct Layers {
    qmd: bool,
    obsidian: bool,
    schedule: bool,
}

fn apply_layers(root: &Path, layers: Layers) {
    if layers.qmd {
        println!("qmd: indexing (first run can take a minute)...");
        let result = setup::ensure_qmd(root);
        println!(
            "qmd: {}{}",
            result["status"].as_str().unwrap_or("unknown"),
            result["detail"]
                .as_str()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        );
    }
    if layers.obsidian {
        if setup::obsidian_present() {
            println!("obsidian: already installed");
        } else {
            let result = setup::install_obsidian();
            println!(
                "obsidian: {} ({})",
                result["status"].as_str().unwrap_or("unknown"),
                result["via"].as_str().or_else(|| result["detail"].as_str()).unwrap_or("")
            );
        }
    }
    if layers.schedule {
        let Ok(binary) = std::env::current_exe().and_then(|p| p.canonicalize()) else {
            println!("schedule: skipped (binary path unknown)");
            return;
        };
        match setup::schedule(&binary, root) {
            Ok(result) => println!(
                "schedule: {} via {}{}",
                result["status"].as_str().unwrap_or("unknown"),
                result["via"].as_str().unwrap_or("?"),
                result["when"].as_str().map(|w| format!(" ({w})")).unwrap_or_default()
            ),
            Err(error) => println!("schedule: failed ({error})"),
        }
    }
}

fn init(
    vault: Option<PathBuf>,
    owner: Option<&str>,
    minimal: bool,
    config_path: &Path,
    _layers: Layers,
) -> Result<(Settings, PathBuf)> {
    if config_path.exists() {
        eprintln!("config exists; rewriting {}", config_path.display());
    }
    let root = resolve_vault(vault)?;
    for dir in ["restricted", "private"] {
        std::fs::create_dir_all(root.join(dir))?;
    }
    obsidian::ensure_vault(&root)?;
    let owner = owner
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_else(|_| "you".into())
        });
    if !minimal {
        for path in scaffold::create_stack(&root, &owner)? {
            println!("created {path}");
        }
    } else {
        for dir in ["curated", "imports"] {
            std::fs::create_dir_all(root.join(dir))?;
        }
    }
    let mut settings = Settings {
        vault_root: root.clone(),
        ..Settings::default()
    };
    if !minimal {
        settings.curated_roots = ["entities", "concepts", "comparisons", "syntheses", "Resources", "curated"]
            .map(str::to_string)
            .to_vec();
        settings.imported_roots = vec!["sources".into(), "imports".into()];
    }
    settings.enable_episodes = true;
    settings.episodes_db = Some(
        config_path
            .parent()
            .unwrap_or(Path::new("."))
            .join("episodes.db"),
    );
    settings.enable_checkpoint = true;
    settings.checkpoint_profile_id = hostname();
    settings.qmd_workspace = detect_qmd_workspace();
    settings.mnemosyne_db = detect_mnemosyne_db();
    settings.enable_mnemosyne = settings.mnemosyne_db.is_some();
    let settings = settings.validate()?;
    let target = config_path.to_path_buf();
    settings::save(&settings, &target)?;
    Ok((settings, target))
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "wayfinder".into())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(100)
        .collect()
}

fn detect_qmd_workspace() -> Option<PathBuf> {
    for candidate in [".qmd", "qmd"] {
        let path = dirs::home_dir()?.join(candidate);
        if path.is_dir() {
            return Some(path);
        }
    }
    None
}

fn detect_mnemosyne_db() -> Option<PathBuf> {
    let path = dirs::home_dir()?.join(".hermes/mnemosyne/data/mnemosyne.db");
    path.is_file().then_some(path)
}

fn executable_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "wayfinder".into())
}

fn json_config() -> serde_json::Value {
    serde_json::json!({
        "mcpServers": {
            "ozark-wayfinder": {
                "command": executable_path(),
                "args": ["serve"]
            }
        }
    })
}

fn toml_config() -> String {
    format!(
        "[mcp_servers.ozark-wayfinder]\ncommand = {:?}\nargs = [\"serve\"]\n",
        executable_path()
    )
}

fn print_config(config_path: &Path) {
    println!("\nChatGPT desktop / Codex (~/.codex/config.toml):\n");
    println!("{}", toml_config());
    println!("Claude Desktop (claude_desktop_config.json):\n");
    println!(
        "{}",
        serde_json::to_string_pretty(&json_config()).unwrap_or_default()
    );
    println!("\nServer config: {}", config_path.display());
    println!("Config override: WAYFINDER_CONFIG=/path/to/config.toml");
}

fn print_deps_summary() {
    println!("\nCore server: no runtime dependencies.");
    println!("Default layers: qmd semantic index (Node 20.17+ installed privately if needed), Obsidian, weekly librarian.");
    println!("Run `wayfinder deps` for status, `wayfinder deps --install` to repair qmd.");
}

fn which(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(binary))
        .find(|candidate| candidate.is_file())
}

fn deps(install: bool, json_out: bool) -> Result<()> {
    let node = which("node");
    let npm = which("npm");
    let qmd = which("qmd");
    let mnemosyne = detect_mnemosyne_db();
    let mut qmd_status = if qmd.is_some() { "installed" } else { "missing" };
    let mut qmd_detail = String::new();
    if install && qmd.is_none() {
        eprintln!("installing qmd (private Node bootstrap, no sudo, can take a minute)...");
        let outcome = setup::install_qmd();
        if outcome["status"].as_str() == Some("installed") {
            qmd_status = "installed";
        } else {
            qmd_status = "install_failed";
            qmd_detail = outcome["detail"].as_str().unwrap_or("qmd install failed").to_string();
        }
    }
    let report = serde_json::json!({
        "required": {"binary": "present"},
        "optional": {
            "qmd": {"status": qmd_status, "detail": qmd_detail, "path": qmd.map(|p| p.display().to_string())},
            "node": {"status": if node.is_some() { "present" } else { "missing" }},
            "npm": {"status": if npm.is_some() { "present" } else { "missing" }},
            "mnemosyne_db": {"status": if mnemosyne.is_some() { "present" } else { "missing" }, "path": mnemosyne.as_ref().map(|p| p.display().to_string())}
        },
        "install_hints": {
            "node_macos": "brew install node",
            "node_windows": "winget install OpenJS.NodeJS.LTS",
            "node_linux": "use your distro package manager (nodejs npm)",
            "qmd": "npm install -g @tobilu/qmd"
        }
    });
    if json_out {
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    } else {
        println!("required: present (bundled SQLite + crypto)");
        println!("qmd: {qmd_status}");
        println!("node: {}", if node.is_some() { "present" } else { "missing" });
        println!("npm: {}", if npm.is_some() { "present" } else { "missing" });
        println!(
            "mnemosyne: {}",
            if mnemosyne.is_some() { "found" } else { "not found (optional)" }
        );
    }
    if qmd_status == "install_failed" && !json_out {
        println!("\nqmd install failed: {qmd_detail}");
    }
    Ok(())
}

fn doctor(config_path: &Path, json_out: bool) -> Result<()> {
    let settings = settings::load_from(config_path)?;
    let report = health::health(&settings)?;
    let mut checks = Vec::new();
    let config_toml = dirs::home_dir().map(|h| h.join(".codex/config.toml"));
    let codex = config_toml
        .as_ref()
        .filter(|p| p.is_file())
        .map(|p| std::fs::read_to_string(p).unwrap_or_default())
        .map(|text| text.contains("ozark-wayfinder"))
        .unwrap_or(false);
    checks.push(serde_json::json!({"check": "config", "status": "ok", "path": config_path.display().to_string()}));
    checks.push(serde_json::json!({"check": "chatgpt_codex_client", "status": if codex { "configured" } else { "not_configured" }}));
    checks.push(serde_json::json!({"check": "qmd", "status": if which("qmd").is_some() { "installed" } else { "optional_missing" }}));
    let status = report["status"].as_str().unwrap_or("error");
    let body = serde_json::json!({
        "status": if status == "ok" { "ok" } else { status },
        "version": env!("CARGO_PKG_VERSION"),
        "health": report,
        "checks": checks
    });
    if json_out {
        println!("{}", serde_json::to_string_pretty(&body).unwrap_or_default());
    } else {
        println!("wayfinder {} doctor", env!("CARGO_PKG_VERSION"));
        println!("status: {}", body["status"].as_str().unwrap_or("unknown"));
        println!("vault:  {}", settings.vault_root.display());
        for check in checks {
            println!(
                "{}: {}",
                check["check"].as_str().unwrap_or("?"),
                check["status"].as_str().unwrap_or("?")
            );
        }
        if status != "ok" {
            println!("\nhealth: {}", serde_json::to_string_pretty(&report).unwrap_or_default());
        }
    }
    if status != "ok" {
        std::process::exit(2);
    }
    Ok(())
}
