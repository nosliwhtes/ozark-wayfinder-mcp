//! Host-facing tool operations, one function per MCP tool.

use crate::digest::sha256_hex;
use crate::error::{Result, WfError};
use crate::paths::RelativePath;
use crate::retrieval::{matches_filters, terms_of};
use crate::scan::{read_snapshot, scan_markdown};
use crate::settings::Settings;
use serde_json::{json, Map, Value};
use std::path::Path;

pub const MAX_LIMIT: usize = 50;

fn as_object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn references(
    settings: &Settings,
    query: &str,
    limit: usize,
    filters: &Map<String, Value>,
) -> Result<Value> {
    let trimmed = query.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 2000
        || limit < 1
        || limit > MAX_LIMIT
    {
        return Err(WfError::InvalidInput(
            "query must contain words (max 2000 characters); limit must be 1..50".into(),
        ));
    }
    let terms = terms_of(trimmed);
    if terms.is_empty() {
        return Err(WfError::InvalidInput(
            "query must contain words (max 2000 characters); limit must be 1..50".into(),
        ));
    }
    let outcome = scan_markdown(settings, &terms, trimmed)?;
    let mut results: Vec<Value> = Vec::new();
    for row in outcome.rows {
        if matches_filters(&as_object(row["metadata"].clone()), filters)? {
            results.push(row);
        }
    }
    if settings.enable_episodes {
        if let Some(db) = &settings.episodes_db {
            results.extend(crate::episodes::recall(db, trimmed, limit)?);
        }
    }
    let rank = |tier: &str| match tier {
        "curated" => 0,
        "unclassified" => 1,
        "episodic" => 2,
        _ => 3,
    };
    results.sort_by(|a, b| {
        let ta = rank(a["tier"].as_str().unwrap_or("imported"));
        let tb = rank(b["tier"].as_str().unwrap_or("imported"));
        ta.cmp(&tb)
            .then_with(|| {
                b["provenance"]
                    .as_array()
                    .map(|p| p.len())
                    .unwrap_or(0)
                    .cmp(&a["provenance"].as_array().map(|p| p.len()).unwrap_or(0))
            })
            .then_with(|| {
                b["score"]
                    .as_f64()
                    .unwrap_or(0.0)
                    .partial_cmp(&a["score"].as_f64().unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| {
                a["citation"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["citation"].as_str().unwrap_or(""))
            })
    });
    results.truncate(limit);
    let degraded = outcome.status["status"].as_str() != Some("ok");
    let mut status_out = as_object(outcome.status);
    status_out.insert("positive_hits".into(), json!(results.len()));
    let mut backends = Map::new();
    backends.insert("markdown".into(), Value::Object(status_out));
    backends.insert("qmd".into(), json!({"status": "disabled"}));
    backends.insert(
        "episodic".into(),
        json!({"status": if settings.enable_episodes && settings.episodes_db.is_some() { "live" } else { "disabled" }}),
    );
    backends.insert(
        "mnemosyne".into(),
        json!({"status": if settings.enable_mnemosyne { "disabled" } else { "disabled" }}),
    );
    let resolved = results.len();
    Ok(json!({
        "results": results,
        "backends": Value::Object(backends),
        "resolution": {"budget": settings.max_files, "resolved": resolved},
        "degraded": degraded,
        "qmd": Value::Null,
    }))
}

pub fn recall(settings: &Settings, arguments: &Map<String, Value>) -> Result<Value> {
    let query = arguments
        .get("query")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            WfError::InvalidInput(
                "query must contain words (max 2000 characters); limit must be 1..50".into(),
            )
        })?;
    let limit = match arguments.get("limit") {
        None | Some(Value::Null) => 8usize,
        Some(Value::Number(number)) => number
            .as_u64()
            .map(|v| v as usize)
            .ok_or_else(|| {
                WfError::InvalidInput(
                    "query must contain words (max 2000 characters); limit must be 1..50".into(),
                )
            })?,
        Some(_) => {
            return Err(WfError::InvalidInput(
                "query must contain words (max 2000 characters); limit must be 1..50".into(),
            ))
        }
    };
    let filters = match arguments.get("filters") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => {
            return Err(WfError::InvalidInput(
                "filters must be an object".into(),
            ))
        }
    };
    references(settings, query, limit, &filters)
}

