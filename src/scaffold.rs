//! `init` scaffolding: turn an empty directory into a working second brain.
//!
//! Structure, retrieval contract and checkpoint discipline are shipped as text
//! templates compiled into the binary (`templates/stack/...`), then rendered for
//! the recipient. Everything is idempotent: existing files are never clobbered.

use crate::error::Result;
use std::path::Path;

/// Directories every stack gets, in the order the index expects them.
const DIRS: [&str; 9] = [
    "00 - Inbox",
    "01 - Daily Notes",
    "entities",
    "concepts",
    "comparisons",
    "syntheses",
    "sources",
    "Resources/Jobs",
    "templates",
];

const FILES: [(&str, &str); 16] = [
    ("VAULT-INDEX.md", include_str!("../templates/stack/VAULT-INDEX.md")),
    ("AGENT-RETRIEVAL.md", include_str!("../templates/stack/AGENT-RETRIEVAL.md")),
    ("AGENT-RULES.md", include_str!("../templates/stack/AGENT-RULES.md")),
    ("templates/entity.md", include_str!("../templates/stack/entity-template.md")),
    ("templates/job.md", include_str!("../templates/stack/job-template.md")),
    ("00 - Inbox/00 - Inbox.md", include_str!("../templates/stack/inbox-index.md")),
    (
        "01 - Daily Notes/01 - Daily Notes.md",
        include_str!("../templates/stack/daily-index.md"),
    ),
    (
        "01 - Daily Notes/Daily Note Template.md",
        include_str!("../templates/stack/daily-note.md"),
    ),
    ("entities/entities.md", include_str!("../templates/stack/entities-index.md")),
    ("concepts/concepts.md", include_str!("../templates/stack/concepts-index.md")),
    (
        "comparisons/comparisons.md",
        include_str!("../templates/stack/comparisons-index.md"),
    ),
    ("syntheses/syntheses.md", include_str!("../templates/stack/syntheses-index.md")),
    ("sources/sources.md", include_str!("../templates/stack/sources-index.md")),
    (
        "Resources/Jobs/Jobs.md",
        include_str!("../templates/stack/jobs-index.md"),
    ),
    (
        "templates/templates.md",
        include_str!("../templates/stack/templates-index.md"),
    ),
    ("entities/you.md", include_str!("../templates/stack/seed-you.md")),
];

/// Create the stack skeleton under `root`. Returns the list of created paths.
pub fn create_stack(root: &Path, owner: &str) -> Result<Vec<String>> {
    let mut created = Vec::new();
    for dir in DIRS {
        let path = root.join(dir);
        if !path.is_dir() {
            std::fs::create_dir_all(&path)?;
            created.push(format!("{dir}/"));
        }
    }
    for (relative, template) in FILES {
        let path = root.join(relative);
        if path.exists() {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, render(template, owner, root))?;
        created.push(relative.to_string());
    }
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let daily = root.join(format!("01 - Daily Notes/{today}.md"));
    if !daily.exists() {
        let template = render(include_str!("../templates/stack/daily-note.md"), owner, root)
            .replace("HH:MM", &chrono::Local::now().format("%H:%M").to_string());
        std::fs::write(&daily, template)?;
        created.push(format!("01 - Daily Notes/{today}.md"));
    }
    Ok(created)
}

/// Minimal value substitution. Unknown placeholders stay literal so a broken
/// template is visible rather than silently blank.
fn render(template: &str, owner: &str, root: &Path) -> String {
    let vault = root.display().to_string();
    template
        .replace("{{OWNER}}", owner)
        .replace("{{DATE}}", &chrono::Local::now().format("%Y-%m-%d").to_string())
        .replace("{{VAULT}}", &vault)
}

/// Files whose absence means the stack was never scaffolded (or was gutted).
pub const REQUIRED: [&str; 4] = [
    "VAULT-INDEX.md",
    "AGENT-RETRIEVAL.md",
    "AGENT-RULES.md",
    "01 - Daily Notes/Daily Note Template.md",
];

pub fn missing(root: &Path) -> Vec<&'static str> {
    REQUIRED
        .into_iter()
        .filter(|relative| !root.join(relative).is_file())
        .collect()
}
