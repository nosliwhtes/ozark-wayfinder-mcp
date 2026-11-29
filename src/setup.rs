//! Optional layers the installer turns on for the recipient: semantic search
//! (qmd + Node), the Obsidian desktop app, and the weekly librarian schedule.
//!
//! Everything here degrades: a missing package manager reports a reason and the
//! vault still works with plain recall. Only writing the schedule is fatal-free
//! too — it returns an error string instead of aborting `init`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use crate::error::Result;

fn which(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(binary))
        .find(|candidate| candidate.is_file())
}

fn run(bin: &Path, args: &[&str], cwd: Option<&Path>) -> std::io::Result<std::process::Output> {
    let mut command = Command::new(bin);
    command.args(args);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    command.output()
}

/// Minimum Node that qmd's engine field accepts (`^20.17.0 || >=22.9.0`).
fn node_ok() -> bool {
    let Some(node) = which("node") else { return false };
    let Ok(output) = run(&node, &["-p", "process.versions.node"], None) else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let mut parts = version.split('.');
    let major: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    major > 20 || (major == 20 && minor >= 17)
}

fn local_bin() -> Option<PathBuf> {
    let dir = dirs::home_dir()?.join(".local/bin");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn prepend_path(dir: &Path) {
    let mut parts = vec![dir.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        parts.extend(std::env::split_paths(&existing));
    }
    if let Ok(joined) = std::env::join_paths(parts) {
        std::env::set_var("PATH", joined);
    }
}

/// Fetch an official Node tarball into ~/.local/node — works without sudo and
/// without a package manager when Node is missing or too old for qmd.
#[cfg(unix)]
fn install_node_tarball() -> std::io::Result<()> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let platform = match (os, arch) {
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "x86_64") => "darwin-x64",
        ("macos", "aarch64") => "darwin-arm64",
        _ => return Err(std::io::Error::other("no Node tarball for this platform")),
    };
    let version = "v22.14.0";
    let home = dirs::home_dir().ok_or_else(|| std::io::Error::other("no home directory"))?;
    let target = home.join(".local/node");
    std::fs::create_dir_all(&target)?;
    let archive = home.join(format!(".local/node-{version}-{platform}.tar.gz"));
    let url = format!("https://nodejs.org/dist/{version}/node-{version}-{platform}.tar.gz");
    let fetched = run(Path::new("curl"), &["-fsSL", "-o", &archive.display().to_string(), &url], None)?;
    if !fetched.status.success() {
        return Err(std::io::Error::other("curl could not download Node"));
    }
    let unpacked = run(
        Path::new("tar"),
        &["-xzf", &archive.display().to_string(), "-C", &target.display().to_string(), "--strip-components=1"],
        None,
    )?;
    if !unpacked.status.success() {
        return Err(std::io::Error::other("tar could not unpack Node"));
    }
    let _ = std::fs::remove_file(&archive);
    if let Some(bin) = local_bin() {
        for name in ["node", "npm", "npx"] {
            let _ = std::fs::remove_file(bin.join(name));
            let _ = std::os::unix::fs::symlink(target.join("bin").join(name), bin.join(name));
        }
        prepend_path(&bin);
    }
    Ok(())
}

/// Install Node when it is missing or too old, preferring a private tarball so
/// no sudo prompt appears; package managers are the fallback (plus winget on
/// Windows, which installs per-user).
fn ensure_node() -> Option<PathBuf> {
    if node_ok() {
        return which("npm");
    }
    #[cfg(unix)]
    if install_node_tarball().is_ok() && node_ok() {
        return which("npm");
    }
    #[cfg(windows)]
    if install_node_zip().is_ok() && node_ok() {
        return which("npm");
    }
    let attempt = if let Some(brew) = which("brew") {
        Some((brew, vec!["install", "node"]))
    } else if let Some(winget) = which("winget") {
        Some((
            winget,
            vec!["install", "-e", "--id", "OpenJS.NodeJS.LTS", "--accept-package-agreements", "--accept-source-agreements"],
        ))
    } else if let Some(apt) = which("apt-get") {
        let mut prefix: Vec<String> = Vec::new();
        if which("pkexec").is_some() {
            prefix.push("pkexec".into());
        } else if run(Path::new("sudo"), &["-n", "true"], None)
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            prefix.push("sudo".into());
        } else {
            return None;
        }
        let mut args: Vec<String> = prefix;
        args.push(apt.display().to_string());
        args.extend(["install", "-y", "nodejs", "npm"].map(str::to_string));
        if let Some(exec) = args.first().cloned() {
            let rest: Vec<String> = args[1..].to_vec();
            let borrowed: Vec<&str> = rest.iter().map(String::as_str).collect();
            let _ = run(Path::new(&exec), &borrowed, None);
        }
        return if node_ok() { which("npm") } else { None };
    } else {
        None
    };
    if let Some((bin, args)) = attempt {
        let _ = run(&bin, &args, None);
    }
    if node_ok() { which("npm") } else { None }
}

