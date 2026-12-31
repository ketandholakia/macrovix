use super::*;
use macrovix_protocol::ai::{AiMode, AiStreamEvent, AiToolName, ProviderKind};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn request() -> AiCompletionRequest {
    AiCompletionRequest::new("ais_1", AiMode::Plan, "plan a rectangle", None).unwrap()
}

fn collect_events(
    adapter: &MockProviderAdapter,
    request: &AiCompletionRequest,
    budget: &mut AiBudget,
) -> Result<(Vec<AiStreamEvent>, AiStreamSummary), AiProviderError> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut events = Vec::new();
    let mut sink = |event: AiStreamEvent| events.push(event);
    let summary = adapter.stream(request, budget, &cancel, &mut sink)?;
    Ok((events, summary))
}

#[test]
fn scripted_turn_streams_text_tool_and_done_through_detection() {
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: vec!["Plan: ".to_string(), "create rectangle".to_string()],
        tool_call: Some(MockToolCallSpec {
            tool_call_id: "tc_1".to_string(),
            name: AiToolName::ProposePatch,
            arguments_digest: "digest-1".to_string(),
            arguments: String::new(),
        }),
        structured_payload: None,
    }]);
    assert_eq!(adapter.kind(), ProviderKind::Mock);
    assert_eq!(adapter.provenance(), MOCK_PROVENANCE);
    assert_eq!(adapter.turns_remaining(), 1);

    let request = request();
    let mut budget = AiBudget::default_offline();
    let (events, summary) = collect_events(&adapter, &request, &mut budget).unwrap();

    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(kinds, ["textDelta", "textDelta", "toolCall", "done"]);
    let sequences: Vec<u32> = events.iter().map(|event| event.sequence).collect();
    assert_eq!(sequences, [1, 2, 3, 4]);
    assert!(events.iter().all(|event| event.session_id == "ais_1"));
    assert_eq!(events[2].tool_call_id, "tc_1");
    assert_eq!(events[2].detail, "proposePatch digest=digest-1");
    assert_eq!(events[3].kind, "done");

    // Every emitted event must satisfy the cross-language contract validator.
    for event in &events {
        let value = serde_json::to_value(event).unwrap();
        assert!(
            macrovix_protocol::ai::check_ai_value("AiStreamEvent", &value).is_ok(),
            "{event:?}"
        );
    }

    assert!(summary.completed);
    assert_eq!(summary.events_emitted, 4);
    assert_eq!(summary.provenance, MOCK_PROVENANCE);
    assert_eq!(summary.declared_tool_calls.len(), 1);
    assert_eq!(
        summary.declared_tool_calls[0].name,
        AiToolName::ProposePatch
    );
    assert_eq!(summary.declared_tool_calls[0].name_wire, "proposePatch");
    assert_eq!(summary.declared_tool_calls[0].arguments_digest, "digest-1");
    assert_eq!(
        budget.consumed(),
        (summary.stream_bytes, summary.events_emitted, 1)
    );
    assert_eq!(adapter.turns_remaining(), 0);
}

#[test]
fn structured_output_rides_a_contract_conformant_event() {
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: Vec::new(),
        tool_call: None,
        structured_payload: Some("{\"answer\":42}".to_string()),
    }]);
    let mut budget = AiBudget::default_offline();
    let (events, summary) = collect_events(&adapter, &request(), &mut budget).unwrap();
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(kinds, ["structuredOutput", "done"]);
    assert_eq!(events[0].text_delta, "{\"answer\":42}");
    assert!(summary.completed);
}

