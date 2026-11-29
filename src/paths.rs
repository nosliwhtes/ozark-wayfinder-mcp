//! Path safety. Every vault path is operator-relative, non-hidden, traversal-free,
//! and checked component-by-component so a symlink cannot silently widen scope.

use crate::error::{Result, WfError};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelativePath {
    text: String,
    parts: Vec<String>,
}

impl RelativePath {
    pub fn parse(value: &str, markdown: bool) -> Result<Self> {
        if value.is_empty()
            || value.contains('\\')
            || value.chars().any(|c| (c as u32) < 32)
        {
            return Err(WfError::InvalidInput("invalid relative path".into()));
        }
        let path = Path::new(value);
        if path.is_absolute() || path.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(WfError::InvalidInput(
                "path must be relative, non-hidden, with no traversal".into(),
            ));
        }
        let parts: Vec<String> = value.split('/').map(str::to_owned).collect();
        if parts.iter().any(|p| p.is_empty() || p.starts_with('.')) {
            return Err(WfError::InvalidInput(
                "path must be relative, non-hidden, with no traversal".into(),
            ));
        }
        if markdown && !value.ends_with(".md") {
            return Err(WfError::InvalidInput(
                "canonical note must end with .md".into(),
            ));
        }
        Ok(Self {
            text: value.to_owned(),
            parts,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn parts(&self) -> &[String] {
        &self.parts
    }

    pub fn name(&self) -> &str {
        self.parts.last().map(String::as_str).unwrap_or("")
    }

    pub fn parent_parts(&self) -> &[String] {
        &self.parts[..self.parts.len().saturating_sub(1)]
    }
}

/// Absolute, non-symlink, resolved. Used for vault and optional backend roots.
pub fn absolute_non_symlink(value: &Path, label: &str) -> Result<PathBuf> {
    if !value.is_absolute() {
        return Err(WfError::Configuration(format!(
            "{label} must be an explicit absolute path"
        )));
    }
    let meta = std::fs::symlink_metadata(value)
        .map_err(|_| WfError::Configuration(format!("{label} cannot be inspected")))?;
    if meta.file_type().is_symlink() {
        return Err(WfError::Configuration(format!(
            "{label} must not be a symlink"
        )));
    }
    value
        .canonicalize()
        .map_err(|e| WfError::Configuration(format!("{label} cannot be resolved: {e}")))
}

/// Walk `parts` from the vault with no symlink component. Returns the absolute path.
pub fn checked_join(vault: &Path, parts: &[String], markdown: bool) -> Result<PathBuf> {
    let mut current = vault.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        let next = current.join(part);
        let meta = std::fs::symlink_metadata(&next)?;
        if meta.file_type().is_symlink() {
            return Err(WfError::Filesystem(format!(
                "symlink component: {}",
                next.display()
            )));
        }
        let last = index + 1 == parts.len();
        if last {
            if markdown && !meta.is_file() {
                return Err(WfError::Filesystem(format!(
                    "not a regular file: {}",
                    next.display()
                )));
            }
        } else if !meta.is_dir() {
            return Err(WfError::Filesystem(format!(
                "not a directory: {}",
                next.display()
            )));
        }
        current = next;
    }
    Ok(current)
}

/// Create parent directories under the vault, refusing symlinks at every step.
pub fn create_parents(vault: &Path, parts: &[String]) -> Result<PathBuf> {
    let mut current = vault.to_path_buf();
    for part in parts {
        let next = current.join(part);
        match std::fs::symlink_metadata(&next) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(WfError::Filesystem(format!(
                        "symlink component: {}",
                        next.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(WfError::Filesystem(format!(
                        "not a directory: {}",
                        next.display()
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&next)?;
            }
            Err(e) => return Err(e.into()),
        }
        current = next;
    }
    Ok(current)
}

/// Stable identity of the vault container, used to detect a swapped vault mid-checkpoint.
pub fn vault_identity(vault: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match std::fs::metadata(vault) {
            Ok(meta) => format!("{}:{}", meta.dev(), meta.ino()),
            Err(_) => "unknown".into(),
        }
    }
    #[cfg(windows)]
    {
        // `volume_serial_number`/`file_index` are still nightly-gated; length plus
        // creation time is a stable-enough identity for swap detection here.
        match std::fs::metadata(vault) {
            Ok(meta) => {
                let created = meta
                    .created()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                format!("{}:{}", meta.len(), created)
            }
            Err(_) => "unknown".into(),
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        vault.to_string_lossy().into_owned()
    }
}

/// Component-prefix containment, so `curated-notes` is not under `curated`.
pub fn is_under(path: &str, root: &str) -> bool {
    let path: Vec<&str> = path.split('/').collect();
    let root: Vec<&str> = root.split('/').collect();
    path.len() >= root.len() && path[..root.len()] == root[..]
}
