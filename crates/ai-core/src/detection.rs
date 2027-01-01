//! Provider-frame detection: bounded classification of raw provider payloads
//! into typed frames. This is the offline testable core of the
//! "detect streaming, tool calls and structured output" requirement; the
//! local/cloud transports in later slices feed their received bytes through
//! the same parser.

use crate::envelope::DeclaredToolCall;
use crate::error::AiProviderError;
use macrovix_protocol::ai::{AiStreamEvent, AiStreamEventKind, AiToolName};
use macrovix_workbench::sha256_hex;
use serde_json::Value;

/// Maximum bytes of one provider frame.
pub const MAX_FRAME_BYTES: usize = 4096;
/// Maximum bytes of one text delta; matches the contract `textDelta` cap.
pub const MAX_TEXT_DELTA_BYTES: usize = 1024;
/// Maximum bytes of one structured-output payload; must ride `textDelta`, so
/// it shares the contract cap.
pub const MAX_STRUCTURED_BYTES: usize = 1024;
pub const MAX_TOOL_CALL_ID_BYTES: usize = 64;
pub const MAX_TOOL_NAME_BYTES: usize = 64;
pub const MAX_DIGEST_BYTES: usize = 128;
pub const MAX_ERROR_CODE_BYTES: usize = 64;
/// Arguments ride the frame so the operator can see what they approve.
pub const MAX_ARGUMENTS_BYTES: usize = 2048;
/// Contract cap for `AiStreamEvent.sequence`.
pub const MAX_SEQUENCE: u32 = 100000;

/// One classified provider payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderFrame {
    TextDelta {
        text: String,
    },
    ToolCall {
        tool_call_id: String,
        name: AiToolName,
        arguments_digest: String,
        arguments: String,
    },
    StructuredOutput {
        payload: String,
    },
    Usage {
        prompt_bytes: u64,
        completion_bytes: u64,
    },
    Done,
    ProviderError {
        code: String,
    },
}

/// Parses one raw frame. Every failure is a [`AiProviderError::MalformedFrame`]
/// with a fixed reason literal.
pub fn parse_provider_frame(raw: &[u8]) -> Result<ProviderFrame, AiProviderError> {
    if raw.len() > MAX_FRAME_BYTES {
        return Err(AiProviderError::MalformedFrame(
            "frame exceeds the 4096-byte limit",
        ));
    }
    let value: Value = serde_json::from_slice(raw)
        .map_err(|_| AiProviderError::MalformedFrame("frame is not valid JSON"))?;
    let object = value.as_object().ok_or(AiProviderError::MalformedFrame(
        "frame is not a JSON object",
    ))?;
    let frame_type =
        object
            .get("type")
            .and_then(Value::as_str)
            .ok_or(AiProviderError::MalformedFrame(
                "missing type discriminator",
            ))?;
    match frame_type {
        "text" => {
            let text = string_field(object, "text", "text frame missing text")?;
            if text.len() > MAX_TEXT_DELTA_BYTES {
                return Err(AiProviderError::MalformedFrame(
                    "textDelta exceeds the 1024-byte limit",
                ));
            }
            Ok(ProviderFrame::TextDelta {
                text: text.to_string(),
            })
        }
        "toolCall" => {
            let tool_call_id =
                string_field(object, "toolCallId", "tool call frame missing toolCallId")?;
            if tool_call_id.is_empty() || tool_call_id.len() > MAX_TOOL_CALL_ID_BYTES {
                return Err(AiProviderError::MalformedFrame(
                    "tool call id must be 1..=64 bytes",
                ));
            }
            let name_wire = string_field(object, "name", "tool call frame missing name")?;
            if name_wire.len() > MAX_TOOL_NAME_BYTES {
                return Err(AiProviderError::MalformedFrame(
                    "tool call name exceeds the 64-byte limit",
                ));
            }
            let name: AiToolName = serde_json::from_value(Value::String(name_wire.to_string()))
                .map_err(|_| {
                    AiProviderError::MalformedFrame("tool call name is not a known AI tool")
                })?;
            let arguments_digest = string_field(
                object,
                "argumentsDigest",
                "tool call frame missing argumentsDigest",
            )?;
            if arguments_digest.len() > MAX_DIGEST_BYTES {
                return Err(AiProviderError::MalformedFrame(
                    "arguments digest exceeds the 128-byte limit",
                ));
            }
            let arguments = match object.get("arguments") {
                None => "",
                Some(value) => value.as_str().ok_or(AiProviderError::MalformedFrame(
                    "tool call arguments must be a string",
                ))?,
            };
            if arguments.len() > MAX_ARGUMENTS_BYTES {
                return Err(AiProviderError::MalformedFrame(
                    "tool call arguments exceed the 2048-byte limit",
                ));
            }
            if !arguments.is_empty() && sha256_hex(arguments.as_bytes()) != arguments_digest {
                return Err(AiProviderError::MalformedFrame(
                    "arguments digest does not match the arguments",
                ));
            }
            Ok(ProviderFrame::ToolCall {
                tool_call_id: tool_call_id.to_string(),
                name,
                arguments_digest: arguments_digest.to_string(),
                arguments: arguments.to_string(),
            })
        }
        "structured" => {
            let payload = string_field(object, "payload", "structured frame missing payload")?;
            if payload.len() > MAX_STRUCTURED_BYTES {
                return Err(AiProviderError::MalformedFrame(
                    "structured payload exceeds the 1024-byte limit",
                ));
            }
            Ok(ProviderFrame::StructuredOutput {
                payload: payload.to_string(),
            })
        }
        "usage" => {
            let prompt_bytes =
                js_safe_field(object, "promptBytes", "usage frame missing promptBytes")?;
            let completion_bytes = js_safe_field(
                object,
                "completionBytes",
                "usage frame missing completionBytes",
            )?;
            Ok(ProviderFrame::Usage {
                prompt_bytes,
                completion_bytes,
            })
        }
        "done" => Ok(ProviderFrame::Done),
        "error" => {
            let code = string_field(object, "code", "error frame missing code")?;
            if code.is_empty() || code.len() > MAX_ERROR_CODE_BYTES {
                return Err(AiProviderError::MalformedFrame(
                    "provider error code must be 1..=64 bytes",
                ));
            }
            Ok(ProviderFrame::ProviderError {
                code: code.to_string(),
            })
        }
        _ => Err(AiProviderError::MalformedFrame("unknown frame type")),
    }
}