#[test]
fn frame_detection_rejects_malformed_payloads_with_fixed_reasons() {
    let cases: Vec<(Vec<u8>, &'static str)> = vec![
        (b"not json".to_vec(), "frame is not valid JSON"),
        (b"\xff\xfe".to_vec(), "frame is not valid JSON"),
        (b"[1,2]".to_vec(), "frame is not a JSON object"),
        (b"{}".to_vec(), "missing type discriminator"),
        (
            b"{\"type\":\"wat\"}".to_vec(),
            "unknown frame type",
        ),
        (
            format!(
                "{{\"type\":\"text\",\"text\":\"{}\"}}",
                "a".repeat(1025)
            )
            .into_bytes(),
            "textDelta exceeds the 1024-byte limit",
        ),
        (
            format!(
                "{{\"type\":\"text\",\"text\":\"{}\"}}",
                "a".repeat(4200)
            )
            .into_bytes(),
            "frame exceeds the 4096-byte limit",
        ),
        (
            b"{\"type\":\"text\"}".to_vec(),
            "text frame missing text",
        ),
        (
            b"{\"type\":\"toolCall\",\"toolCallId\":\"tc\",\"name\":\"shell\",\"argumentsDigest\":\"d\"}"
                .to_vec(),
            "tool call name is not a known AI tool",
        ),
        (
            b"{\"type\":\"toolCall\",\"toolCallId\":\"\",\"name\":\"readSearch\",\"argumentsDigest\":\"d\"}"
                .to_vec(),
            "tool call id must be 1..=64 bytes",
        ),
        (
            b"{\"type\":\"toolCall\",\"toolCallId\":\"tc\",\"name\":\"readSearch\"}".to_vec(),
            "tool call frame missing argumentsDigest",
        ),
        (
            b"{\"type\":\"usage\",\"promptBytes\":9007199254740992,\"completionBytes\":1}".to_vec(),
            "usage counters exceed the JS-safe 53-bit range",
        ),
        (
            b"{\"type\":\"error\",\"code\":\"\"}".to_vec(),
            "provider error code must be 1..=64 bytes",
        ),
    ];
    for (raw, expected_reason) in cases {
        let error = parse_provider_frame(&raw).unwrap_err();
        assert_eq!(error.code(), "malformedFrame");
        assert_eq!(
            error.reason(),
            expected_reason,
            "{:?}",
            String::from_utf8_lossy(&raw)
        );
    }

    let usage = parse_provider_frame(
        b"{\"type\":\"usage\",\"promptBytes\":12,\"completionBytes\":34}".as_ref(),
    )
    .unwrap();
    assert_eq!(
        usage,
        ProviderFrame::Usage {
            prompt_bytes: 12,
            completion_bytes: 34,
        }
    );
    let event = frame_to_event(usage, "ais_1", 7);
    assert_eq!(event.kind, "usage");
    assert_eq!(event.detail, "promptBytes=12 completionBytes=34");
    assert_eq!(event.sequence, 7);
}

#[test]
fn budget_exhaustion_is_deterministic_per_dimension() {
    // streamBytes
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: vec!["aaaaa".to_string(), "bbbbb".to_string()],
        tool_call: None,
        structured_payload: None,
    }]);
    let mut budget = AiBudget::new(8, 100, 10, None);
    let error = collect_events(&adapter, &request(), &mut budget).unwrap_err();
    assert_eq!(error, AiProviderError::BudgetExhausted("streamBytes"));
    assert_eq!(error.reason(), "AI stream byte budget exhausted.");

    // toolCalls
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: Vec::new(),
        tool_call: Some(MockToolCallSpec {
            tool_call_id: "tc_1".to_string(),
            name: AiToolName::ReadSearch,
            arguments_digest: "d".to_string(),
            arguments: String::new(),
        }),
        structured_payload: None,
    }]);
    let mut budget = AiBudget::new(1024, 100, 0, None);
    let error = collect_events(&adapter, &request(), &mut budget).unwrap_err();
    assert_eq!(error, AiProviderError::BudgetExhausted("toolCalls"));

    // events (two chunks admitted, the terminating done trips the cap)
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: vec!["a".to_string(), "b".to_string()],
        tool_call: None,
        structured_payload: None,
    }]);
    let mut budget = AiBudget::new(1024, 2, 10, None);
    let error = collect_events(&adapter, &request(), &mut budget).unwrap_err();
    assert_eq!(error, AiProviderError::BudgetExhausted("events"));
    assert_eq!(error.reason(), "AI stream event budget exhausted.");
}

