//! Configuration: explicit absolute roots only. No ambient index or credential discovery.

use crate::error::{Result, WfError};
use crate::paths::{absolute_non_symlink, is_under, RelativePath};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_MAX_FILES: usize = 5000;
pub const DEFAULT_MAX_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub vault_root: PathBuf,
    #[serde(default = "default_curated")]
    pub curated_roots: Vec<String>,
    #[serde(default = "default_imported")]
    pub imported_roots: Vec<String>,
    #[serde(default)]
    pub read_roots: Vec<String>,
    #[serde(default = "default_excluded")]
    pub excluded_roots: Vec<String>,
    #[serde(default)]
    pub allow_unlinked_records: bool,
    #[serde(default)]
    pub enable_episodes: bool,
    #[serde(default)]
    pub episodes_db: Option<PathBuf>,
    #[serde(default)]
    pub enable_checkpoint: bool,
    #[serde(default)]
    pub checkpoint_profile_id: String,
    #[serde(default = "default_max_files")]
    pub max_files: usize,
    #[serde(default = "default_max_file_bytes")]
    pub max_file_bytes: u64,
    #[serde(default)]
    pub mnemosyne_db: Option<PathBuf>,
    #[serde(default)]
    pub enable_mnemosyne: bool,
    #[serde(default)]
    pub qmd_workspace: Option<PathBuf>,
    #[serde(default = "default_qmd_command")]
    pub qmd_command: Vec<String>,
    #[serde(default = "default_qmd_timeout")]
    pub qmd_timeout: f64,
}

fn default_curated() -> Vec<String> {
    vec!["curated".into()]
}
fn default_imported() -> Vec<String> {
    vec!["imports".into(), "sources".into()]
}
fn default_excluded() -> Vec<String> {
    vec!["restricted".into(), "private".into()]
}
fn default_max_files() -> usize {
    DEFAULT_MAX_FILES
}
fn default_max_file_bytes() -> u64 {
    DEFAULT_MAX_FILE_BYTES
}
fn default_qmd_command() -> Vec<String> {
    vec!["qmd".into()]
}
fn default_qmd_timeout() -> f64 {
    10.0
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            vault_root: PathBuf::new(),
            curated_roots: default_curated(),
            imported_roots: default_imported(),
            read_roots: Vec::new(),
            excluded_roots: default_excluded(),
            allow_unlinked_records: false,
            enable_episodes: false,
            episodes_db: None,
            enable_checkpoint: false,
            checkpoint_profile_id: String::new(),
            max_files: DEFAULT_MAX_FILES,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            mnemosyne_db: None,
            enable_mnemosyne: false,
            qmd_workspace: None,
            qmd_command: default_qmd_command(),
            qmd_timeout: default_qmd_timeout(),
        }
    }
}

/// Platform config location, overridable for tests and portable installs.
pub fn config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("WAYFINDER_CONFIG") {
        return PathBuf::from(path);
    }
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("ozark-wayfinder").join("config.toml")
}

pub fn load_from(path: &Path) -> Result<Settings> {
    let raw = std::fs::read_to_string(path).map_err(|e| {
        WfError::Configuration(format!("cannot read config {}: {e}", path.display()))
    })?;
    let settings: Settings = toml::from_str(&raw)
        .map_err(|e| WfError::Configuration(format!("config is not valid TOML: {e}")))?;
    settings.validate()
}

pub fn load() -> Result<Settings> {
    let path = config_path();
    if !path.is_file() {
        return Err(WfError::Configuration(format!(
            "no config at {} — run `wayfinder init` first",
            path.display()
        )));
    }
    load_from(&path)
}

pub fn save(settings: &Settings, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = toml::to_string_pretty(settings)
        .map_err(|e| WfError::Configuration(format!("cannot serialize config: {e}")))?;
    let body = format!(
        "# Ozark Wayfinder configuration. All roots are explicit and vault-relative.\n\
         # Regenerate with `wayfinder init`; validate with `wayfinder doctor`.\n\n{body}"
    );
    crate::atomic::write_atomic(path, body.as_bytes(), 0o600)?;
    Ok(())
}

impl Settings {
    pub fn validate(mut self) -> Result<Self> {
        if self.vault_root.as_os_str().is_empty() {
            return Err(WfError::Configuration("vault_root is required".into()));
        }
        self.vault_root = absolute_non_symlink(&self.vault_root, "vault_root")?;
        if !self.vault_root.is_dir() {
            return Err(WfError::Configuration(
                "vault_root must be an existing directory".into(),
            ));
        }
        if self.qmd_command.is_empty()
            || self.qmd_command.iter().any(|p| p.is_empty() || p.contains('\0'))
        {
            return Err(WfError::Configuration(
                "qmd_command must be a nonempty argument list".into(),
            ));
        }
        if !(self.qmd_timeout > 0.0 && self.qmd_timeout <= 60.0) {
            return Err(WfError::Configuration(
                "qmd_timeout must be >0 and <=60 seconds".into(),
            ));
        }
        if self.checkpoint_profile_id.chars().count() > 100 {
            return Err(WfError::Configuration(
                "invalid checkpoint profile identity".into(),
            ));
        }
        for root in self
            .curated_roots
            .iter()
            .chain(&self.imported_roots)
            .chain(&self.read_roots)
            .chain(&self.excluded_roots)
        {
            RelativePath::parse(root, false)?;
        }
        for a in &self.curated_roots {
            for b in &self.imported_roots {
                if is_under(a, b) || is_under(b, a) {
                    return Err(WfError::Configuration(
                        "curated and imported roots must not overlap".into(),
                    ));
                }
            }
        }
        if !(1..=100_000).contains(&self.max_files)
            || !(1..=10_000_000).contains(&self.max_file_bytes)
        {
            return Err(WfError::Configuration("invalid scan limits".into()));
        }
        if let Some(db) = self.mnemosyne_db.take() {
            self.mnemosyne_db = Some(absolute_non_symlink(&db, "mnemosyne_db")?);
        }
        if let Some(ws) = self.qmd_workspace.take() {
            self.qmd_workspace = Some(absolute_non_symlink(&ws, "qmd_workspace")?);
        }
        Ok(self)
    }

    /// Scope is always the operator's; no tool argument can widen it.
    pub fn permitted(&self, relative: &str, directory: bool) -> Result<bool> {
        RelativePath::parse(relative, false)?;
        if self.excluded_roots.iter().any(|root| is_under(relative, root)) {
            return Ok(false);
        }
        if self.read_roots.is_empty() {
            return Ok(true);
        }
        Ok(self.read_roots.iter().any(|root| {
            is_under(relative, root) || (directory && is_under(root, relative))
        }))
    }

    pub fn tier(&self, relative: &str) -> &'static str {
        classify_tier(&self.curated_roots, &self.imported_roots, relative)
    }
}

pub fn classify_tier(curated: &[String], imported: &[String], relative: &str) -> &'static str {
    if curated.iter().any(|root| is_under(relative, root)) {
        return "curated";
    }
    if imported.iter().any(|root| is_under(relative, root)) {
        return "imported";
    }
    "unclassified"
}
