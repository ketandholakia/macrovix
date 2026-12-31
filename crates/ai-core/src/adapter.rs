//! The provider-adapter abstraction. Adapters are synchronous and
//! cancellation-cooperative (house [`RuntimeProvider`](::macrovix_protocol) style):
//! they check the cancel flag between emissions and never block indefinitely.
//! Network egress is added only by later, separately gated transports behind
//! this same trait.

use crate::budget::AiBudget;
use crate::envelope::{AiCompletionRequest, AiStreamSummary};
use crate::error::AiProviderError;
use macrovix_protocol::ai::{AiStreamEvent, ProviderKind};
use std::sync::atomic::AtomicBool;

impl<A: ProviderAdapter + ?Sized> ProviderAdapter for Box<A> {
    fn kind(&self) -> ProviderKind {
        (**self).kind()
    }

    fn provenance(&self) -> &'static str {
        (**self).provenance()
    }

    fn stream(
        &self,
        request: &AiCompletionRequest,
        budget: &mut AiBudget,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(AiStreamEvent),
    ) -> Result<AiStreamSummary, AiProviderError> {
        (**self).stream(request, budget, cancel, sink)
    }
}

pub trait ProviderAdapter {
    /// The provider kind this adapter serves.
    fn kind(&self) -> ProviderKind;

    /// Fixed provenance string recorded in summaries and audit rows.
    fn provenance(&self) -> &'static str;

    /// Streams one completion turn. Events are handed to `sink` in order with
    /// sequence numbers starting at 1; a terminating `done` event is always
    /// the final emission on success. The budget must admit every event and
    /// tool call; the cancel flag stops the stream cleanly at the next
    /// boundary with [`AiProviderError::Cancelled`].
    fn stream(
        &self,
        request: &AiCompletionRequest,
        budget: &mut AiBudget,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(AiStreamEvent),
    ) -> Result<AiStreamSummary, AiProviderError>;
}
