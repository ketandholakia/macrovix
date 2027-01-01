//! Deterministic provider errors. Every variant carries a fixed code and
//! fixed reason literals — no dynamic strings — so failures are reproducible
//! and safe to surface in audit records.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiProviderError {
    /// The cancellation flag was observed; the stream stopped cleanly with no
    /// side effects.
    Cancelled,
    /// The budget deadline passed before the stream completed.
    DeadlineExceeded,
    /// A budget dimension was exhausted. Payload names the dimension:
    /// `streamBytes`, `events`, or `toolCalls`.
    BudgetExhausted(&'static str),
    /// A provider payload frame failed detection. Reasons are fixed literals.
    MalformedFrame(&'static str),
    /// The mock script has no further turns.
    ScriptExhausted,
    /// The request text contains a vaulted provider key.
    SecretInRequest,
    /// The model server could not be used. Reasons are fixed literals.
    Transport(&'static str),
}

impl AiProviderError {
    /// Stable machine-readable code for audit and UI surfaces.
    pub fn code(&self) -> &'static str {
        match self {
            AiProviderError::Cancelled => "cancelled",
            AiProviderError::DeadlineExceeded => "deadlineExceeded",
            AiProviderError::BudgetExhausted(_) => "budgetExhausted",
            AiProviderError::MalformedFrame(_) => "malformedFrame",
            AiProviderError::ScriptExhausted => "scriptExhausted",
            AiProviderError::SecretInRequest => "secretInRequest",
            AiProviderError::Transport(_) => "transportFailed",
        }
    }

    /// Fixed human-readable reason, deterministic per variant.
    pub fn reason(&self) -> &'static str {
        match self {
            AiProviderError::Cancelled => "AI stream cancelled.",
            AiProviderError::DeadlineExceeded => "AI stream deadline exceeded.",
            AiProviderError::BudgetExhausted(dimension) => match *dimension {
                "streamBytes" => "AI stream byte budget exhausted.",
                "events" => "AI stream event budget exhausted.",
                "toolCalls" => "AI tool call budget exhausted.",
                _ => "AI stream budget exhausted.",
            },
            AiProviderError::MalformedFrame(reason) => reason,
            AiProviderError::ScriptExhausted => "Mock AI script has no further turns.",
            AiProviderError::SecretInRequest => "The request contains a stored provider key.",
            AiProviderError::Transport(reason) => reason,
        }
    }
}

impl fmt::Display for AiProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} [{}]", self.reason(), self.code())
    }
}

impl std::error::Error for AiProviderError {}
