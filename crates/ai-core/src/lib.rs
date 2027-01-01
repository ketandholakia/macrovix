//! Phase 6 AI domain core: provider-adapter abstraction, bounded envelopes,
//! deterministic errors, budget accounting, and offline provider-frame
//! detection.
//!
//! Policy (deny-by-default tool authorization, egress control, consent) lives
//! in Rust services built on top of this crate; the adapters here carry
//! envelope data only and never touch the network. The mock adapter is the
//! Tier-1 offline provider; local/cloud transports join behind the same
//! [`ProviderAdapter`] trait in later slices, each activation gated separately.

pub mod adapter;
pub mod budget;
pub mod context;
pub mod detection;
pub mod envelope;
pub mod error;
pub mod mock;
pub mod proposals;
pub mod redaction;
pub mod session;
pub mod settings;
mod studio_tools;
pub mod tools;

pub use adapter::ProviderAdapter;
pub use budget::{AiBudget, DEFAULT_MAX_EVENTS, DEFAULT_MAX_STREAM_BYTES, DEFAULT_MAX_TOOL_CALLS};
pub use context::{
    ApprovedContext, ContextBuilder, ContextEntry, ContextError, MAX_CONTEXT_ITEMS, MAX_ITEM_BYTES,
    MAX_PACK_BYTES, OutboundPreview, Sensitivity, is_sensitive_path,
};
pub use detection::{
    MAX_ARGUMENTS_BYTES, MAX_FRAME_BYTES, MAX_STRUCTURED_BYTES, MAX_TEXT_DELTA_BYTES,
    ProviderFrame, frame_to_event, parse_provider_frame, tool_name_wire,
};
pub use envelope::{
    AiCompletionRequest, AiStreamSummary, DeclaredToolCall, MAX_PROMPT_BYTES,
    MAX_TOOL_EXCHANGE_BYTES, ToolExchange, event_payload_bytes,
};
pub use error::AiProviderError;
pub use mock::{MOCK_PROVENANCE, MockProviderAdapter, MockToolCallSpec, MockTurn};
pub use proposals::{
    MAX_PATCH_FILE_BYTES, MAX_PROPOSALS, PATCHABLE_EXTENSIONS, PROPOSAL_LIFETIME, PatchRequest,
    ProposalError, ProposalStore, Review,
};
pub use redaction::{PROVIDER_SECRET_NAMES, RedactingAdapter, Redactor};
pub use session::{AiSession, BoxedAdapter, MAX_CONTEXT_FILES, SessionError, Step};
pub use settings::{AiSettings, EndpointSettings, MAX_SETTINGS_BYTES, SettingsError};
pub use tools::{
    Advance, AgentRun, AgentRunner, AuditLog, Gates, MAX_AGENT_TURNS, MAX_AUDIT_RECORDS, Refusal,
    StopReason, ToolFailure, ToolHost, ToolOutcome, decide, run_agent_loop,
};

#[cfg(test)]
mod ai_tests;
#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod proposal_tests;
#[cfg(test)]
mod secret_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod tool_tests;
