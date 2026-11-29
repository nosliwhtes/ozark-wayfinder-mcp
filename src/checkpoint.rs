//! Preview-then-apply checkpoints. The digest detects drift; it is not a credential.

use crate::digest::{sha256_hex, sha256_json};
use crate::error::{Result, WfError};
use crate::paths::{checked_join, create_parents, is_under, vault_identity, RelativePath};
use crate::settings::Settings;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub const LIFETIME_SECONDS: i64 = 900;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub version: u8,
    pub status: String,
    pub vault_id: String,
    pub profile_id: String,
    pub path: String,
    pub content: String,
    pub sha256: String,
    pub created_at: String,
    pub expires_at: String,
    pub proposal_sha256: String,
}

fn enabled(settings: &Settings) -> Result<()> {
    if !settings.enable_checkpoint {
        return Err(WfError::CapabilityDenied);
    }
    let profile = settings.checkpoint_profile_id.trim();
    if profile.is_empty() || profile.chars().count() > 100 {
        return Err(WfError::CapabilityDenied);
    }
    Ok(())
}

fn check_destination(settings: &Settings, path: &str) -> Result<RelativePath> {
    let relative = RelativePath::parse(path, true)?;
    if !settings.permitted(path, false)? {
        return Err(WfError::CapabilityDenied);
    }
    for index in 1..=relative.parts().len() {
        let candidate = settings
            .vault_root
            .join(relative.parts()[..index].join(std::path::MAIN_SEPARATOR_STR));
        match std::fs::symlink_metadata(&candidate) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(WfError::InvalidInput("symlinks are not permitted".into()));
            }
            Ok(_) => {}
            // Missing parents are created on publish.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let target = checked_join(settings.vault_root.as_path(), relative.parts(), true);
    if target.is_ok() {
        return Err(WfError::TargetExists);
    }
    Ok(relative)
}

fn proposal_payload(proposal: &Proposal) -> Value {
    let mut map = Map::new();
    map.insert("version".into(), json!(proposal.version));
    map.insert("status".into(), json!(proposal.status));
    map.insert("vault_id".into(), json!(proposal.vault_id));
    map.insert("profile_id".into(), json!(proposal.profile_id));
    map.insert("path".into(), json!(proposal.path));
    map.insert("content".into(), json!(proposal.content));
    map.insert("sha256".into(), json!(proposal.sha256));
    map.insert("created_at".into(), json!(proposal.created_at));
    map.insert("expires_at".into(), json!(proposal.expires_at));
    Value::Object(map)
}

fn vault_id(vault: &std::path::Path) -> String {
    sha256_json(&json!([
        vault.to_string_lossy(),
        vault_identity(vault)
    ]))
}

pub fn propose(settings: &Settings, path: &str, title: &str, summary: &str) -> Result<Value> {
    enabled(settings)?;
    check_destination(settings, path)?;
    if title.trim().is_empty()
        || title.chars().count() > 200
        || title.contains('\n')
        || title.contains('\r')
    {
        return Err(WfError::InvalidInput(
            "title must be a single nonblank line, max 200 characters".into(),
        ));
    }
    if summary.trim().is_empty() || summary.chars().count() > 4000 {
        return Err(WfError::InvalidInput(
            "summary must be nonblank, max 4000 characters".into(),
        ));
    }
    let now = Utc::now();
    let content = format!(
        "---\ncreated: {}\nsource: wayfinder-checkpoint\n---\n\n# {title}\n\n{summary}\n",
        now.to_rfc3339_opts(SecondsFormat::Micros, false)
    );
    if content.len() as u64 > settings.max_file_bytes {
        return Err(WfError::InvalidInput(
            "checkpoint exceeds configured byte limit".into(),
        ));
    }
    let proposal = Proposal {
        version: 1,
        status: "preview".into(),
        vault_id: vault_id(&settings.vault_root),
        profile_id: settings.checkpoint_profile_id.clone(),
        path: path.into(),
        sha256: sha256_hex(content.as_bytes()),
        created_at: now.to_rfc3339_opts(SecondsFormat::Micros, false),
        expires_at: (now + Duration::seconds(LIFETIME_SECONDS))
            .to_rfc3339_opts(SecondsFormat::Micros, false),
        content,
        proposal_sha256: String::new(),
    };
    let mut value = serde_json::to_value(&proposal).unwrap();
    let digest = sha256_json(&proposal_payload(&proposal));
    value["proposal_sha256"] = json!(digest);
    Ok(value)
}

fn parse_time(value: &str, label: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| WfError::InvalidInput(format!("invalid {label} timestamp")))
}

