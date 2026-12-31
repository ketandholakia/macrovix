//! Redaction enforcement (`T6-03`): vaulted secrets must not reach a provider
//! as content, an emitted event, or an audit line.

use crate::adapter::ProviderAdapter;
use crate::budget::AiBudget;
use crate::envelope::{AiCompletionRequest, AiStreamSummary, event_payload_bytes};
use crate::error::AiProviderError;
use macrovix_platform_core::diagnostics::redact;
use macrovix_protocol::ai::{AiStreamEvent, ProviderKind};
use macrovix_security::secrets::{SecretValue, SecretVault, VaultError};
use std::sync::atomic::AtomicBool;

const MARK: &str = "[REDACTED]";
/// Contract bounds (`contracts/ai.schema.json`) that replacement must respect.
const MAX_TEXT_DELTA_CHARS: usize = 1024;
const MAX_DETAIL_CHARS: usize = 256;

/// The vault names holding provider keys.
pub const PROVIDER_SECRET_NAMES: [&str; 2] = ["local-endpoint", "cloud"];

pub struct Redactor {
    secrets: Vec<SecretValue>,
}

impl Redactor {
    pub fn new(secrets: Vec<SecretValue>) -> Self {
        Self { secrets }
    }

    /// Loads every provider key. A vault failure is returned rather than
    /// producing a redactor that silently misses a key.
    pub fn from_vault(vault: &dyn SecretVault) -> Result<Self, VaultError> {
        let mut secrets = Vec::new();
        for name in PROVIDER_SECRET_NAMES {
            if let Some(secret) = vault.load(name)? {
                secrets.push(secret);
            }
        }
        Ok(Self { secrets })
    }

    pub fn contains_secret(&self, text: &str) -> bool {
        self.secrets
            .iter()
            .any(|secret| text.contains(secret.expose()))
    }

    /// Replaces exact vaulted values only, so model output stays readable.
    pub fn scrub(&self, text: &str) -> String {
        let mut clean = text.to_string();
        for secret in &self.secrets {
            clean = clean.replace(secret.expose(), MARK);
        }
        clean
    }

    /// For audit and log lines: vaulted values, then the shared diagnostic
    /// rules for tokens, paths and long opaque strings.
    pub fn for_audit(&self, text: &str) -> String {
        redact(&self.scrub(text))
    }

    fn scrub_bounded(&self, text: &str, max_chars: usize) -> String {
        self.scrub(text).chars().take(max_chars).collect()
    }
}

/// Wraps any adapter so redaction cannot be skipped by a caller.
///
/// Each event is scrubbed on its own: a secret that a provider splits across
/// two text deltas is not caught here.
pub struct RedactingAdapter<A> {
    inner: A,
    redactor: Redactor,
}

impl<A: ProviderAdapter> RedactingAdapter<A> {
    pub fn new(inner: A, redactor: Redactor) -> Self {
        Self { inner, redactor }
    }
}

impl<A: ProviderAdapter> ProviderAdapter for RedactingAdapter<A> {
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }

    fn provenance(&self) -> &'static str {
        self.inner.provenance()
    }

    fn stream(
        &self,
        request: &AiCompletionRequest,
        budget: &mut AiBudget,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(AiStreamEvent),
    ) -> Result<AiStreamSummary, AiProviderError> {
        // Refused, not rewritten: the operator must learn a key was in the text.
        if self.redactor.contains_secret(&request.prompt) {
            return Err(AiProviderError::SecretInRequest);
        }
        let mut emitted_bytes = 0;
        let mut summary = self
            .inner
            .stream(request, budget, cancel, &mut |mut event| {
                event.text_delta = self
                    .redactor
                    .scrub_bounded(&event.text_delta, MAX_TEXT_DELTA_CHARS);
                event.detail = self.redactor.scrub_bounded(&event.detail, MAX_DETAIL_CHARS);
                event.tool_call_id = self.redactor.scrub(&event.tool_call_id);
                emitted_bytes += event_payload_bytes(&event);
                sink(event);
            })?;
        summary.stream_bytes = emitted_bytes;
        for call in &mut summary.declared_tool_calls {
            call.tool_call_id = self.redactor.scrub(&call.tool_call_id);
            call.arguments_digest = self.redactor.scrub(&call.arguments_digest);
        }
        Ok(summary)
    }
}
