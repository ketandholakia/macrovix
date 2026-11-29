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
            lines.push_str(&event.to_json_line());
            lines.push('\n');
        }
        lines
    }
}

impl DiagnosticEvent {
    /// One redacted JSON line shared by the in-memory export and the file sink.
    pub fn to_json_line(&self) -> String {
        let timestamp = self
            .timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|since| since.as_millis())
            .unwrap_or_default();
        serde_json::json!({
            "ts": timestamp,
            "correlationId": self.correlation_id,
            "process": self.process,
            "sessionGeneration": self.session_generation,
            "operation": self.operation,
            "classification": self.classification.as_str(),
            "elapsedMs": self.elapsed_ms,
            "detail": redact(&self.detail),
        })
        .to_string()
    }
}

/// Bounded, rotating JSONL sink for persisted diagnostics. The active file stays under
/// `max_file_bytes`, at most `max_files` rotation files are retained, and every written
/// line is redacted. Any write failure disables the sink permanently instead of
/// crashing the broker; the in-memory log keeps working.
pub struct FileSink {
    inner: std::sync::Mutex<FileSinkState>,
}

/// Alias used by consumers that persist bridge diagnostics.
pub type DiagnosticFileSink = FileSink;

struct FileSinkState {
    directory: std::path::PathBuf,
    base_name: String,
    max_file_bytes: u64,
    max_files: usize,
    current: Option<(std::fs::File, u64)>,
    disabled: bool,
}

impl FileSink {
    /// Create the directory and prune rotations beyond the retention bound.
    pub fn create(
        directory: &std::path::Path,
        base_name: &str,
        max_file_bytes: u64,
        max_files: usize,
    ) -> std::io::Result<Self> {
        if base_name.is_empty()
            || base_name.contains(['\\', '/', ':'])
            || max_file_bytes == 0
            || max_files == 0
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid diagnostic sink configuration",
            ));
        }
        std::fs::create_dir_all(directory)?;
        // Retention pruning at startup: keep only the newest `max_files - 1` rotations
        // plus the active file, so a long-lived installation cannot accumulate files.
        let mut rotations: Vec<u32> = std::fs::read_dir(directory)?
            .filter_map(Result::ok)
            .filter_map(|entry| rotation_index(&entry.file_name().to_string_lossy(), base_name))
            .collect();
        rotations.sort_unstable();
        for index in rotations
            .iter()
            .take(rotations.len().saturating_sub(max_files - 1))
        {
            let _ = std::fs::remove_file(directory.join(format!("{base_name}.{index}.jsonl")));
        }
        Ok(Self {
            inner: std::sync::Mutex::new(FileSinkState {
                directory: directory.to_path_buf(),
                base_name: base_name.to_string(),
                max_file_bytes,
                max_files,
                current: None,
                disabled: false,
            }),
        })
    }

    pub fn is_disabled(&self) -> bool {
        self.inner.lock().unwrap().disabled
    }

    /// Append one pre-serialized line. Fails soft: write errors disable the sink.
    pub fn append(&self, line: &str) {
        let mut state = match self.inner.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        if state.disabled {
            return;
        }
        if let Err(error) = state.write(line) {
            state.disabled = true;
            state.current = None;
            let _ = error; // diagnostics must never break the caller
        }
    }
}

fn rotation_index(file_name: &str, base_name: &str) -> Option<u32> {
    let rotated = format!("{base_name}.");
    let rest = file_name.strip_prefix(&rotated)?;
    let index = rest.strip_suffix(".jsonl")?;
    index.parse().ok()
}

