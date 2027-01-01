//! Bounded request and summary envelopes for provider streams. Every field is
//! length-capped so no provider input can grow without bound; the caps match
//! the Phase 6 contract schema (`contracts/ai.schema.json`).

use crate::error::AiProviderError;
use macrovix_protocol::ai::{AiStreamEvent, AiToolName};

/// Maximum prompt bytes accepted in one completion request.
pub const MAX_PROMPT_BYTES: usize = 16384;
pub const MAX_SESSION_ID_BYTES: usize = 64;
pub const MAX_CONTEXT_PACK_ID_BYTES: usize = 64;

/// Bounded completion request handed to a [`crate::ProviderAdapter`].
///
/// Context is carried by reference (`context_pack_id`) rather than inline; the
/// consent-gated context pack itself is assembled and transported by the Rust
/// services, never embedded in this envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCompletionRequest {
    pub session_id: String,
    pub mode: macrovix_protocol::ai::AiMode,
    pub prompt: String,
    pub context_pack_id: Option<String>,
}

impl AiCompletionRequest {
    /// Validates every bound at construction so adapters can trust the shape.
    pub fn new(
        session_id: impl Into<String>,
        mode: macrovix_protocol::ai::AiMode,
        prompt: impl Into<String>,
        context_pack_id: Option<String>,
    ) -> Result<Self, AiProviderError> {
        let session_id = session_id.into();
        let prompt = prompt.into();
        if session_id.is_empty() || session_id.len() > MAX_SESSION_ID_BYTES {
            return Err(AiProviderError::MalformedFrame(
                "sessionId must be 1..=64 bytes",
            ));
        }
        if prompt.len() > MAX_PROMPT_BYTES {
            return Err(AiProviderError::MalformedFrame(
                "prompt exceeds the 16384-byte limit",
            ));
        }
        if let Some(context_pack_id) = &context_pack_id
            && (context_pack_id.is_empty() || context_pack_id.len() > MAX_CONTEXT_PACK_ID_BYTES)
        {
            return Err(AiProviderError::MalformedFrame(
                "contextPackId must be 1..=64 bytes",
            ));
        }
        Ok(Self {
            session_id,
            mode,
            prompt,
            context_pack_id,
        })
    }
}

/// A tool call declared by the provider during a stream. The typed details
/// ride the summary; the event stream carries only the notice (kind
/// `toolCall` plus the tool call id) so events stay inside the contract
/// bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredToolCall {
    pub tool_call_id: String,
    pub name: AiToolName,
    pub name_wire: String,
    pub arguments_digest: String,
    pub arguments: String,
}

/// Deterministic outcome of one provider stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiStreamSummary {
    pub provenance: &'static str,
    pub events_emitted: u32,
    pub stream_bytes: usize,
    pub declared_tool_calls: Vec<DeclaredToolCall>,
    pub completed: bool,
}

/// Transport-relevant payload size of one event, in bytes. The budget and the
/// summary account for the same number so callers can reconcile them.
pub fn event_payload_bytes(event: &AiStreamEvent) -> usize {
    event.text_delta.len() + event.detail.len()
}
