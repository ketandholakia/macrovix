//! Budget accounting for provider streams: byte, event, and tool-call caps
//! plus an optional wall-clock deadline. The adapter checks the budget before
//! every emission, so a runaway provider is stopped deterministically at a
//! known boundary instead of being trusted.

use crate::detection::MAX_SEQUENCE;
use crate::envelope::event_payload_bytes;
use crate::error::AiProviderError;
use macrovix_protocol::ai::AiStreamEvent;
use std::time::Instant;

pub const DEFAULT_MAX_STREAM_BYTES: usize = 1024 * 1024;
pub const DEFAULT_MAX_EVENTS: u32 = 4096;
pub const DEFAULT_MAX_TOOL_CALLS: u32 = 32;

#[derive(Debug, Clone)]
pub struct AiBudget {
    max_stream_bytes: usize,
    max_events: u32,
    max_tool_calls: u32,
    deadline: Option<Instant>,
    stream_bytes: usize,
    events: u32,
    tool_calls: u32,
}

impl AiBudget {
    pub fn new(
        max_stream_bytes: usize,
        max_events: u32,
        max_tool_calls: u32,
        deadline: Option<Instant>,
    ) -> Self {
        Self {
            max_stream_bytes,
            max_events,
            max_tool_calls,
            deadline,
            stream_bytes: 0,
            events: 0,
            tool_calls: 0,
        }
    }

    /// Offline defaults with no deadline; services add the deadline.
    pub fn default_offline() -> Self {
        Self::new(
            DEFAULT_MAX_STREAM_BYTES,
            DEFAULT_MAX_EVENTS,
            DEFAULT_MAX_TOOL_CALLS,
            None,
        )
    }

    /// Admits one event: checks the deadline, the event count, the sequence
    /// contract cap, and the cumulative byte count.
    pub fn admit_event(&mut self, event: &AiStreamEvent) -> Result<(), AiProviderError> {
        self.check_deadline()?;
        if self.events >= self.max_events {
            return Err(AiProviderError::BudgetExhausted("events"));
        }
        if event.sequence == 0 || event.sequence > MAX_SEQUENCE {
            return Err(AiProviderError::BudgetExhausted("events"));
        }
        let payload = event_payload_bytes(event);
        if self.stream_bytes + payload > self.max_stream_bytes {
            return Err(AiProviderError::BudgetExhausted("streamBytes"));
        }
        self.events += 1;
        self.stream_bytes += payload;
        Ok(())
    }

    /// Admits one provider-declared tool call.
    pub fn admit_tool_call(&mut self) -> Result<(), AiProviderError> {
        if self.tool_calls >= self.max_tool_calls {
            return Err(AiProviderError::BudgetExhausted("toolCalls"));
        }
        self.tool_calls += 1;
        Ok(())
    }

    fn check_deadline(&self) -> Result<(), AiProviderError> {
        match self.deadline {
            Some(deadline) if Instant::now() > deadline => Err(AiProviderError::DeadlineExceeded),
            _ => Ok(()),
        }
    }

    /// Consumed counters: `(stream_bytes, events, tool_calls)`.
    pub fn consumed(&self) -> (usize, u32, u32) {
        (self.stream_bytes, self.events, self.tool_calls)
    }
}