impl FileSinkState {
    fn write(&mut self, line: &str) -> std::io::Result<()> {
        use std::io::Write;
        if self.current.is_none() {
            let path = self.directory.join(format!("{}.jsonl", self.base_name));
            self.current = Some((
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)?,
                std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0),
            ));
        }
        let line_bytes = line.len() as u64 + 1;
        let (_, size) = self.current.as_ref().unwrap();
        if *size > 0 && *size + line_bytes > self.max_file_bytes {
            self.rotate()?;
        }
        let (file, size) = self.current.as_mut().unwrap();
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        *size += line_bytes;
        Ok(())
    }

    /// Shift `base.N` to `base.N+1` (newest first), drop the oldest beyond retention,
    /// and start a fresh active file.
    fn rotate(&mut self) -> std::io::Result<()> {
        self.current = None;
        let existing: Vec<u32> = std::fs::read_dir(&self.directory)?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                rotation_index(&entry.file_name().to_string_lossy(), &self.base_name)
            })
            .collect();
        for index in existing.iter().rev() {
            let from = self
                .directory
                .join(format!("{}.{}.jsonl", self.base_name, index));
            if *index + 1 >= self.max_files as u32 {
                let _ = std::fs::remove_file(from);
            } else {
                let to = self
                    .directory
                    .join(format!("{}.{}.jsonl", self.base_name, index + 1));
                let _ = std::fs::rename(from, to);
            }
        }
        let rotated = self.directory.join(format!("{}.1.jsonl", self.base_name));
        let active = self.directory.join(format!("{}.jsonl", self.base_name));
        if active.exists() {
            let _ = std::fs::remove_file(&rotated);
            std::fs::rename(&active, rotated)?;
        }
        // Reopen a fresh active file so the next line lands in the new generation.
        self.current = Some((
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&active)?,
            0,
        ));
        Ok(())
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

    #[test]
    fn file_sink_rotates_bounded_and_writes_redacted_structured_lines() {
        let directory =
            std::env::temp_dir().join(format!("macrovix-sink-{}-rot", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        // Rotation triggers before a write would exceed the bound; a single oversized
        // line is still written (events are frame-bounded upstream).
        let sink = FileSink::create(&directory, "bridge", 500, 3).unwrap();
        for index in 0..9 {
            let mut item = event("filler");
            item.correlation_id = index.to_string();
            sink.append(&item.to_json_line());
        }
        assert!(!sink.is_disabled());
        let mut files: Vec<(String, u64)> = std::fs::read_dir(&directory)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, entry.metadata().unwrap().len())
            })
            .collect();
        files.sort();
        assert!(
            files.len() <= 3,
            "retention bounds the file count: {files:?}"
        );
        assert!(files.len() >= 2, "rotation must have happened: {files:?}");
        for (name, size) in &files {
            assert!(
                name.starts_with("bridge") && name.ends_with(".jsonl"),
                "{name}"
            );
            assert!(*size <= 500, "{name} exceeded the byte bound: {size}");
        }
        // Written content is redacted and structured.
        let combined: String = files
            .iter()
            .map(|(name, _)| std::fs::read_to_string(directory.join(name)).unwrap())
            .collect();
        assert!(combined.contains(r#""correlationId":"8""#), "{combined}");
        assert!(combined.contains(r#""sessionGeneration":2"#));
        assert!(combined.contains(r#""classification":"success""#));
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn file_sink_prunes_old_rotations_on_creation_and_redacts_paths() {
        let directory =
            std::env::temp_dir().join(format!("macrovix-sink-{}-prune", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        for index in 1..=6 {
            std::fs::write(directory.join(format!("bridge.{index}.jsonl")), "stale").unwrap();
        }
        let sink = FileSink::create(&directory, "bridge", 10_000, 3).unwrap();
        let mut item = event(r#"attached to C:\Users\operator\secret.vsd"#);
        item.detail = r#"target C:\Users\operator\secret.vsd"#.to_string();
        sink.append(&item.to_json_line());
        let remaining: Vec<String> = std::fs::read_dir(&directory)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(remaining.len(), 3, "{remaining:?}");
        let active = std::fs::read_to_string(directory.join("bridge.jsonl")).unwrap();
        assert!(active.contains("[REDACTED]"), "{active}");
        assert!(!active.contains("operator"), "{active}");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn file_sink_fails_soft_on_unwritable_directories() {
        // A path whose parent is a file can never become a directory.
        let file = std::env::temp_dir().join(format!("macrovix-sink-{}-block", std::process::id()));
        std::fs::write(&file, "not a directory").unwrap();
        let blocked = file.join("diagnostics");
        let sink = FileSink::create(&blocked, "bridge", 1_000, 3);
        assert!(sink.is_err());
        std::fs::remove_file(&file).unwrap();

        // A sink whose directory disappears later disables itself instead of panicking.
        let directory =
            std::env::temp_dir().join(format!("macrovix-sink-{}-gone", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let sink = FileSink::create(&directory, "bridge", 1_000, 3).unwrap();
        std::fs::remove_dir_all(&directory).unwrap();
        sink.append(&event("after removal").to_json_line());
        assert!(sink.is_disabled());
    }
}