/// Windows equivalent: unzip official Node into %LOCALAPPDATA%\node, put it on
/// this process's PATH and persist it to the user PATH (no admin rights).
#[cfg(windows)]
fn install_node_zip() -> std::io::Result<()> {
    let version = "v22.14.0";
    let target = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| std::io::Error::other("no LOCALAPPDATA"))?
        .join("node");
    std::fs::create_dir_all(&target)?;
    let archive = target.join("node.zip");
    let url = format!("https://nodejs.org/dist/{version}/node-{version}-win-x64.zip");
    let fetched = run(Path::new("curl"), &["-fsSL", "-o", &archive.display().to_string(), &url], None)?;
    if !fetched.status.success() {
        return Err(std::io::Error::other("curl could not download Node"));
    }
    let unpacked = run(
        Path::new("tar"),
        &["-xf", &archive.display().to_string(), "-C", &target.display().to_string(), "--strip-components=1"],
        None,
    )?;
    if !unpacked.status.success() {
        return Err(std::io::Error::other("tar could not unpack Node"));
    }
    let _ = std::fs::remove_file(&archive);
    prepend_path(&target);
    if let Some(path) = std::env::var_os("PATH") {
        let value = path.to_string_lossy().replace('\'', "''");
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("[Environment]::SetEnvironmentVariable('Path','{value}','User')"),
            ])
            .output();
    }
    Ok(())
}

fn qmd_works(path: &Path) -> bool {
    run(path, &["--version"], None)
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn slug(text: &str) -> String {
    let mut out: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    out.trim_matches('-').chars().take(40).collect()
}

fn short_hash(path: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    format!("{:08x}", hasher.finish() as u32)
}

/// Where an existing qmd collection points, if it exists at all. `None` also
/// covers qmd failing to answer, in which case the caller tries to add.
fn collection_path(qmd: &Path, cwd: &Path, name: &str) -> Option<PathBuf> {
    let show = run(qmd, &["collection", "show", name], Some(cwd)).ok()?;
    if !show.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&show.stdout);
    text.lines()
        .find_map(|line| line.trim().strip_prefix("Path:"))
        .map(|path| PathBuf::from(path.trim()))
}

/// Put a runnable binary on the durable user PATH (`~/.local/bin`) so the
/// scheduled job can find it even when it lives elsewhere (distro package,
/// npm prefix, private Node tarball).
#[cfg(unix)]
fn adopt_binary(binary: &Path, name: &str) {
    let Some(bin) = local_bin() else { return };
    if binary.parent() == Some(bin.as_path()) {
        return;
    }
    let _ = std::fs::create_dir_all(&bin);
    let dest = bin.join(name);
    let _ = std::fs::remove_file(&dest);
    let _ = std::os::unix::fs::symlink(binary, dest);
}

#[cfg(windows)]
fn adopt_binary(_binary: &Path, _name: &str) {}

/// Symlink the current node/npm/npx/qmd into `~/.local/bin`.
fn adopt_runtime() {
    for name in ["node", "npm", "npx", "qmd"] {
        if let Some(path) = which(name) {
            if let Ok(resolved) = path.canonicalize() {
                adopt_binary(&resolved, name);
            }
        }
    }
}

/// Resolve a runnable qmd, installing Node and qmd when needed. Errors carry a
/// human-readable reason so the caller can report instead of aborting.
fn install_qmd_path() -> std::result::Result<PathBuf, String> {
    if let Some(bin) = local_bin() {
        prepend_path(&bin);
    }
    adopt_runtime();
    if let Some(path) = which("qmd") {
        if qmd_works(&path) {
            return Ok(path);
        }
    }
    let npm = ensure_node().ok_or_else(|| "npm not found and Node could not be installed".to_string())?;
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let prefix = home.join(".local");
    let installed = run(&npm, &["install", "-g", "@tobilu/qmd", "--prefix", &prefix.display().to_string()], None)
        .map(|o| o.status.success())
        .unwrap_or(false)
        || run(&npm, &["install", "-g", "@tobilu/qmd"], None)
            .map(|o| o.status.success())
            .unwrap_or(false);
    if let Some(bin) = local_bin() {
        prepend_path(&bin);
    }
    if !installed {
        return Err("npm install -g @tobilu/qmd failed".into());
    }
    match which("qmd") {
        Some(path) if qmd_works(&path) => Ok(path),
        _ => Err("qmd not runnable after install".into()),
    }
}

/// Public install-only entry point (`wayfinder deps --install`).
pub fn install_qmd() -> Value {
    match install_qmd_path() {
        Ok(path) => json!({"status": "installed", "path": path.display().to_string()}),
        Err(detail) => json!({"status": "failed", "detail": detail}),
    }
}

