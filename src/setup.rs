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

/// Install Node when it is missing, using whichever package manager exists.
fn ensure_node() -> Result<Option<PathBuf>> {
    if let Some(npm) = which("npm") {
        return Ok(Some(npm));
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
            return Ok(None);
        }
        let mut args: Vec<String> = prefix;
        args.push(apt.display().to_string());
        args.extend(["install", "-y", "nodejs", "npm"].map(str::to_string));
        if let Some(exec) = args.first().cloned() {
            let rest: Vec<String> = args[1..].to_vec();
            let borrowed: Vec<&str> = rest.iter().map(String::as_str).collect();
            let _ = run(Path::new(&exec), &borrowed, None);
        }
        return Ok(which("npm"));
    } else {
        None
    };
    if let Some((bin, args)) = attempt {
        let _ = run(&bin, &args, None);
    }
    Ok(which("npm"))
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

/// Install qmd, create a private index inside the vault, and embed it.
pub fn ensure_qmd(vault: &Path) -> Value {
    let Some(npm) = (match ensure_node() {
        Ok(value) => value,
        Err(_) => None,
    }) else {
        return json!({"status": "skipped", "detail": "npm not found and Node could not be installed"});
    };
    if which("qmd").is_none() {
        let installed = run(&npm, &["install", "-g", "@tobilu/qmd"], None)
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !installed {
            return json!({"status": "failed", "detail": "npm install -g @tobilu/qmd failed"});
        }
    }
    let Some(qmd) = which("qmd") else {
        return json!({"status": "failed", "detail": "qmd not on PATH after install"});
    };
    let canonical = vault
        .canonicalize()
        .unwrap_or_else(|_| vault.to_path_buf());
    let name = slug(&vault.file_name().unwrap_or_default().to_string_lossy());
    let name = if name.is_empty() { "brain".to_string() } else { name };
    // A prior run (or another vault with the same folder name) can leave a
    // collection pointing somewhere else; drop it so the index stays true.
    let mut already = false;
    if let Ok(show) = run(&qmd, &["collection", "show", &name], Some(&canonical)) {
        let text = String::from_utf8_lossy(&show.stdout).to_string();
        let current = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("Path:"))
            .map(|path| PathBuf::from(path.trim()));
        if current.as_deref() == Some(canonical.as_path()) {
            already = true;
        } else {
            let _ = run(&qmd, &["collection", "remove", &name], Some(&canonical));
        }
    }
    let root = canonical.display().to_string();
    let added = already
        || run(&qmd, &["collection", "add", &root, "--name", &name], Some(&canonical))
            .map(|o| o.status.success())
            .unwrap_or(false);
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
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>com.ozark.{UNIT}</string>\n<key>ProgramArguments</key><array><string>{}</string><string>refresh</string><string>--vault</string><string>{}</string></array>\n<key>StartCalendarInterval</key><dict><key>Weekday</key><integer>0</integer><key>Hour</key><integer>7</integer><key>Minute</key><integer>30</integer></dict>\n<key>RunAtLoad</key><false/>\n</dict></plist>\n",
            binary.display(),
            vault.display()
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
            "[Unit]\nDescription=Wayfinder refresh pass\n\n[Service]\nType=oneshot\nExecStart={} refresh --vault {}\n",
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
