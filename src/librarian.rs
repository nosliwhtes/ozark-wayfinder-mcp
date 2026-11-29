//! `librarian`: the weekly housekeeping pass.
//!
//! Deterministic, no model, no network. It looks for the decay that makes a
//! second brain unusable — missing folder indexes, notes with no `type`, an
//! inbox that turned into a graveyard, broken `[[links]]`, a missing daily note
//! — fixes what is safe to fix, and writes one report the owner can act on.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::error::Result;
use crate::obsidian;

const REPORT: &str = "00 - Inbox/Librarian Report.md";
const SKIP_DIRS: [&str; 7] = [".obsidian", ".qmd", ".git", "99 - Attachments", "node_modules", ".trash", "templates"];
const EXEMPT_TYPE: [&str; 7] = ["sources", "concepts", "comparisons", "syntheses", "templates", "Resources", "99 - Attachments"];

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>, depth: usize) -> Result<()> {
    if depth > 4 {
        return Ok(());
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk(root, &path, out, depth + 1)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
    Ok(())
}

fn note_stems(root: &Path) -> Result<BTreeSet<String>> {
    let mut files = Vec::new();
    walk(root, root, &mut files, 0)?;
    Ok(files
        .into_iter()
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .collect())
}

fn index_required(path: &Path, root: &Path) -> bool {
    let depth = path.strip_prefix(root).map(|p| p.components().count()).unwrap_or(9);
    depth <= 2
}

/// Run the pass. `dry` skips all writes. Returns a machine summary.
pub fn run(root: &Path, dry: bool) -> Result<Value> {
    let mut files = Vec::new();
    walk(root, root, &mut files, 0)?;
    let stems = note_stems(root)?;
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();

    let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
    for file in &files {
        if let Some(parent) = file.parent() {
            dirs.insert(parent.to_path_buf());
        }
    }

    let mut missing_indexes = Vec::new();
    let mut untyped = Vec::new();
    let mut stale_inbox = Vec::new();
    let mut broken_links = BTreeSet::new();

    for dir in &dirs {
        if !index_required(dir, root) || dir == root {
            continue;
        }
        let Some(name) = dir.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if !dir.join(format!("{name}.md")).exists() {
            missing_indexes.push(
                dir.strip_prefix(root)
                    .unwrap_or(dir)
                    .join(format!("{name}.md"))
                    .to_string_lossy()
                    .to_string(),
            );
        }
    }
    for file in &files {
        let relative = file.strip_prefix(root).unwrap_or(file).to_string_lossy().to_string();
        let first = relative.split('/').next().unwrap_or("");
        if !EXEMPT_TYPE.contains(&first) {
            if let Ok(body) = std::fs::read_to_string(file) {
                let head: String = body.lines().take(12).collect::<Vec<_>>().join("\n");
                if !head.contains("type:") {
                    untyped.push(relative.clone());
                }
            }
        }
        if relative.starts_with("00 - Inbox/") && !relative.ends_with("Librarian Report.md") {
            let age_days = std::fs::metadata(file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|d| d.as_secs() / 86_400)
                .unwrap_or(0);
            if age_days >= 7 {
                stale_inbox.push(json!({"path": relative, "age_days": age_days}));
            }
        }
        if let Ok(body) = std::fs::read_to_string(file) {
            for link in links(&body) {
                if !stems.contains(&link.to_lowercase()) {
                    broken_links.insert(link);
                }
            }
        }
    }

    let daily = format!("01 - Daily Notes/{today}.md");
    let missing_daily = !root.join(&daily).exists();
    if missing_daily && !dry {
        let template = root.join("01 - Daily Notes/Daily Note Template.md");
        let body = std::fs::read_to_string(template).unwrap_or_else(|_| format!("# {today}\n\n"));
        std::fs::write(
            root.join(&daily),
            body.replace("{{DATE}}", &today)
                .replace("HH:MM", &chrono::Local::now().format("%H:%M").to_string()),
        )?;
    }
    if !dry {
        obsidian::ensure_vault(root)?;
    }

    let broken: Vec<&String> = broken_links.iter().collect();
    let summary = json!({
        "vault": root.display().to_string(),
        "dry_run": dry,
        "notes": files.len(),
        "missing_indexes": missing_indexes,
        "untyped_notes": untyped.len(),
        "stale_inbox": stale_inbox,
        "broken_links": broken,
        "missing_daily_note": missing_daily,
        "report": if dry { Value::Null } else { json!(REPORT) }
    });

    if !dry {
        std::fs::write(root.join(REPORT), render_report(&summary))?;
    }
    Ok(summary)
}

fn links(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("]]") else { break };
        let target = rest[..end].split('|').next().unwrap_or("").trim();
        let target = target.strip_suffix(".md").unwrap_or(target);
        if !target.is_empty() && !target.contains('/') {
            found.push(target.to_string());
        }
        rest = &rest[end + 2..];
    }
    found
}

fn render_report(summary: &Value) -> String {
    let list = |key: &str| -> String {
        match summary.get(key).and_then(|v| v.as_array()) {
            Some(items) if !items.is_empty() => items
                .iter()
                .map(|v| {
                    let text = v
                        .get("path")
                        .and_then(|p| p.as_str())
                        .map(str::to_owned)
                        .unwrap_or_else(|| v.as_str().unwrap_or("").to_string());
                    format!("- {text}")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            _ => "- none".into(),
        }
    };
    let mut out = String::new();
    out.push_str("---\ntype: report\ntags: [librarian]\n---\n\n# Librarian Report\n\n");
    out.push_str(&format!(
        "Run {} · {} notes scanned.\n\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M"),
        summary.get("notes").and_then(|v| v.as_u64()).unwrap_or(0)
    ));
    out.push_str(&format!("## Missing folder indexes\n\n{}\n\n", list("missing_indexes")));
    out.push_str(&format!("## Broken links\n\n{}\n\n", list("broken_links")));
    out.push_str(&format!("## Inbox older than a week\n\n{}\n\n", list("stale_inbox")));
    out.push_str(&format!(
        "## Notes with no `type:` frontmatter\n\n{} notes. Promote or annotate them.\n",
        summary.get("untyped_notes").and_then(|v| v.as_u64()).unwrap_or(0)
    ));
    if summary.get("missing_daily_note").and_then(|v| v.as_bool()) == Some(true) {
        out.push_str("\n## Daily note\n\nToday's daily note was missing and has been created.\n");
    }
    out.push_str("\nDelete or archive this report after working through it.\n");
    out
}