/// Install qmd, create a private index inside the vault, and embed it.
pub fn ensure_qmd(vault: &Path) -> Value {
    let qmd = match install_qmd_path() {
        Ok(path) => path,
        Err(detail) => {
            let status = if detail.contains("npm not found") { "skipped" } else { "failed" };
            return json!({"status": status, "detail": detail});
        }
    };
    let canonical = vault
        .canonicalize()
        .unwrap_or_else(|_| vault.to_path_buf());
    let name = slug(&vault.file_name().unwrap_or_default().to_string_lossy());
    let base = if name.is_empty() { "brain".to_string() } else { name };
    // A prior run (or another vault with the same folder name) can leave a
    // collection pointing somewhere else. Rather than remove it (qmd can
    // segfault on remove under an old Node and leave the name busy), fall
    // through to a path-suffixed name so every vault owns a distinct index.
    let mut name = base.clone();
    let mut already = false;
    if let Some(current) = collection_path(&qmd, &canonical, &name) {
        if current == canonical {
            already = true;
        } else {
            let suffix = short_hash(&canonical);
            for attempt in 0..10 {
                name = if attempt == 0 {
                    format!("{base}-{suffix}")
                } else {
                    format!("{base}-{suffix}-{attempt}")
                };
                match collection_path(&qmd, &canonical, &name) {
                    None => break,
                    Some(path) if path == canonical => {
                        already = true;
                        break;
                    }
                    Some(_) => continue,
                }
            }
        }
    }
    let root = canonical.display().to_string();
    let added = already
        || run(&qmd, &["collection", "add", &root, "--name", &name], Some(&canonical))
            .map(|o| o.status.success())
            .unwrap_or(false)
        // qmd can crash on exit after writing the collection (seen under an
        // old Node: segfault, exit 139, collection nonetheless registered).
        || collection_path(&qmd, &canonical, &name).as_deref() == Some(canonical.as_path());
    if !added {
        return json!({"status": "collection_failed", "collection": name});
    }
    let summary = format!("Personal second brain at {root} — wiki notes, daily log, entities, jobs");
    let _ = run(&qmd, &["context", "add", &name, "/", &summary], Some(&canonical));
    // New or edited notes only enter the keyword index on `update`; skip it and
    // search silently misses them until a manual pass.
    let _ = run(&qmd, &["update"], Some(&canonical));
    let embedded = run(&qmd, &["embed", "-c", &name], Some(&canonical))
        .map(|o| o.status.success())
        .unwrap_or(false);
    json!({
        "status": if embedded { "indexed" } else { "indexed_not_embedded" },
        "collection": name,
        "embedded": embedded
    })
}

/// Install the Obsidian desktop app when the platform has a package manager.
pub fn install_obsidian() -> Value {
    if obsidian_present() {
        return json!({"status": "already_installed"});
    }
    if cfg!(target_os = "windows") {
        if let Some(winget) = which("winget") {
            let ok = run(
                &winget,
                &["install", "--id", "Obsidian.Obsidian", "-e", "--silent", "--accept-package-agreements", "--accept-source-agreements"],
                None,
            )
            .map(|o| o.status.success())
            .unwrap_or(false);
            return json!({"status": if ok { "installed" } else { "failed" }, "via": "winget",
                          "detail": "install Obsidian from obsidian.md if this failed"});
        }
    }
    if let Some(flatpak) = which("flatpak") {
        // A flathub remote can exist for the user and system at once, which makes
        // an unqualified `flatpak install flathub` fail to choose. Install to the
        // user remote when possible so no admin prompt is needed.
        let _ = run(
            &flatpak,
            &["remote-add", "--user", "--if-not-exists", "flathub", "https://flathub.org/repo/flathub.flatpakrepo"],
            None,
        );
        let mut result = run(&flatpak, &["install", "--user", "-y", "--noninteractive", "flathub", "md.obsidian.Obsidian"], None);
        if !result.as_ref().map(|o| o.status.success()).unwrap_or(false) {
            let system_has = run(&flatpak, &["remotes", "--system", "--columns=name"], None)
                .map(|o| String::from_utf8_lossy(&o.stdout).contains("flathub"))
                .unwrap_or(false);
            if system_has {
                let prefix = which("pkexec");
                result = match prefix {
                    Some(pk) => run(
                        &pk,
                        &[flatpak.display().to_string().as_str(), "install", "--system", "-y", "--noninteractive", "flathub", "md.obsidian.Obsidian"],
                        None,
                    ),
                    None => run(&flatpak, &["install", "--system", "-y", "--noninteractive", "flathub", "md.obsidian.Obsidian"], None),
                };
            }
        }
        let ok = result.as_ref().map(|o| o.status.success()).unwrap_or(false);
        let detail = result
            .map(|o| String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or_default().to_string())
            .unwrap_or_default();
        return json!({"status": if ok { "installed" } else { "failed" }, "via": "flatpak", "detail": detail});
    }
    if let Some(brew) = which("brew") {
        let ok = run(&brew, &["install", "--cask", "obsidian"], None)
            .map(|o| o.status.success())
            .unwrap_or(false);
        return json!({"status": if ok { "installed" } else { "failed" }, "via": "brew"});
    }
    if let Some(snap) = which("snap") {
        let ok = run(&snap, &["install", "obsidian", "--classic"], None)
            .map(|o| o.status.success())
            .unwrap_or(false);
        return json!({"status": if ok { "installed" } else { "failed" }, "via": "snap"});
    }
    json!({"status": "skipped", "detail": "no supported package manager; install Obsidian manually"})
}

