//! Vault-side Obsidian configuration.
//!
//! A second brain is meant to be opened in Obsidian: daily notes, templates,
//! attachments and graph view already pointed at the right folders. This module
//! only writes files that are missing, so an existing vault keeps its settings.

use std::path::Path;

use crate::error::Result;

pub const ATTACHMENTS: &str = "99 - Attachments";

const APP: &str = r#"{
  "attachmentFolderPath": "99 - Attachments",
  "newFileLocation": "folder",
  "newFileFolderPath": "00 - Inbox",
  "alwaysUpdateLinks": true,
  "useMarkdownLinks": false,
  "showLineNumber": true,
  "trashOption": "local"
}
"#;

const APPEARANCE: &str = r#"{
  "theme": "obsidian",
  "baseFontSize": 16,
  "showViewHeader": true
}
"#;

const CORE_PLUGINS: &str = r#"[
  "file-explorer",
  "global-search",
  "switcher",
  "graph",
  "backlink",
  "outgoing-link",
  "tag-pane",
  "page-preview",
  "daily-notes",
  "templates",
  "outline",
  "word-count",
  "file-recovery"
]
"#;

const DAILY_NOTES: &str = r#"{
  "folder": "01 - Daily Notes",
  "format": "YYYY-MM-DD",
  "template": "templates/daily-note.md",
  "autorun": false
}
"#;

const TEMPLATES: &str = r#"{
  "folder": "templates",
  "dateFormat": "YYYY-MM-DD",
  "timeFormat": "HH:mm"
}
"#;

fn write_if_missing(root: &Path, rel: &str, body: &str) -> Result<bool> {
    let path = root.join(rel);
    if path.exists() {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, body)?;
    Ok(true)
}

/// Configure `root` as an Obsidian vault. Returns the files created.
pub fn ensure_vault(root: &Path) -> Result<Vec<String>> {
    std::fs::create_dir_all(root.join(ATTACHMENTS))?;
    let mut created = Vec::new();
    for (rel, body) in [
        (".obsidian/app.json", APP),
        (".obsidian/appearance.json", APPEARANCE),
        (".obsidian/core-plugins.json", CORE_PLUGINS),
        (".obsidian/daily-notes.json", DAILY_NOTES),
        (".obsidian/templates.json", TEMPLATES),
        (".obsidian/graph.json", "{\"collapse-filter\": false}\n"),
    ] {
        if write_if_missing(root, rel, body)? {
            created.push(rel.to_string());
        }
    }
    Ok(created)
}

/// True when the vault already carries Obsidian settings.
pub fn is_vault(root: &Path) -> bool {
    root.join(".obsidian/app.json").exists()
}
