//! Tier-1 offline mock provider: deterministic, scripted, zero I/O. Every
//! turn is a fixed sequence of provider frames rendered as JSON bytes and
//! fed through the same detection pipeline the networked adapters will use,
//! so contract behavior is qualified without any egress.

use crate::adapter::ProviderAdapter;
use crate::budget::AiBudget;
use crate::detection::{ProviderFrame, declared_tool_call, frame_to_event, parse_provider_frame};
use crate::envelope::{AiCompletionRequest, AiStreamSummary, event_payload_bytes};
use crate::error::AiProviderError;
use macrovix_protocol::ai::{AiStreamEvent, ProviderKind};
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub const MOCK_PROVENANCE: &str = "mock-offline-v1";

/// A provider-declared tool call inside a scripted turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockToolCallSpec {
    pub tool_call_id: String,
    pub name: macrovix_protocol::ai::AiToolName,
    pub arguments_digest: String,
    pub arguments: String,
}

/// One deterministic scripted turn: text chunks, an optional tool call, and
/// an optional structured-output payload, streamed in that order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MockTurn {
    pub text_chunks: Vec<String>,
    pub tool_call: Option<MockToolCallSpec>,
    pub structured_payload: Option<String>,
}

impl MockTurn {
    /// Renders the turn as raw provider frames (JSON bytes), in stream order.
    pub fn frames(&self) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        for text in &self.text_chunks {
            frames.push(
                json!({ "type": "text", "text": text })
                    .to_string()
                    .into_bytes(),
            );
        }
        if let Some(tool_call) = &self.tool_call {
            frames.push(
                json!({
                    "type": "toolCall",
                    "toolCallId": tool_call.tool_call_id,
                    "name": crate::detection::tool_name_wire(&tool_call.name),
                    "argumentsDigest": tool_call.arguments_digest,
                    "arguments": tool_call.arguments,
                })
                .to_string()
                .into_bytes(),
            );
        }
        if let Some(payload) = &self.structured_payload {
            frames.push(
                json!({ "type": "structured", "payload": payload })
                    .to_string()
                    .into_bytes(),
            );
        }
        frames
    }
}

/// Scripted offline adapter. Turns are consumed in script order; exhausting
/// the script is a deterministic error, never a replay.
#[derive(Debug)]
pub struct MockProviderAdapter {
    cursor: AtomicUsize,
    script: Vec<MockTurn>,
}

impl MockProviderAdapter {
    pub fn new(script: Vec<MockTurn>) -> Self {
        Self {
            cursor: AtomicUsize::new(0),
            script,
        }
    }

    /// Turns not yet consumed.
    pub fn turns_remaining(&self) -> usize {
        self.script
            .len()
            .saturating_sub(self.cursor.load(Ordering::Relaxed))
    }
}

impl ProviderAdapter for MockProviderAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }

    fn provenance(&self) -> &'static str {
        MOCK_PROVENANCE
    }

    fn stream(
        &self,
        request: &AiCompletionRequest,
        budget: &mut AiBudget,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(AiStreamEvent),
    ) -> Result<AiStreamSummary, AiProviderError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiProviderError::Cancelled);
        }
        let index = self.cursor.fetch_add(1, Ordering::Relaxed);
        let turn = self
            .script
            .get(index)
            .ok_or(AiProviderError::ScriptExhausted)?;

        let mut summary = AiStreamSummary {
            provenance: MOCK_PROVENANCE,
            events_emitted: 0,
            stream_bytes: 0,
            declared_tool_calls: Vec::new(),
            completed: false,
        };
        let mut sequence: u32 = 0;
        for frame_bytes in turn.frames() {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiProviderError::Cancelled);
            }
            let frame = parse_provider_frame(&frame_bytes)?;
            if let Some(declared) = declared_tool_call(&frame) {
                budget.admit_tool_call()?;
                summary.declared_tool_calls.push(declared);
            }
            sequence += 1;
            let event = frame_to_event(frame, &request.session_id, sequence);
            budget.admit_event(&event)?;
            sink(event.clone());
            summary.events_emitted += 1;
            summary.stream_bytes += event_payload_bytes(&event);
        }
        sequence += 1;
        let done = frame_to_event(ProviderFrame::Done, &request.session_id, sequence);
        budget.admit_event(&done)?;
        sink(done.clone());
        summary.events_emitted += 1;
        summary.completed = true;
        Ok(summary)
    }
}
