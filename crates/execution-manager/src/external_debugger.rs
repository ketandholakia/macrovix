//! Controlled external DAP debugger service (gated behind `EXTERNAL_DEBUGGER_ENABLED = false`).
//!
//! Supports `netcoredbg 3.2.0-1092` (unsigned, pinned SHA-256) and `debugpy 1.8.22`
//! over stdio DAP with Job Object containment, bounded messages/pending requests,
//! session-owned frame/variable references, and explicit refusal of `evaluate`/`setVariable`/attach.

use crate::runtime_consent::EXTERNAL_DEBUGGER_ENABLED;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

pub const MAX_DAP_MESSAGE_BYTES: usize = 1_048_576;
pub const MAX_PENDING_DAP_REQUESTS: usize = 16;
/// Production command-path dispatch remains disabled until bounded DAP I/O,
/// durable recovery, and process-tree containment are qualified.
pub const NETCOREDBG_DEBUGGER_ENABLED: bool = false;
pub const DEBUGPY_DEBUGGER_ENABLED: bool = false;

pub const EXPECTED_NETCOREDBG_SHA256: &str =
    "23FC802866A03C5AA02484937D61ECBCCF0CA731718D1840B0871F153340A823";
pub const EXPECTED_DEBUGPY_VENV_PY_SHA256: &str =
    "21BBA195C88BCC007C8FD8E99603E9C0D82BE1E08CFF2F23BD5B2264F3148289";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalDebugAdapterKind {
    NetCoreDbg,
    DebugPy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalDebugOperation {
    Launch,
    Breakpoints,
    Continue,
    Pause,
    StepOver,
    StepInto,
    StepOut,
    StackTrace,
    Scopes,
    Variables,
    Stop,
    Disconnect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalDebugLaunchPreview {
    pub preview_id: String,
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub session_id: String,
    pub adapter: ExternalDebugAdapterKind,
    pub adapter_sha256: String,
    pub adapter_signed: bool,
    pub artifact_path: String,
    pub artifact_sha256: String,
    pub source_revision: String,
    pub expires_at_epoch_ms: i64,
}

pub struct ExternalDebuggerService {
    pub spawn_attempts: Arc<AtomicUsize>,
}

impl Default for ExternalDebuggerService {
    fn default() -> Self {
        Self {
            spawn_attempts: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl ExternalDebuggerService {
    pub fn is_production_enabled() -> bool {
        EXTERNAL_DEBUGGER_ENABLED
    }

    pub fn validate_dap_command_allowed(command: &str) -> Result<(), &'static str> {
        match command {
            "initialize" | "launch" | "setBreakpoints" | "configurationDone" | "continue"
            | "pause" | "next" | "stepIn" | "stepOut" | "stackTrace" | "scopes" | "variables"
            | "terminate" | "disconnect" => Ok(()),
            "evaluate" | "setVariable" | "attach" => {
                Err("DAP evaluate, setVariable, and attach are explicitly disabled.")
            }
            _ => Err("Unsupported or arbitrary DAP command rejected."),
        }
    }

    pub fn validate_frame_size(content_length: usize) -> Result<(), &'static str> {
        if content_length == 0 || content_length > MAX_DAP_MESSAGE_BYTES {
            return Err("DAP frame exceeds bounded message size.");
        }
        Ok(())
    }

    pub fn validate_session_ownership(
        owner_session_id: &str,
        caller_session_id: &str,
        generation: u64,
        expected_generation: u64,
        active_refs: &BTreeSet<i64>,
        target_ref: i64,
    ) -> Result<(), &'static str> {
        if owner_session_id != caller_session_id {
            return Err("Debug reference belongs to another session.");
        }
        if generation != expected_generation {
            return Err("Stale debug reference from previous execution generation.");
        }
        if !active_refs.contains(&target_ref) {
            return Err("Unknown or invalidated debug reference.");
        }
        Ok(())
    }
}
