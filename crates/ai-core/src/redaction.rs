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

pub(crate) const MARK: &str = "[REDACTED]";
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

    /// For outbound context: vaulted values, private key blocks, recognisable
    /// tokens, assigned credentials and user profile names. Returns the text and
    /// whether anything changed. Pattern matching cannot find every secret, so
    /// the operator preview remains the final check.
    pub fn for_context(&self, text: &str) -> (String, bool) {
        let scrubbed = self.scrub(text);
        let mut clean = String::with_capacity(scrubbed.len());
        let mut in_key_block = false;
        for line in scrubbed.split_inclusive('\n') {
            let body = line.trim_end_matches(['\r', '\n']);
            let ending = &line[body.len()..];
            if in_key_block {
                in_key_block = !(body.contains("-----END") && body.contains("PRIVATE KEY"));
                continue;
            }
            if body.contains("-----BEGIN") && body.contains("PRIVATE KEY") {
                in_key_block = !body.contains("-----END");
                clean.push_str(MARK);
            } else {
                clean.push_str(&redact_profile_names(&redact_assignment(&redact_tokens(
                    body,
                ))));
            }
            clean.push_str(ending);
        }
        let changed = clean != text;
        (clean, changed)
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

const TOKEN_PREFIXES: [&str; 8] = [
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "xoxb-",
    "AKIA",
    "eyJ",
];
const CREDENTIAL_WORDS: [&str; 9] = [
    "password",
    "passwd",
    "pwd",
    "secret",
    "apikey",
    "api_key",
    "api-key",
    "token",
    "authorization",
];

/// Replaces long words with a well-known credential prefix, and bearer values.
fn redact_tokens(line: &str) -> String {
    let mut clean = String::with_capacity(line.len());
    let mut bearer = false;
    let is_token = |c: char| c.is_ascii_alphanumeric() || "-_.+/=".contains(c);
    let mut rest = line;
    while !rest.is_empty() {
        let start = rest.find(is_token).unwrap_or(rest.len());
        clean.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(|c| !is_token(c)).unwrap_or(rest.len());
        let (word, tail) = rest.split_at(end);
        let secret = (bearer && word.len() >= 8)
            || (word.len() >= 16 && TOKEN_PREFIXES.iter().any(|p| word.starts_with(p)));
        clean.push_str(if secret { MARK } else { word });
        bearer = word.eq_ignore_ascii_case("bearer");
        rest = tail;
    }
    clean
}

/// Hides the value in `password = "..."`, `"apiKey": "..."`, `API_KEY=...` and
/// `Pwd=...;`, for every occurrence on the line. Unquoted values need a digit,
/// so `token = NextToken()` survives.
fn redact_assignment(line: &str) -> String {
    let mut clean = line.to_string();
    let mut from = 0;
    loop {
        // ASCII lower-casing keeps byte offsets valid.
        let lower = clean.to_ascii_lowercase();
        let Some(keyword) = CREDENTIAL_WORDS
            .iter()
            .filter_map(|word| lower[from..].find(word).map(|at| from + at + word.len()))
            .min()
        else {
            return clean;
        };
        from = keyword;
        if let Some((start, length)) = assigned_value(&clean, keyword) {
            clean.replace_range(start..start + length, MARK);
            from = start + MARK.len();
        }
    }
}

/// Byte range of a credential-looking value assigned after `keyword`.
fn assigned_value(line: &str, keyword: usize) -> Option<(usize, usize)> {
    let mut start = keyword + line[keyword..].find(['=', ':'])? + 1;
    start += line[start..].len() - line[start..].trim_start_matches(['=', ' ', '\t']).len();
    let value = &line[start..];
    let (start, length) = match value.chars().next()? {
        quote @ ('"' | '\'') => (start + 1, value[1..].find(quote).unwrap_or(value.len() - 1)),
        _ => {
            let length = value
                .find([' ', '\t', ';', ',', '&'])
                .unwrap_or(value.len());
            let bare = &value[..length];
            if bare.len() < 6 || bare.contains('(') || !bare.bytes().any(|b| b.is_ascii_digit()) {
                return None;
            }
            (start, length)
        }
    };
    (length > 0 && &line[start..start + length] != MARK).then_some((start, length))
}

/// `C:\Users\name\` and `/home/name/` carry the account name.
fn redact_profile_names(line: &str) -> String {
    let mut clean = line.to_string();
    for marker in ["\\Users\\", "\\\\Users\\\\", "/Users/", "/home/"] {
        let mut from = 0;
        while let Some(found) = clean[from..].find(marker) {
            let start = from + found + marker.len();
            let length = clean[start..]
                .find(['\\', '/', '"', '\''])
                .unwrap_or(clean.len() - start);
            if length > 0 {
                clean.replace_range(start..start + length, MARK);
                from = start + MARK.len();
            } else {
                from = start;
            }
        }
    }
    clean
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
        let mut outbound = std::iter::once(&request.prompt)
            .chain(request.context.iter().map(|entry| &entry.content))
            .chain(
                request
                    .tool_exchanges
                    .iter()
                    .flat_map(|exchange| [&exchange.arguments, &exchange.result]),
            );
        if outbound.any(|text| self.redactor.contains_secret(text)) {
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
            // A scrubbed argument no longer matches its digest, so it is never run.
            call.arguments = self.redactor.scrub(&call.arguments);
        }
        Ok(summary)
    }
}
