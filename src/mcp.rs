//! Minimal, strict MCP stdio server: newline-delimited JSON-RPC 2.0 on stdin/stdout.
//! stdout carries protocol frames only; diagnostics go to stderr.

use crate::error::WfError;
use crate::settings::Settings;
use crate::{health, tools};
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};

pub const PROTOCOL_VERSIONS: [&str; 2] = ["2025-06-18", "2024-11-05"];

fn schema_string(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

pub fn tool_list() -> Value {
    json!([
        {
            "name": "recall",
            "description": "Lexical, cited recall over the configured Markdown vault. Returns passages with path:line citations, revision digests, tier and provenance. Local and read-only.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "query": schema_string("Search words (max 2000 characters)."),
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 8},
                    "filters": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "project": schema_string("Exact project metadata value."),
                            "status": schema_string("Exact status metadata value."),
                            "type": schema_string("Exact note type metadata value."),
                            "valid_at": schema_string("ISO date; note must carry an explicit validity range covering it.")
                        }
                    }
                },
                "required": ["query"]
            }
        },
        {
            "name": "open_passage",
            "description": "Read a verified passage from one Markdown note by path and line range, optionally pinned to an expected SHA-256 revision.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "path": schema_string("Vault-relative Markdown note path."),
                    "start_line": {"type": "integer", "minimum": 1, "default": 1},
                    "line_count": {"type": "integer", "minimum": 1, "maximum": 100, "default": 20},
                    "expected_revision": schema_string("Optional SHA-256 digest from a prior recall.")
                },
                "required": ["path"]
            }
        },
        {
            "name": "checkpoint",
            "description": "Propose a checkpoint (title + summary + destination path) for the host to write. Returns a JSON proposal; nothing is written.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "path": schema_string("Destination note path, vault-relative."),
                    "title": schema_string("Single nonblank line, max 200 characters."),
                    "summary": schema_string("Checkpoint body, max 4000 characters.")
                },
                "required": ["path", "title", "summary"]
            }
        },
        {
            "name": "remember",
            "description": "Store one durable short fact (decision, preference, correction, fact) with importance 0.0-1.0 in local episodic memory. Use when something would otherwise be lost between sessions.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "text": schema_string("The fact, one or two sentences, max 4000 characters."),
                    "kind": {"type": "string", "enum": ["decision", "preference", "correction", "fact"], "default": "fact"},
                    "importance": {"type": "number", "minimum": 0.0, "maximum": 1.0, "default": 0.5},
                    "source": schema_string("Where it came from (note path, session, person).")
                },
                "required": ["text"]
            }
        },
        {
            "name": "memory_recall",
            "description": "Search episodic memory by words. Weaker evidence than a vault note; prefer recall when the vault may hold it.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "query": schema_string("Search words."),
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10}
                },
                "required": ["query"]
            }
        },
        {
            "name": "forget",
            "description": "Expire one episodic memory by id after its replacement is stored.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {"id": schema_string("Memory id, e.g. 1a2b3c4d5e6f.")},
                "required": ["id"]
            }
        },
        {
            "name": "health",
            "description": "Point-in-time health of vault scope, limits and optional backends. Never indexes or runs a backend.",
            "inputSchema": {"type": "object", "additionalProperties": false, "properties": {}}
        }
    ])
}

fn call_tool(settings: &Settings, name: &str, arguments: &Map<String, Value>) -> Result<Value, WfError> {
    match name {
        "recall" => tools::recall(settings, arguments),
        "open_passage" => tools::open_passage(settings, arguments),
        "checkpoint" => tools::checkpoint(settings, arguments),
        "remember" => tools::remember(settings, arguments),
        "memory_recall" => tools::memory_recall(settings, arguments),
        "forget" => tools::forget(settings, arguments),
        "health" => health::health(settings),
        other => Err(WfError::InvalidInput(format!("unknown tool: {other}"))),
    }
}

fn tool_result(value: Value) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into());
    json!({
        "content": [{"type": "text", "text": text}],
        "structuredContent": value,
        "isError": false,
    })
}

fn tool_error(error: &WfError) -> Value {
    json!({
        "content": [{"type": "text", "text": error.to_string()}],
        "isError": true,
    })
}

fn respond(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn respond_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

pub fn handle_line(settings: &Settings, line: &str) -> Option<Value> {
    let parsed: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Some(respond_error(Value::Null, -32700, "parse error")),
    };
    let Some(object) = parsed.as_object() else {
        return Some(respond_error(Value::Null, -32600, "invalid request"));
    };
    let id = object.get("id").cloned();
    let method = object.get("method").and_then(|v| v.as_str()).unwrap_or("");
    if id.is_none() {
        // Notification: initialize bookkeeping only.
        return None;
    }
    let id = id.unwrap();
    match method {
        "initialize" => {
            let requested = object
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(|v| v.as_str())
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            let version = if PROTOCOL_VERSIONS.contains(&requested) {
                requested
            } else {
                PROTOCOL_VERSIONS[0]
            };
            Some(respond(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "instructions": "Second-brain vault over MCP. Read VAULT-INDEX.md, AGENT-RETRIEVAL.md and AGENT-RULES.md in the vault first. Call recall before answering from memory, open_passage before quoting, and checkpoint durable changes to the owning note, today's daily note and episodic memory.",
                    "serverInfo": {
                        "name": "ozark-wayfinder",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ))
        }
        "ping" => Some(respond(id, json!({}))),
        "tools/list" => Some(respond(id, json!({"tools": tool_list()}))),
        "tools/call" => {
            let params = object.get("params").cloned().unwrap_or_else(|| json!({}));
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let arguments = params
                .get("arguments")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            let result = match call_tool(settings, name, &arguments) {
                Ok(value) => tool_result(value),
                Err(error) => tool_error(&error),
            };
            Some(respond(id, result))
        }
        _ => Some(respond_error(id, -32601, "method not found")),
    }
}

pub fn serve(settings: &Settings) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    let mut reader = stdin.lock();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(frame) = handle_line(settings, trimmed) {
            serde_json::to_writer(&mut stdout, &frame)?;
            stdout.write_all(b"\n")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