/// The serde wire spelling of an AI tool name, recovered from the contract
/// enum itself so detection and generation can never drift apart.
pub fn tool_name_wire(name: &AiToolName) -> String {
    let wire = serde_json::to_string(name).unwrap_or_default();
    wire.trim_matches('"').to_string()
}

/// Maps a classified frame onto a contract-conformant stream event. Tool-call
/// typed details travel in the stream summary; the event detail carries the
/// tool name wire value so UI surfaces can label the notice.
pub fn frame_to_event(frame: ProviderFrame, session_id: &str, sequence: u32) -> AiStreamEvent {
    let (kind, text_delta, tool_call_id, detail): (AiStreamEventKind, String, String, String) =
        match frame {
            ProviderFrame::TextDelta { text } => (
                AiStreamEventKind::TextDelta,
                text,
                String::new(),
                String::new(),
            ),
            ProviderFrame::ToolCall {
                tool_call_id,
                name,
                arguments_digest,
                ..
            } => (
                AiStreamEventKind::ToolCall,
                String::new(),
                tool_call_id,
                format!("{} digest={}", tool_name_wire(&name), arguments_digest),
            ),
            ProviderFrame::StructuredOutput { payload } => (
                AiStreamEventKind::StructuredOutput,
                payload,
                String::new(),
                String::new(),
            ),
            ProviderFrame::Usage {
                prompt_bytes,
                completion_bytes,
            } => (
                AiStreamEventKind::Usage,
                String::new(),
                String::new(),
                format!(
                    "promptBytes={} completionBytes={}",
                    prompt_bytes, completion_bytes
                ),
            ),
            ProviderFrame::Done => (
                AiStreamEventKind::Done,
                String::new(),
                String::new(),
                String::new(),
            ),
            ProviderFrame::ProviderError { code } => {
                (AiStreamEventKind::Error, String::new(), String::new(), code)
            }
        };
    AiStreamEvent {
        sequence,
        session_id: session_id.to_string(),
        kind: event_kind_wire(&kind),
        text_delta,
        tool_call_id,
        detail,
    }
}

/// Builds the typed [`DeclaredToolCall`] for a parsed tool-call frame.
pub fn declared_tool_call(frame: &ProviderFrame) -> Option<DeclaredToolCall> {
    match frame {
        ProviderFrame::ToolCall {
            tool_call_id,
            name,
            arguments_digest,
            arguments,
        } => Some(DeclaredToolCall {
            tool_call_id: tool_call_id.clone(),
            name: *name,
            name_wire: tool_name_wire(name),
            arguments_digest: arguments_digest.clone(),
            arguments: arguments.clone(),
        }),
        _ => None,
    }
}

/// The serde wire spelling of a stream event kind, recovered from the contract
/// enum so emitted events always match the schema's accepted values.
pub fn event_kind_wire(kind: &AiStreamEventKind) -> String {
    let wire = serde_json::to_string(kind).unwrap_or_default();
    wire.trim_matches('"').to_string()
}

fn string_field<'a>(
    object: &'a serde_json::Map<String, Value>,
    key: &str,
    missing: &'static str,
) -> Result<&'a str, AiProviderError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or(AiProviderError::MalformedFrame(missing))
}

fn js_safe_field(
    object: &serde_json::Map<String, Value>,
    key: &str,
    missing: &'static str,
) -> Result<u64, AiProviderError> {
    let raw = object
        .get(key)
        .and_then(Value::as_u64)
        .ok_or(AiProviderError::MalformedFrame(missing))?;
    if raw > 9007199254740991 {
        return Err(AiProviderError::MalformedFrame(
            "usage counters exceed the JS-safe 53-bit range",
        ));
    }
    Ok(raw)
}
