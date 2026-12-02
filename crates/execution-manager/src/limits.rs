use macrovix_protocol::execution::{ExecutionDiagnosticEvent, LogLine};

pub const MAX_TIMEOUT_MS: u32 = 300_000;
pub const MAX_BATCH_ITEMS: usize = 256;
pub const MAX_LOG_LINES: usize = 2_000;
pub const MAX_LOG_BYTES: usize = 512 * 1024;
pub const MAX_CONCURRENT_EXECUTIONS: usize = 2;
pub const MAX_PENDING_QUEUE: usize = 16;
pub const MAX_PARAMETER_BYTES: usize = 65_536;
pub const MAX_DEBUG_SESSIONS: usize = 4;
pub const MAX_BREAKPOINTS: usize = 128;
pub const MAX_STACK_FRAMES: usize = 128;
pub const MAX_VARIABLES: usize = 256;
pub const MAX_VARIABLE_BYTES: usize = 65_536;
pub const MAX_DIAGNOSTIC_EVENTS: usize = 256;
pub const MAX_HISTORY_RUNS: usize = 128;
pub const MAX_BATCH_OUTPUT_BYTES: usize = 1_048_576;

pub fn redact_sensitive(input: &str) -> String {
    let mut out = input.to_string();
    for marker in ["password=", "token=", "secret=", "Bearer ", "api_key="] {
        if let Some(idx) = out.find(marker) {
            out.truncate(idx + marker.len());
            out.push_str("[REDACTED]");
        }
    }
    if out.len() > 1024 {
        out.truncate(1021);
        out.push_str("...");
    }
    out
}

#[derive(Debug, Default)]
pub struct BoundedLogBuffer {
    lines: Vec<LogLine>,
    total_bytes: usize,
    truncated: bool,
}

impl BoundedLogBuffer {
    pub fn push(&mut self, raw: &str) {
        if self.lines.len() >= MAX_LOG_LINES {
            self.truncated = true;
            return;
        }
        let clean = redact_sensitive(raw);
        if self.total_bytes + clean.len() > MAX_LOG_BYTES {
            self.truncated = true;
            return;
        }
        self.total_bytes += clean.len();
        let seq = (self.lines.len() + 1) as u32;
        self.lines.push(LogLine {
            sequence: seq,
            text: clean,
        });
    }

    pub fn lines(&self) -> &[LogLine] {
        &self.lines
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

pub fn push_bounded_diagnostic(
    list: &mut Vec<ExecutionDiagnosticEvent>,
    level: &str,
    category: &str,
    message: &str,
    source_path: &str,
    line: u32,
) {
    if list.len() >= MAX_DIAGNOSTIC_EVENTS {
        return;
    }
    let seq = (list.len() + 1) as u32;
    list.push(ExecutionDiagnosticEvent {
        sequence: seq,
        level: level.to_string(),
        category: category.to_string(),
        message: redact_sensitive(message),
        source_path: source_path.chars().take(260).collect(),
        line,
    });
}