/// Validate without writing. Returns the payload that was checked.
pub fn validate(settings: &Settings, value: &Value) -> Result<Value> {
    enabled(settings)?;
    let proposal: Proposal = serde_json::from_value(value.clone())
        .map_err(|_| WfError::InvalidInput("invalid checkpoint proposal fields".into()))?;
    if proposal.version != 1 || proposal.status != "preview" {
        return Err(WfError::InvalidInput("unsupported checkpoint proposal".into()));
    }
    if sha256_json(&proposal_payload(&proposal)) != proposal.proposal_sha256 {
        return Err(WfError::InvalidInput(
            "checkpoint proposal changed; generate a fresh preview".into(),
        ));
    }
    let created = parse_time(&proposal.created_at, "created")?;
    let expires = parse_time(&proposal.expires_at, "expires")?;
    let now = Utc::now();
    if !(created <= now && now < expires) {
        return Err(WfError::InvalidInput(
            "checkpoint proposal expired or not yet valid".into(),
        ));
    }
    if (expires - created).num_seconds() > LIFETIME_SECONDS {
        return Err(WfError::InvalidInput(
            "checkpoint proposal lifetime exceeds limit".into(),
        ));
    }
    if vault_id(&settings.vault_root) != proposal.vault_id {
        return Err(WfError::InvalidInput(
            "checkpoint proposal belongs to a different vault".into(),
        ));
    }
    if proposal.profile_id != settings.checkpoint_profile_id {
        return Err(WfError::InvalidInput(
            "checkpoint proposal belongs to a different operator profile".into(),
        ));
    }
    if proposal.content.is_empty()
        || proposal.content.len() as u64 > settings.max_file_bytes
        || sha256_hex(proposal.content.as_bytes()) != proposal.sha256
    {
        return Err(WfError::InvalidInput(
            "checkpoint content changed or exceeds limit".into(),
        ));
    }
    check_destination(settings, &proposal.path)?;
    Ok(proposal_payload(&proposal))
}

pub fn publish(settings: &Settings, path: &str, content: &str, expected_vault_id: Option<&str>) -> Result<Value> {
    RelativePath::parse(path, true)?;
    if !settings.enable_checkpoint || !settings.permitted(path, false)? {
        return Err(WfError::CapabilityDenied);
    }
    let relative = RelativePath::parse(path, true)?;
    let raw = content.as_bytes();
    if raw.len() as u64 > settings.max_file_bytes {
        return Err(WfError::InvalidInput(
            "checkpoint exceeds configured canonical file byte limit".into(),
        ));
    }
    if let Some(expected) = expected_vault_id {
        if vault_id(&settings.vault_root) != expected {
            return Err(WfError::InvalidInput(
                "checkpoint vault changed before publication".into(),
            ));
        }
    }
    let parent = create_parents(&settings.vault_root, relative.parent_parts())?;
    let target = parent.join(relative.name());
    let staging = parent.join(format!(".wayfinder-{}", uuid_like()));
    let published = (|| -> Result<()> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&staging)?;
        file.write_all(raw)?;
        file.sync_all()?;
        drop(file);
        // Hard link is create-only: it fails rather than replacing an existing note.
        match std::fs::hard_link(&staging, &target) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(WfError::TargetExists)
            }
            Err(_) => {
                // Filesystems without hard links: exclusive create fallback.
                let mut fallback = std::fs::OpenOptions::new();
                fallback.write(true).create_new(true);
                let mut out = fallback.open(&target)?;
                out.write_all(raw)?;
                out.sync_all()?;
            }
        }
        if let Ok(dir) = std::fs::File::open(&parent) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&staging);
    published?;

    let (persisted, _) = crate::scan::read_snapshot(settings, &relative).map_err(|e| {
        WfError::VerificationFailed(format!(
            "checkpoint may exist but readback failed ({e}); inspect target before retrying"
        ))
    })?;
    if persisted != content {
        return Err(WfError::VerificationFailed(
            "checkpoint published but bytes differ on readback; inspect target before retrying".into(),
        ));
    }
    Ok(json!({
        "path": path,
        "tier": settings.tier(path),
        "mnemosyne": "not_written",
        "qmd": "not_reindexed",
        "status": "created",
        "verified": true,
        "sha256": sha256_hex(raw),
    }))
}

fn uuid_like() -> String {
    let mut bytes = [0u8; 16];
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    let first = hasher.finish();
    let mut second_hasher = std::collections::hash_map::RandomState::new().build_hasher();
    second_hasher.write_u64(first);
    let second = second_hasher.finish();
    bytes[..8].copy_from_slice(&first.to_le_bytes());
    bytes[8..].copy_from_slice(&second.to_le_bytes());
    hex::encode(bytes)
}

pub fn is_inside(path: &str, root: &str) -> bool {
    is_under(path, root)
}
