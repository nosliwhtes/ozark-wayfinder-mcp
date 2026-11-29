//! Bounded, deterministic Markdown scan. Directory order is sorted per directory,
//! the budget counts entries, hidden names are skipped, symlinked files are not opened.

use crate::error::{Result, WfError};
use crate::paths::{checked_join, RelativePath};
use crate::retrieval::analyze;
use crate::settings::Settings;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_ERRORS: usize = 20;

pub struct ScanOutcome {
    pub rows: Vec<Value>,
    pub status: Value,
}

pub fn read_snapshot(settings: &Settings, relative: &RelativePath) -> Result<(String, String)> {
    let path = checked_join(&settings.vault_root, relative.parts(), true)?;
    let mut file = std::fs::File::open(&path)?;
    let mut buffer = Vec::new();
    let limit = settings.max_file_bytes + 1;
    file.by_ref().take(limit).read_to_end(&mut buffer)?;
    if buffer.len() as u64 > settings.max_file_bytes {
        return Err(WfError::Filesystem("file exceeds max_file_bytes".into()));
    }
    let text = String::from_utf8(buffer.clone())
        .map_err(|_| WfError::Filesystem("file is not valid UTF-8".into()))?;
    let revision = crate::digest::sha256_hex(&buffer);
    Ok((text, revision))
}

pub fn scan_markdown(settings: &Settings, terms: &HashSet<String>, query: &str) -> Result<ScanOutcome> {
    let mut rows = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    let mut count = 0usize;
    let mut opened = 0usize;
    let mut limited = false;
    let started = std::time::Instant::now();
    let mut stack: Vec<PathBuf> = vec![settings.vault_root.clone()];

    while let Some(root) = stack.pop() {
        if count >= settings.max_files {
            limited = true;
            break;
        }
        let room = settings.max_files - count;
        let directory = root
            .strip_prefix(&settings.vault_root)
            .unwrap_or(Path::new(""))
            .to_string_lossy()
            .replace('\\', "/");
        let mut entries: Vec<(String, bool, bool)> = Vec::new();
        let listing = match std::fs::read_dir(&root) {
            Ok(listing) => listing,
            Err(_) => {
                if errors.len() < MAX_ERRORS {
                    errors.push(json!({"code": "walk_error", "detail": "unreadable_directory"}));
                }
                continue;
            }
        };
        for entry in listing {
            let Ok(entry) = entry else { continue };
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            entries.push((name, file_type.is_dir(), file_type.is_symlink()));
            if entries.len() > room {
                break;
            }
        }
        if entries.len() > room {
            limited = true;
            entries.truncate(room);
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut descend = Vec::new();
        for (name, is_dir, is_link) in entries {
            count += 1;
            if name.starts_with('.') {
                continue;
            }
            let rel = if directory.is_empty() {
                name.clone()
            } else {
                format!("{directory}/{name}")
            };
            match settings.permitted(&rel, is_dir) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => {
                    if errors.len() < MAX_ERRORS {
                        errors.push(json!({"code": "invalid_entry"}));
                    }
                    continue;
                }
            }
            if is_dir {
                descend.push(root.join(&name));
                continue;
            }
            if !name.ends_with(".md") || is_link {
                continue;
            }
            let relative = match RelativePath::parse(&rel, true) {
                Ok(relative) => relative,
                Err(_) => {
                    if errors.len() < MAX_ERRORS {
                        errors.push(json!({"code": "invalid_entry"}));
                    }
                    continue;
                }
            };
            let (text, revision) = match read_snapshot(settings, &relative) {
                Ok(snapshot) => snapshot,
                Err(_) => {
                    if errors.len() < MAX_ERRORS {
                        errors.push(json!({"path": rel, "code": "unreadable"}));
                    }
                    continue;
                }
            };
            opened += 1;
            let analysis = analyze(&text, query)?;
            let lines: Vec<&str> = text.lines().collect();
            let fallback = lines
                .iter()
                .position(|line| {
                    let folded = line.to_lowercase();
                    terms.iter().any(|term| folded.contains(term))
                })
                .map(|index| index + 1)
                .unwrap_or(0);
            let line = if analysis.line != 0 { analysis.line } else { fallback };
            if line == 0 {
                continue;
            }
            let snippet: String = lines
                .get(line - 1)
                .unwrap_or(&"")
                .chars()
                .take(800)
                .collect();
            let citation = format!("{rel}:{line}");
            rows.push(json!({
                "content": snippet,
                "path": rel,
                "citation": citation,
                "line": line,
                "revision": revision,
                "source_status": "opened",
                "backend": "markdown",
                "tier": settings.tier(&rel),
                "tier_rule": "configured_roots",
                "score": analysis.score,
                "relevance_reasons": analysis.explanations,
                "metadata": Value::Object(analysis.metadata.clone()),
                "metadata_status": analysis.metadata_status,
                "provenance": [{"backend": "markdown", "citation": citation}],
            }));
        }
        stack.extend(descend.into_iter().rev());
    }

    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    let mut status: Map<String, Value> = Map::new();
    status.insert(
        "status".into(),
        Value::String((if errors.is_empty() && !limited { "ok" } else { "degraded" }).into()),
    );
    status.insert("errors".into(), Value::Array(errors.clone()));
    status.insert("entries_visited".into(), json!(count));
    status.insert("files_opened".into(), json!(opened));
    status.insert("unreadable_count".into(), json!(errors.len()));
    status.insert(
        "coverage".into(),
        Value::String((if errors.is_empty() && !limited { "complete" } else { "partial" }).into()),
    );
    status.insert("elapsed_ms".into(), json!((elapsed * 1000.0).round() / 1000.0));
    if limited {
        status.insert("code".into(), Value::String("scan_limit".into()));
    }
    if errors.len() >= MAX_ERRORS {
        status.insert("errors_truncated".into(), Value::Bool(true));
    }
    Ok(ScanOutcome {
        rows,
        status: Value::Object(status),
    })
}