pub fn recall_scan(settings: &Settings, query: &str) -> Result<Value> {
    let trimmed = query.trim();
    let terms = terms_of(trimmed);
    let outcome = scan_markdown(settings, &terms, trimmed)?;
    Ok(json!(outcome.status))
}

pub fn open_passage(settings: &Settings, arguments: &Map<String, Value>) -> Result<Value> {
    let path = arguments.get("path").and_then(|v| v.as_str()).ok_or_else(|| {
        WfError::InvalidInput("path must be a Markdown note path".into())
    })?;
    RelativePath::parse(path, true)?;
    let start_line = match arguments.get("start_line") {
        None | Some(Value::Null) => 1u64,
        Some(Value::Number(value)) => value.as_u64().ok_or_else(|| {
            WfError::InvalidInput(
                "start_line must be positive and line_count must be 1..100".into(),
            )
        })?,
        Some(_) => {
            return Err(WfError::InvalidInput(
                "start_line must be positive and line_count must be 1..100".into(),
            ))
        }
    };
    let line_count = match arguments.get("line_count") {
        None | Some(Value::Null) => 20u64,
        Some(Value::Number(value)) => value.as_u64().ok_or_else(|| {
            WfError::InvalidInput(
                "start_line must be positive and line_count must be 1..100".into(),
            )
        })?,
        Some(_) => {
            return Err(WfError::InvalidInput(
                "start_line must be positive and line_count must be 1..100".into(),
            ))
        }
    };
    if start_line < 1 || !(1..=100).contains(&line_count) {
        return Err(WfError::InvalidInput(
            "start_line must be positive and line_count must be 1..100".into(),
        ));
    }
    let expected = match arguments.get("expected_revision") {
        None | Some(Value::Null) => None,
        Some(Value::String(value))
            if value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit()) =>
        {
            Some(value.clone())
        }
        Some(_) => {
            return Err(WfError::InvalidInput(
                "expected_revision must be a SHA-256 digest".into(),
            ))
        }
    };
    if !settings.permitted(path, false)? {
        return Ok(json!({"status": "denied"}));
    }
    let relative = RelativePath::parse(path, true)?;
    let mut result = Map::new();
    result.insert("path".into(), json!(path));
    result.insert("tier".into(), json!(settings.tier(path)));
    result.insert("backend".into(), json!("markdown"));
    let (text, revision) = match read_snapshot(settings, &relative) {
        Ok(snapshot) => snapshot,
        Err(WfError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            result.insert("status".into(), json!("missing"));
            return Ok(Value::Object(result));
        }
        Err(_) => {
            result.insert("status".into(), json!("unavailable"));
            return Ok(Value::Object(result));
        }
    };
    result.insert("revision".into(), json!(revision));
    if let Some(expected) = expected {
        if revision != expected {
            result.insert("status".into(), json!("stale"));
            return Ok(Value::Object(result));
        }
    }
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        result.insert("status".into(), json!("empty"));
        return Ok(Value::Object(result));
    }
    if start_line as usize > lines.len() {
        result.insert("status".into(), json!("out_of_range"));
        return Ok(Value::Object(result));
    }
    let start_index = start_line as usize - 1;
    let end_exclusive = (start_index + line_count as usize).min(lines.len());
    let content = lines[start_index..end_exclusive].join("\n");
    let mut heading: Option<Value> = None;
    let mut fence: Option<String> = None;
    for (index, line) in lines[..start_line as usize].iter().enumerate() {
        let marker = crate::retrieval::fence_capture(line);
        if let Some(active) = fence.clone() {
            if let Some((run, rest)) = marker {
                if run.starts_with(active.chars().next().unwrap())
                    && run.len() >= active.len()
                    && rest.trim().is_empty()
                {
                    fence = None;
                }
            }
            continue;
        }
        if let Some((run, _rest)) = marker {
            fence = Some(run);
            continue;
        }
        if crate::retrieval::is_heading(line) {
            heading = Some(json!({"line": index + 1, "text": line}));
        }
    }
    let total = content.len()
        + heading
            .as_ref()
            .and_then(|h| h["text"].as_str())
            .map(|t| t.len())
            .unwrap_or(0);
    if total > 16000 {
        result.insert("status".into(), json!("passage_too_large"));
        return Ok(Value::Object(result));
    }
    let end_line = end_exclusive as u64;
    result.insert("status".into(), json!("verified"));
    result.insert("content".into(), json!(content));
    if let Some(heading) = heading {
        result.insert("heading".into(), heading);
    }
    result.insert("start_line".into(), json!(start_line));
    result.insert("end_line".into(), json!(end_line));
    result.insert("citation".into(), json!(format!("{path}:{start_line}-{end_line}")));
    result.insert("source_identity".into(), json!(path));
    result.insert("revision_algorithm".into(), json!("sha256"));
    Ok(Value::Object(result))
}