/// True when an Obsidian binary is already present somewhere obvious.
pub fn obsidian_present() -> bool {
    which("obsidian").is_some()
        || Path::new("/var/lib/flatpak/exports/bin/md.obsidian.Obsidian").exists()
        || dirs::home_dir()
            .map(|h| h.join(".local/share/flatpak/exports/bin/md.obsidian.Obsidian").exists())
            .unwrap_or(false)
}

const UNIT: &str = "wayfinder-librarian";

/// Schedule the weekly librarian pass with the platform's own scheduler.
pub fn schedule(binary: &Path, vault: &Path) -> Result<Value> {
    if cfg!(windows) {
        let task = format!(
            "\"{}\" refresh --vault \"{}\"",
            binary.display(),
            vault.display()
        );
        let output = Command::new("schtasks")
            .args(["/Create", "/F", "/SC", "WEEKLY", "/D", "SUN", "/ST", "07:30", "/TN", "Wayfinder Librarian", "/TR", &task])
            .output()?;
        return Ok(if output.status.success() {
            json!({"status": "scheduled", "via": "schtasks", "when": "Sundays 07:30"})
        } else {
            json!({"status": "failed", "detail": String::from_utf8_lossy(&output.stderr).trim()})
        });
    }
    if cfg!(target_os = "macos") {
        let home = dirs::home_dir().ok_or_else(|| {
            crate::error::WfError::Configuration("no home directory".into())
        })?;
        let plist = home.join(format!("Library/LaunchAgents/com.ozark.{UNIT}.plist"));
        std::fs::create_dir_all(plist.parent().unwrap_or(&home))?;
        let path_env = format!(
            "{}:/usr/local/bin:/usr/bin:/bin",
            home.join(".local/bin").display()
        );
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>com.ozark.{UNIT}</string>\n<key>ProgramArguments</key><array><string>{}</string><string>refresh</string><string>--vault</string><string>{}</string></array>\n<key>EnvironmentVariables</key><dict><key>PATH</key><string>{}</string></dict>\n<key>StartCalendarInterval</key><dict><key>Weekday</key><integer>0</integer><key>Hour</key><integer>7</integer><key>Minute</key><integer>30</integer></dict>\n<key>RunAtLoad</key><false/>\n</dict></plist>\n",
            binary.display(),
            vault.display(),
            path_env
        );
        std::fs::write(&plist, body)?;
        let _ = Command::new("launchctl").arg("load").arg(&plist).output();
        return Ok(json!({"status": "scheduled", "via": "launchd", "path": plist.display().to_string()}));
    }
    let home = dirs::home_dir().ok_or_else(|| {
        crate::error::WfError::Configuration("no home directory".into())
    })?;
    let unit_dir = home.join(".config/systemd/user");
    std::fs::create_dir_all(&unit_dir)?;
    std::fs::write(
        unit_dir.join(format!("{UNIT}.service")),
        format!(
            "[Unit]\nDescription=Wayfinder refresh pass\n\n[Service]\nType=oneshot\nEnvironment=PATH={}:/usr/local/bin:/usr/bin:/bin\nExecStart={} refresh --vault {}\n",
            home.join(".local/bin").display(),
            binary.display(),
            vault.display()
        ),
    )?;
    std::fs::write(
        unit_dir.join(format!("{UNIT}.timer")),
        format!(
            "[Unit]\nDescription=Weekly Wayfinder librarian pass\n\n[Timer]\nOnCalendar=Sun 07:30\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
        ),
    )?;
    let _ = Command::new("systemctl").args(["--user", "daemon-reload"]).output();
    let enabled = Command::new("systemctl")
        .args(["--user", "enable", "--now", &format!("{UNIT}.timer")])
        .output()?;
    Ok(if enabled.status.success() {
        json!({"status": "scheduled", "via": "systemd", "when": "Sundays 07:30"})
    } else {
        json!({"status": "written_not_enabled", "detail": String::from_utf8_lossy(&enabled.stderr).trim()})
    })
}
