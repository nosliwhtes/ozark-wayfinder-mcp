//! Point-in-time health. Never runs a backend or indexes a note.

use crate::error::Result;
use crate::paths::{absolute_non_symlink, RelativePath};
use crate::settings::Settings;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const ROOT_CHECK_BUDGET: usize = 64;
pub const ROOT_DEPTH: usize = 64;

fn markdown_descriptor(
    status: &str,
    code: Option<&str>,
    checked: usize,
    unavailable: usize,
    unchecked: usize,
) -> Value {
    let mut block = Map::new();
    block.insert("status".into(), json!(status));
    if let Some(code) = code {
        block.insert("code".into(), json!(code));
    }
    block.insert("mode".into(), json!("bounded_lexical"));
    block.insert("availability".into(), json!("checked"));
    block.insert(
        "coverage".into(),
        json!(if unchecked > 0 || unavailable > 0 {
            "partial"
        } else {
            "complete"
        }),
    );
    block.insert("freshness".into(), json!("read_at_retrieval"));
    block.insert("root_checks".into(), json!(checked));
    block.insert("root_unavailable".into(), json!(unavailable));
    Value::Object(block)
}

fn backend_descriptor(enabled: bool, configured: bool) -> Value {
    json!({
        "status": if !enabled { "disabled" } else if configured { "unknown" } else { "unknown" },
        "compatibility": "not_checked",
        "availability": "not_checked",
        "index_freshness": "unknown",
    })
}

/// Walk one relative root with an O_NOFOLLOW directory open per component.
fn check_root(vault: &Path, root: &str) -> Result<(bool, usize, usize)> {
    let mut current = vault.to_path_buf();
    let mut checked = 0usize;
    if root.is_empty() {
        return Ok((vault.is_dir(), 1, 0));
    }
    let relative = match RelativePath::parse(root, false) {
        Ok(relative) => relative,
        Err(_) => return Ok((false, 1, 1)),
    };
    for (index, part) in relative.parts().iter().take(ROOT_DEPTH).enumerate() {
        if index >= ROOT_DEPTH {
            break;
        }
        checked += 1;
        let next = current.join(part);
        match std::fs::symlink_metadata(&next) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => current = next,
            _ => return Ok((false, checked, 1)),
        }
    }
    Ok((current.is_dir(), checked, 0))
}

fn count_entries(path: &Path, budget: &mut usize) -> usize {
    if *budget == 0 {
        return 0;
    }
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for _entry in entries.flatten() {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            count += 1;
        }
    }
    count
}

pub fn health(settings: &Settings) -> Result<Value> {
    let vault = match absolute_non_symlink(&settings.vault_root, "vault_root") {
        Ok(path) => path,
        Err(_) => {
            return Ok(json!({
                "status": "error",
                "markdown": markdown_descriptor("error", Some("root_unavailable"), 0, 0, 0),
                "backends": {
                    "qmd": backend_descriptor(false, false),
                    "mnemosyne": backend_descriptor(settings.enable_mnemosyne, settings.mnemosyne_db.is_some()),
                },
                "policy": {"read_scope": scope(settings), "exclusions_take_precedence": true},
                "capabilities": capabilities(settings),
            }))
        }
    };
    let roots: Vec<String> = if settings.read_roots.is_empty() {
        vec![String::new()]
    } else {
        settings.read_roots.clone()
    };
    let mut checked = 0usize;
    let mut unavailable = 0usize;
    let mut excluded = 0usize;
    let mut available_roots: Vec<PathBuf> = Vec::new();
    for root in &roots {
        if checked >= ROOT_CHECK_BUDGET {
            break;
        }
        let excluded_root = settings
            .excluded_roots
            .iter()
            .any(|item| crate::paths::is_under(root, item));
        if excluded_root {
            excluded += 1;
            continue;
        }
        let (available, spent, missing) = check_root(&vault, root)?;
        checked += spent.min(ROOT_CHECK_BUDGET - checked);
        if available {
            available_roots.push(vault.join(root));
        } else if missing > 0 {
            unavailable += 1;
        }
    }
    let mut budget = ROOT_CHECK_BUDGET.saturating_sub(checked);
    let mut entries = 0usize;
    for root in &available_roots {
        entries += count_entries(root, &mut budget);
    }
    let uncheckd = 0usize;
    let degraded = unavailable > 0 || checked == 0;
    let mut body = Map::new();
    body.insert(
        "status".into(),
        json!(if degraded { "degraded" } else { "ok" }),
    );
    body.insert(
        "markdown".into(),
        markdown_descriptor(
            if degraded { "degraded" } else { "ok" },
            if unavailable > 0 {
                Some("scope_not_fully_available")
            } else {
                None
            },
            checked,
            unavailable,
            uncheckd,
        ),
    );
    body.insert(
        "scope".into(),
        json!({
            "checked": checked,
            "available": available_roots.len(),
            "unavailable": unavailable,
            "excluded": excluded,
            "unchecked": uncheckd,
            "entries_sampled": entries,
            "depth_limit": ROOT_DEPTH,
        }),
    );
    body.insert(
        "backends".into(),
        json!({
            "qmd": backend_descriptor(false, false),
            "mnemosyne": backend_descriptor(settings.enable_mnemosyne, settings.mnemosyne_db.is_some()),
        }),
    );
    body.insert(
        "policy".into(),
        json!({"read_scope": scope(settings), "exclusions_take_precedence": true}),
    );
    body.insert("capabilities".into(), capabilities(settings));
    body.insert(
        "limits".into(),
        json!({
            "max_files": settings.max_files,
            "max_file_bytes": settings.max_file_bytes,
            "max_errors": crate::scan::MAX_ERRORS,
            "health_root_checks": ROOT_CHECK_BUDGET,
            "health_root_depth": ROOT_DEPTH,
            "qmd_timeout_seconds": settings.qmd_timeout,
        }),
    );
    Ok(Value::Object(body))
}

fn scope(settings: &Settings) -> &'static str {
    if settings.read_roots.is_empty() {
        "vault"
    } else {
        "explicit_roots"
    }
}

fn capabilities(settings: &Settings) -> Value {
    let enabled = settings.enable_checkpoint && !settings.checkpoint_profile_id.trim().is_empty();
    json!({"checkpoint_proposal": enabled, "tool_checkpoint_apply": false})
}