#[test]
fn cancellation_stops_before_and_mid_stream() {
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: vec!["a".to_string(), "b".to_string()],
        tool_call: None,
        structured_payload: None,
    }]);
    let request = request();

    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut budget = AiBudget::default_offline();
    let mut sink = |_event: AiStreamEvent| {};
    let result = adapter.stream(&request, &mut budget, &cancel, &mut sink);
    assert_eq!(result.unwrap_err(), AiProviderError::Cancelled);
    // The cancel check precedes the cursor bump, so an aborted stream does
    // not consume a scripted turn.
    assert_eq!(adapter.turns_remaining(), 1);

    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sink_cancel = Arc::clone(&cancel);
    let mut seen = 0u32;
    let mut sink = move |event: AiStreamEvent| {
        seen += 1;
        let _ = event;
        if seen == 1 {
            sink_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    };
    let mut budget = AiBudget::default_offline();
    let result = adapter.stream(&request, &mut budget, &cancel, &mut sink);
    assert_eq!(result.unwrap_err(), AiProviderError::Cancelled);
}

#[test]
fn deadline_exceeded_is_detected_at_the_first_admission() {
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: vec!["a".to_string()],
        tool_call: None,
        structured_payload: None,
    }]);
    let mut budget = AiBudget::new(1024, 100, 10, Some(Instant::now() - Duration::from_secs(1)));
    let error = collect_events(&adapter, &request(), &mut budget).unwrap_err();
    assert_eq!(error, AiProviderError::DeadlineExceeded);
    assert_eq!(error.code(), "deadlineExceeded");
}

#[test]
fn script_exhaustion_is_deterministic_and_never_replays() {
    let adapter = MockProviderAdapter::new(vec![MockTurn {
        text_chunks: vec!["only".to_string()],
        tool_call: None,
        structured_payload: None,
    }]);
    let mut budget = AiBudget::default_offline();
    let (first, summary) = collect_events(&adapter, &request(), &mut budget).unwrap();
    assert_eq!(first.len(), 2);
    assert!(summary.completed);
    let error = collect_events(&adapter, &request(), &mut budget).unwrap_err();
    assert_eq!(error, AiProviderError::ScriptExhausted);
    assert_eq!(error.code(), "scriptExhausted");
    assert_eq!(error.reason(), "Mock AI script has no further turns.");
}

#[test]
fn completion_requests_are_bounded_at_construction() {
    assert_eq!(
        AiCompletionRequest::new("", AiMode::Ask, "p", None)
            .unwrap_err()
            .reason(),
        "sessionId must be 1..=64 bytes"
    );
    assert_eq!(
        AiCompletionRequest::new("a".repeat(65), AiMode::Ask, "p", None)
            .unwrap_err()
            .reason(),
        "sessionId must be 1..=64 bytes"
    );
    assert_eq!(
        AiCompletionRequest::new("ais_1", AiMode::Ask, "x".repeat(16385), None)
            .unwrap_err()
            .reason(),
        "prompt exceeds the 16384-byte limit"
    );
    assert_eq!(
        AiCompletionRequest::new("ais_1", AiMode::Ask, "p", Some(String::new()))
            .unwrap_err()
            .reason(),
        "contextPackId must be 1..=64 bytes"
    );
    let request =
        AiCompletionRequest::new("ais_1", AiMode::Agent, "prompt", Some("ctx_1".to_string()))
            .unwrap();
    assert_eq!(request.mode, AiMode::Agent);
    assert_eq!(request.context_pack_id.as_deref(), Some("ctx_1"));
}
