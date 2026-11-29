//! Error model. Codes and public details mirror the Hermes plugin so hosts see one contract.

use std::fmt;

#[derive(Debug)]
pub enum WfError {
    Configuration(String),
    InvalidInput(String),
    CapabilityDenied,
    TargetExists,
    Filesystem(String),
    VerificationFailed(String),
    Io(std::io::Error),
}

impl WfError {
    pub fn code(&self) -> &'static str {
        match self {
            WfError::Configuration(_) => "configuration_error",
            WfError::InvalidInput(_) => "invalid_input",
            WfError::CapabilityDenied => "capability_denied",
            WfError::TargetExists => "target_exists",
            WfError::Filesystem(_) => "filesystem_error",
            WfError::VerificationFailed(_) => "verification_failed",
            WfError::Io(_) => "filesystem_error",
        }
    }

    /// Stable text shown to the host; specifics go to stderr on the `detail` key.
    pub fn public_detail(&self) -> &'static str {
        match self {
            WfError::Configuration(_) => {
                "Check explicit paths, tier roots, scan limits and backend configuration."
            }
            WfError::InvalidInput(_) => {
                "Check arguments against the tool schema; paths must be safe vault-relative Markdown paths."
            }
            WfError::CapabilityDenied => {
                "Checkpoint requires operator enablement and the human-operated apply command."
            }
            WfError::TargetExists => "Existing notes are never replaced; select a new path.",
            WfError::Filesystem(_) => "Cannot access the configured vault or publish the checkpoint.",
            WfError::VerificationFailed(_) => {
                "Checkpoint may exist but readback failed; inspect the target before retrying."
            }
            WfError::Io(_) => "Cannot access the configured vault or publish the checkpoint.",
        }
    }

    pub fn payload(&self) -> serde_json::Value {
        serde_json::json!({"error": {"code": self.code(), "detail": self.public_detail()}})
    }
}

impl fmt::Display for WfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WfError::Configuration(m)
            | WfError::InvalidInput(m)
            | WfError::Filesystem(m)
            | WfError::VerificationFailed(m) => write!(f, "{m}"),
            WfError::CapabilityDenied => write!(f, "capability denied"),
            WfError::TargetExists => write!(f, "target exists"),
            WfError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for WfError {}

impl From<std::io::Error> for WfError {
    fn from(e: std::io::Error) -> Self {
        WfError::Io(e)
    }
}

impl From<rusqlite::Error> for WfError {
    fn from(e: rusqlite::Error) -> Self {
        WfError::Filesystem(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, WfError>;
