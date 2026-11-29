use std::time::SystemTime;

/// Maximum retained events. Older events are dropped, which bounds memory and every
/// export; rotation to a second file is the operator's export choice.
pub const DIAGNOSTIC_CAPACITY: usize = 512;

/// Classified outcomes. The class, not the payload, is what gets exported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classification {
    Success,
    Rejected,
    ContractViolation,
    ApplicationDenied,
    TransportFailure,
    Deadline,
}

impl Classification {
    pub fn as_str(self) -> &'static str {
        match self {
            Classification::Success => "success",
            Classification::Rejected => "rejected",
            Classification::ContractViolation => "contract-violation",
            Classification::ApplicationDenied => "application-denied",
            Classification::TransportFailure => "transport-failure",
            Classification::Deadline => "deadline",
        }
    }
}

/// Classify an RPC error code. Unknown codes stay unclassified rather than guessed.
pub fn classify_rpc(code: i32) -> Option<Classification> {
    match code {
        -32600 | -32601 => Some(Classification::Rejected),
        -32602 | -32603 => Some(Classification::ContractViolation),
        32_001..=32_999 | -32_099..=-32_001 => Some(Classification::ApplicationDenied),
        _ => None,
    }
}

/// One correlated diagnostic event: request correlation id, owning process identity,
/// session generation, classified outcome and elapsed time. `detail` is always passed
/// through [`redact`] on export, never stored raw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticEvent {
    pub timestamp: SystemTime,
    pub correlation_id: String,
    pub process: String,
    pub session_generation: Option<u32>,
    pub operation: String,
    pub classification: Classification,
    pub elapsed_ms: u64,
    pub detail: String,
}

/// Redact tokens, absolute paths and long opaque strings from free text. Applied on
/// every export so no secret, source or sensitive path can reach the default output.
pub fn redact(text: &str) -> String {
    let mut redacted = String::with_capacity(text.len());
    let mut word = String::new();
    for character in text.chars() {
        if character.is_alphanumeric() || matches!(character, '\\' | '/' | '.' | ':' | '-' | '_') {
            word.push(character);
            continue;
        }
        redacted.push_str(&redact_word(&word));
        word.clear();
        redacted.push(character);
    }
    redacted.push_str(&redact_word(&word));
    redacted
}

fn redact_word(word: &str) -> String {
    if word.is_empty() {
        return String::new();
    }
    let looks_like_path = word.contains('\\') || word.contains('/') || word.contains(':');
    let looks_like_secret = word.len() >= 16 && !word.chars().all(|c| c.is_ascii_digit());
    if looks_like_path || looks_like_secret {
        "[REDACTED]".to_string()
    } else {
        word.to_string()
    }
}

#[derive(Default)]
pub struct DiagnosticLog {
    events: std::collections::VecDeque<DiagnosticEvent>,
}

impl DiagnosticLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one event; the buffer is bounded, so the oldest entry rotates out.
    pub fn record(&mut self, event: DiagnosticEvent) {
        while self.events.len() >= DIAGNOSTIC_CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Redacted JSON lines. This is the only export path; raw events never leave.
    pub fn export(&self) -> String {
        let mut lines = String::new();
        for event in &self.events {
            let timestamp = event
                .timestamp
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|since| since.as_millis())
                .unwrap_or_default();
            let event_json = serde_json::json!({
                "ts": timestamp,
                "correlationId": event.correlation_id,
                "process": event.process,
                "sessionGeneration": event.session_generation,
                "operation": event.operation,
                "classification": event.classification.as_str(),
                "elapsedMs": event.elapsed_ms,
                "detail": redact(&event.detail),
            });
            lines.push_str(&event_json.to_string());
            lines.push('\n');
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn event(detail: &str) -> DiagnosticEvent {
        DiagnosticEvent {
            timestamp: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            correlation_id: "42".to_string(),
            process: "MacroVix.MockBridge.exe".to_string(),
            session_generation: Some(2),
            operation: "corel.connect".to_string(),
            classification: Classification::Success,
            elapsed_ms: 12,
            detail: detail.to_string(),
        }
    }

    #[test]
    fn the_log_is_bounded_and_drops_the_oldest_entries() {
        let mut log = DiagnosticLog::new();
        for index in 0..(DIAGNOSTIC_CAPACITY + 16) {
            let mut item = event("filler");
            item.correlation_id = index.to_string();
            log.record(item);
        }
        assert_eq!(log.len(), DIAGNOSTIC_CAPACITY);
        let export = log.export();
        assert!(export.contains(r#""correlationId":"527""#));
        assert!(!export.contains(r#""correlationId":"15""#));
    }

    #[test]
    fn exports_are_redacted_and_correlated() {
        let mut log = DiagnosticLog::new();
        log.record(event(
            r#"attached to C:\Users\operator\Documents\secret.vsd with token 0f1e2d3c4b5a6978"#,
        ));
        let export = log.export();
        assert!(!export.contains("operator"), "{export}");
        assert!(!export.contains("0f1e2d3c4b5a6978"), "{export}");
        assert!(export.contains("[REDACTED]"));
        assert!(export.contains(r#""correlationId":"42""#));
        assert!(export.contains(r#""sessionGeneration":2"#));
        assert!(export.contains(r#""classification":"success""#));
        assert!(export.contains(r#""elapsedMs":12"#));
    }

    #[test]
    fn rpc_codes_are_classified_exhaustively_for_known_families() {
        assert_eq!(classify_rpc(-32601), Some(Classification::Rejected));
        assert_eq!(
            classify_rpc(-32602),
            Some(Classification::ContractViolation)
        );
        assert_eq!(
            classify_rpc(-32603),
            Some(Classification::ContractViolation)
        );
        assert_eq!(
            classify_rpc(-32006),
            Some(Classification::ApplicationDenied)
        );
        assert_eq!(
            classify_rpc(-32001),
            Some(Classification::ApplicationDenied)
        );
        assert_eq!(
            classify_rpc(-32002),
            Some(Classification::ApplicationDenied)
        );
        assert_eq!(classify_rpc(-32700), None);
    }

    #[test]
    fn redaction_keeps_short_identifiers_and_removes_paths_and_secrets() {
        assert_eq!(redact("corel.connect ok"), "corel.connect ok");
        assert_eq!(redact(r"C:\temp\x"), "[REDACTED]");
        assert_eq!(redact("abc123def456ghij"), "[REDACTED]");
        assert_eq!(redact("42"), "42");
    }
}