pub fn checkpoint(settings: &Settings, arguments: &Map<String, Value>) -> Result<Value> {
    let path = arguments.get("path").and_then(|v| v.as_str()).ok_or_else(|| {
        WfError::InvalidInput("path must be a relative Markdown note path".into())
    })?;
    let title = arguments.get("title").and_then(|v| v.as_str()).ok_or_else(|| {
        WfError::InvalidInput("title must be a single nonblank line, max 200 characters".into())
    })?;
    let summary = arguments
        .get("summary")
        .and_then(|v| v.as_str())
        .ok_or_else(|| WfError::InvalidInput("summary must be nonblank, max 4000 characters".into()))?;
    match arguments.get("confirm") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => {
            return Err(WfError::CapabilityDenied);
        }
        Some(_) => return Err(WfError::InvalidInput("confirm must be a boolean".into())),
    }
    crate::checkpoint::propose(settings, path, title, summary)
}

pub fn digest_of(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

pub fn path_exists(vault: &Path, relative: &str) -> bool {
    vault.join(relative).exists()
}

pub fn remember(settings: &Settings, arguments: &Map<String, Value>) -> Result<Value> {
    let db = settings
        .episodes_db
        .as_ref()
        .filter(|_| settings.enable_episodes)
        .ok_or_else(|| WfError::InvalidInput("episodic memory is disabled".into()))?;
    let text = arguments
        .get("text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| WfError::InvalidInput("text is required".into()))?;
    let kind = arguments.get("kind").and_then(|v| v.as_str()).unwrap_or("fact");
    let importance = arguments.get("importance").and_then(|v| v.as_f64()).unwrap_or(0.5);
    let source = arguments.get("source").and_then(|v| v.as_str()).unwrap_or("");
    crate::episodes::remember(db, text, kind, importance, source)
}

pub fn memory_recall(settings: &Settings, arguments: &Map<String, Value>) -> Result<Value> {
    let db = settings
        .episodes_db
        .as_ref()
        .filter(|_| settings.enable_episodes)
        .ok_or_else(|| WfError::InvalidInput("episodic memory is disabled".into()))?;
    let query = arguments
        .get("query")
        .and_then(|v| v.as_str())
        .ok_or_else(|| WfError::InvalidInput("query is required".into()))?;
    let limit = arguments.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
    let matches = crate::episodes::recall(db, query, limit.min(50))?;
    Ok(json!({"query": query, "count": matches.len(), "matches": matches}))
}

pub fn forget(settings: &Settings, arguments: &Map<String, Value>) -> Result<Value> {
    let db = settings
        .episodes_db
        .as_ref()
        .filter(|_| settings.enable_episodes)
        .ok_or_else(|| WfError::InvalidInput("episodic memory is disabled".into()))?;
    let id = arguments
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| WfError::InvalidInput("id is required".into()))?;
    crate::episodes::forget(db, id)
}
