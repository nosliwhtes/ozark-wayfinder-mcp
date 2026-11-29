//! Bounded, non-executing metadata and lexical relevance. Mirrors the plugin exactly:
//! small frontmatter subset, explainable scoring, fail-closed on malformed headers.

use crate::error::{Result, WfError};
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

const MAX_HEADER_BYTES: usize = 8192;
const MAX_HEADER_LINES: usize = 100;
const FIELDS: [&str; 6] = ["project", "status", "type", "valid_from", "valid_until", "aliases"];

fn token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^\W_]+(?:[-_./][^\W_]+)*").unwrap())
}

fn field_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([a-z_]+):(?:[ \t]*(.*))?$").unwrap())
}

fn fence_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^ {0,3}(`{3,}|~{3,})(.*)$").unwrap())
}

fn heading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^ {0,3}(#{1,6})(?:\s|$)(.*)").unwrap())
}

fn date_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap())
}

pub fn tokens(text: &str) -> Vec<String> {
    token_re()
        .find_iter(&text.to_lowercase())
        .map(|m| m.as_str().to_owned())
        .collect()
}

pub fn terms_of(text: &str) -> HashSet<String> {
    tokens(text).into_iter().collect()
}

pub fn fence_capture(line: &str) -> Option<(String, String)> {
    fence_re()
        .captures(line)
        .map(|caps| {
            (
                caps.get(1).unwrap().as_str().to_string(),
                caps.get(2).map(|m| m.as_str()).unwrap_or("").to_string(),
            )
        })
}

pub fn is_heading(line: &str) -> bool {
    heading_re().is_match(line)
}

fn norm_ws(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn valid_date(value: &str) -> bool {
    if !date_re().is_match(value) {
        return false;
    }
    let month: u32 = value[5..7].parse().unwrap_or(0);
    let day: u32 = value[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn scalar(value: &str) -> Result<String> {
    let value = value.trim();
    let unquoted: String;
    let value = if let Some(rest) = value.strip_prefix('"') {
        unquoted = serde_json::from_str::<String>(&format!("\"{rest}"))
            .map_err(|_| WfError::InvalidInput("invalid quoted scalar".into()))?;
        unquoted.as_str()
    } else if let Some(rest) = value.strip_prefix('\'') {
        if !rest.ends_with('\'') || rest.len() < 1 {
            return Err(WfError::InvalidInput("unterminated scalar".into()));
        }
        unquoted = rest[..rest.len() - 1].replace("''", "'");
        unquoted.as_str()
    } else {
        if value.is_empty()
            || value.starts_with('#')
            || value.starts_with("- ")
            || value.chars().any(|c| "{}[]!&*|>".contains(c))
        {
            return Err(WfError::InvalidInput("unsupported scalar".into()));
        }
        value
    };
    if value.trim().is_empty()
        || value.chars().count() > 500
        || value.chars().any(|c| (c as u32) < 32)
    {
        return Err(WfError::InvalidInput("invalid scalar".into()));
    }
    Ok(value.to_owned())
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub metadata: serde_json::Map<String, Value>,
    pub status: &'static str,
    pub body_start_line: usize,
}

/// Status is `ok`, `absent`, `invalid` or `limit`; malformed is fail-closed (empty metadata).
pub fn extract_metadata(text: &str) -> Parsed {
    let lines: Vec<&str> = text.lines().collect();
    let absent = || Parsed {
        metadata: serde_json::Map::new(),
        status: "absent",
        body_start_line: 1,
    };
    if lines.is_empty() || lines[0] != "---" {
        return absent();
    }
    let limit = lines.len().min(MAX_HEADER_LINES + 1);
    let end = (1..limit).find(|&i| lines[i] == "---");
    let Some(end) = end else {
        return Parsed {
            status: if lines.len() > MAX_HEADER_LINES {
                "limit"
            } else {
                "invalid"
            },
            ..absent()
        };
    };
    let header_bytes: usize = lines[..=end].join("\n").len();
    if header_bytes > MAX_HEADER_BYTES {
        return Parsed {
            status: "limit",
            body_start_line: end + 2,
            ..absent()
        };
    }
    let mut parsed = Parsed {
        metadata: serde_json::Map::new(),
        status: "ok",
        body_start_line: end + 2,
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut metadata: serde_json::Map<String, Value> = serde_json::Map::new();
    let failed = (|parsed: &mut Parsed| -> Result<()> {
        let mut i = 1usize;
        while i < end {
            let line = lines[i];
            i += 1;
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let caps = field_re()
                .captures(line)
                .ok_or_else(|| WfError::InvalidInput("unsupported header syntax".into()))?;
            let key = caps.get(1).unwrap().as_str().to_owned();
            let value = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            if !seen.insert(key.clone()) {
                return Err(WfError::InvalidInput("duplicate metadata field".into()));
            }
            if !FIELDS.contains(&key.as_str()) {
                parsed.status = "ok";
                continue;
            }
            if key == "aliases" {
                let aliases = if value.trim().is_empty() {
                    let mut list = Vec::new();
                    while i < end && lines[i].starts_with("  - ") {
                        list.push(scalar(&lines[i][4..])?);
                        i += 1;
                    }
                    list
                } else {
                    let decoded: Vec<String> = serde_json::from_str(value)
                        .map_err(|_| WfError::InvalidInput("aliases must be a list".into()))?;
                    decoded
                        .iter()
                        .map(|a| scalar(&serde_json::to_string(a).unwrap()))
                        .collect::<Result<Vec<_>>>()?
                };
                if aliases.len() > 20 {
                    return Err(WfError::InvalidInput("too many aliases".into()));
                }
                metadata.insert(
                    key,
                    Value::Array(aliases.into_iter().map(Value::String).collect()),
                );
            } else {
                let value = scalar(value)?;
                if (key == "valid_from" || key == "valid_until") && !valid_date(&value) {
                    return Err(WfError::InvalidInput("date must be YYYY-MM-DD".into()));
                }
                metadata.insert(key, Value::String(value));
            }
        }
        if let (Some(Value::String(from)), Some(Value::String(until))) =
            (metadata.get("valid_from"), metadata.get("valid_until"))
        {
            if from > until {
                return Err(WfError::InvalidInput("inverted validity interval".into()));
            }
        }
        Ok(())
    })(&mut parsed);
    if failed.is_err() {
        parsed.status = "invalid";
        parsed.metadata = serde_json::Map::new();
    } else {
        parsed.metadata = metadata;
    }
    parsed
}

/// Exact metadata filters. `valid_at` requires at least one explicit bound in the note.
pub fn matches_filters(metadata: &serde_json::Map<String, Value>, filters: &serde_json::Map<String, Value>) -> Result<bool> {
    for (key, value) in filters {
        if !["project", "status", "type", "valid_at"].contains(&key.as_str()) {
            return Err(WfError::InvalidInput("unsupported filters".into()));
        }
        let Some(text) = value.as_str() else {
            return Err(WfError::InvalidInput("filter must be nonempty text".into()));
        };
        if text.is_empty() || text.chars().count() > 500 {
            return Err(WfError::InvalidInput("filter must be nonempty text".into()));
        }
        if key == "valid_at" && !valid_date(text) {
            return Err(WfError::InvalidInput("date must be YYYY-MM-DD".into()));
        }
    }
    for (key, value) in filters {
        let text = value.as_str().unwrap_or("");
        if key == "valid_at" {
            let from = metadata.get("valid_from").and_then(Value::as_str);
            let until = metadata.get("valid_until").and_then(Value::as_str);
            if from.is_none() && until.is_none() {
                return Ok(false);
            }
            if from.unwrap_or(text) > text || until.unwrap_or(text) < text {
                return Ok(false);
            }
        } else if metadata.get(key).and_then(Value::as_str) != Some(text) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(Debug)]
pub struct Analysis {
    pub score: usize,
    pub line: usize,
    pub explanations: Vec<&'static str>,
    pub metadata: serde_json::Map<String, Value>,
    pub metadata_status: &'static str,
    /// Lines that produced any score.
    pub positive_hits: usize,
    /// H1 heading lines that scored.
    pub title_hits: usize,
}

struct Structure {
    heading: bool,
    level: usize,
    terms: HashSet<String>,
}

fn headings(lines: &[&str], body_start: usize) -> Vec<Structure> {
    let mut fence: Option<(char, usize)> = None;
    let mut heading_terms: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        if number < body_start {
            out.push(Structure {
                heading: false,
                level: 0,
                terms: heading_terms.clone(),
            });
            continue;
        }
        let marker = fence_re().captures(line);
        let mut structure = Structure {
            heading: false,
            level: 0,
            terms: heading_terms.clone(),
        };
        if let Some(active) = fence {
            if let Some(caps) = &marker {
                let run = caps.get(1).unwrap().as_str();
                let rest = caps.get(2).map(|m| m.as_str()).unwrap_or("");
                if run.starts_with(active.0) && run.len() >= active.1 && rest.trim().is_empty() {
                    fence = None;
                }
            }
        } else if let Some(caps) = &marker {
            let run = caps.get(1).unwrap().as_str();
            fence = Some((run.chars().next().unwrap(), run.len()));
        } else if let Some(caps) = heading_re().captures(line) {
            heading_terms = tokens(caps.get(2).map(|m| m.as_str()).unwrap_or(""))
                .into_iter()
                .collect();
            structure = Structure {
                heading: true,
                level: caps.get(1).unwrap().as_str().len(),
                terms: heading_terms.clone(),
            };
        }
        out.push(structure);
    }
    out
}

/// Choose the best real source line. Relevance is lexical, never authority.
pub fn analyze(text: &str, query: &str) -> Result<Analysis> {
    if query.trim().is_empty() || query.chars().count() > 2000 {
        return Err(WfError::InvalidInput(
            "query must contain text, at most 2000 characters".into(),
        ));
    }
    let parsed = extract_metadata(text);
    let terms: HashSet<String> = tokens(query).into_iter().collect();
    let phrase = norm_ws(query);
    let identifiers: HashSet<&String> = terms
        .iter()
        .filter(|t| t.chars().any(|c| "-_./".contains(c)))
        .collect();
    let aliases: Vec<String> = parsed
        .metadata
        .get("aliases")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(norm_ws)
                .collect()
        })
        .unwrap_or_default();
    let alias_match = aliases.iter().any(|a| *a == phrase);
    let lines: Vec<&str> = text.lines().collect();
    let structures = headings(&lines, parsed.body_start_line);
    let mut best = Analysis {
        score: 0,
        line: 0,
        explanations: Vec::new(),
        metadata: parsed.metadata,
        metadata_status: parsed.status,
        positive_hits: 0,
        title_hits: 0,
    };
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        let line_tokens: HashSet<String> = tokens(line).into_iter().collect();
        let hits: Vec<&String> = terms.intersection(&line_tokens).collect();
        if hits.is_empty() {
            continue;
        }
        let structure = &structures[index];
        let mut reasons = vec!["terms"];
        let mut score = hits.len();
        let normalized = norm_ws(line);
        if terms.len() > 1 && normalized.contains(&phrase) {
            score += 6;
            reasons.push("phrase");
        }
        if identifiers.iter().any(|id| line_tokens.contains(*id)) {
            score += 10;
            reasons.push("exact_identifier");
        }
        if number < parsed.body_start_line {
            let alias_line = line.contains("aliases:") || line.starts_with("  - ");
            if alias_match && alias_line && normalized.contains(&phrase) {
                score += 15;
                reasons.push("alias");
            } else {
                continue;
            }
        }
        if structure.heading {
            if structure.level == 1 {
                score += 12;
                reasons.push("title");
            } else {
                score += 8;
                reasons.push("heading");
            }
        } else if !structure.terms.is_disjoint(&terms)
            && terms.is_subset(&line_tokens.union(&structure.terms).cloned().collect())
            && terms.len() > hits.len()
        {
            score += 14;
            reasons.push("section");
        }
        if score > best.score {
            best.score = score;
            best.line = number;
            best.explanations = reasons;
        }
        best.positive_hits += 1;
        if structure.heading && structure.level == 1 {
            best.title_hits += 1;
        }
    }
    Ok(best)
}
