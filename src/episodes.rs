//! Episodic memory: durable short facts with importance, stored in local SQLite.
//!
//! The vault remains the primary record. Episodes exist so decisions,
//! corrections and preferences survive between sessions without bloating a note.

use crate::digest::sha256_hex;
use crate::error::{Result, WfError};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;

const MAX_TEXT: usize = 4000;

pub fn open(db: &Path) -> Result<Connection> {
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let connection = Connection::open(db)?;
    connection.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS episodes (
             id TEXT PRIMARY KEY,
             created_at TEXT NOT NULL,
             kind TEXT NOT NULL,
             text TEXT NOT NULL,
             importance REAL NOT NULL,
             source TEXT NOT NULL DEFAULT '',
             expired INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS episodes_live ON episodes(expired, importance DESC);",
    )?;
    Ok(connection)
}

pub fn remember(db: &Path, text: &str, kind: &str, importance: f64, source: &str) -> Result<Value> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(WfError::InvalidInput(format!(
            "text must be 1..{MAX_TEXT} characters"
        )));
    }
    let kind = match kind {
        "decision" | "preference" | "correction" | "fact" => kind,
        "" => "fact",
        _ => return Err(WfError::InvalidInput("kind must be decision, preference, correction or fact".into())),
    };
    if !(0.0..=1.0).contains(&importance) {
        return Err(WfError::InvalidInput("importance must be 0.0..1.0".into()));
    }
    let connection = open(db)?;
    let now = chrono::Utc::now().to_rfc3339();
    let id = sha256_hex(format!("{now}:{text}").as_bytes())[..12].to_string();
    connection.execute(
        "INSERT INTO episodes (id, created_at, kind, text, importance, source) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, now, kind, text, importance, source],
    )?;
    Ok(json!({"id": id, "stored": true}))
}

pub fn forget(db: &Path, id: &str) -> Result<Value> {
    let connection = open(db)?;
    let changed = connection.execute(
        "UPDATE episodes SET expired = 1 WHERE id = ?1 AND expired = 0",
        params![id],
    )?;
    if changed == 0 {
        return Err(WfError::InvalidInput(format!("no live episode {id}")));
    }
    Ok(json!({"expired": id}))
}

/// Score by how many query terms hit the text, then importance, then recency.
pub fn recall(db: &Path, query: &str, limit: usize) -> Result<Vec<Value>> {
    if !db.is_file() {
        return Ok(Vec::new());
    }
    let connection = open(db)?;
    let terms: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .filter(|t| t.len() >= 2)
        .map(str::to_string)
        .collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = connection.prepare(
        "SELECT id, created_at, kind, text, importance FROM episodes WHERE expired = 0",
    )?;
    let mut rows = statement.query([])?;
    let mut scored: Vec<(usize, f64, Value)> = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let created_at: String = row.get(1)?;
        let kind: String = row.get(2)?;
        let text: String = row.get(3)?;
        let importance: f64 = row.get(4)?;
        let haystack = text.to_lowercase();
        let hits = terms.iter().filter(|t| haystack.contains(t.as_str())).count();
        if hits == 0 {
            continue;
        }
        scored.push((
            hits,
            importance,
            json!({
                "content": text,
                "path": format!("memory:{id}"),
                "citation": format!("memory:{id}"),
                "line": 1,
                "revision": "episodic",
                "source_status": "opened",
                "backend": "memory",
                "tier": "episodic",
                "tier_rule": "episode_store",
                "score": hits as f64 + importance,
                "relevance_reasons": ["term_match", "importance"],
                "metadata": {"kind": kind, "importance": importance, "created_at": created_at},
                "metadata_status": "native",
                "provenance": [{"backend": "memory", "citation": format!("memory:{id}")}],
            }),
        ));
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    Ok(scored.into_iter().take(limit).map(|(_, _, value)| value).collect())
}

pub fn count(db: &Path) -> Result<usize> {
    if !db.is_file() {
        return Ok(0);
    }
    let connection = open(db)?;
    let value: Option<usize> = connection
        .query_row("SELECT COUNT(*) FROM episodes WHERE expired = 0", [], |row| row.get(0))
        .optional()?;
    Ok(value.unwrap_or(0))
}
