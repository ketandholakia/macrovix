use super::*;
use macrovix_ai_core::{AiSession, ContextBuilder, Redactor, Sensitivity, Step, ToolExchange};
use macrovix_protocol::ai::{AiMode, ConsentDecision};
use macrovix_workbench::{ProjectService, revision_token_from_bytes};
use std::io::Write;
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::SystemTime;

const LONG: Duration = Duration::from_secs(20);

/// One canned reply per connection, in order. Returns each request body.
fn serve(replies: Vec<String>) -> (String, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let (sender, receiver) = channel();
    thread::spawn(move || {
        for reply in replies {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let lower = line.to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            sender.send(String::from_utf8(body).unwrap()).unwrap();
            let _ = reader.into_inner().write_all(reply.as_bytes());
        }
    });
    (endpoint, receiver)
}

fn ok(events: &[Value]) -> String {
    let mut reply =
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"
            .to_string();
    for event in events {
        reply.push_str(&format!("data: {event}\n\n"));
    }
    reply
}

fn done(events: &[Value]) -> String {
    ok(events) + "data: [DONE]\n\n"
}

fn says(text: &str) -> Value {
    json!({ "choices": [{ "delta": { "content": text } }] })
}

fn calls(name: &str, arguments: &str) -> Value {
    json!({ "choices": [{ "delta": { "tool_calls": [
        { "index": 0, "id": "0", "function": { "name": name, "arguments": arguments } }
    ] } }] })
}

fn request(mode: AiMode) -> AiCompletionRequest {
    AiCompletionRequest::new("ais-1", mode, "explain", None).unwrap()
}

fn run(
    endpoint: &str,
    timeout: Duration,
    cancel: &AtomicBool,
    request: &AiCompletionRequest,
) -> (Result<AiStreamSummary, AiProviderError>, String) {
    let adapter = LoopbackAdapter::new(endpoint, "test-model", timeout).unwrap();
    let mut text = String::new();
    let result = adapter.stream(
        request,
        &mut AiBudget::default_offline(),
        cancel,
        &mut |event| text.push_str(&event.text_delta),
    );
    (result, text)
}

fn fails(reply: String) -> AiProviderError {
    let (endpoint, _bodies) = serve(vec![reply]);
    run(
        &endpoint,
        LONG,
        &AtomicBool::new(false),
        &request(AiMode::Agent),
    )
    .0
    .unwrap_err()
}

#[test]
fn only_literal_loopback_endpoints_are_accepted() {
    for good in ["http://127.0.0.1:11434/v1", "http://[::1]:1234"] {
        assert!(LoopbackAdapter::new(good, "m", LONG).is_ok(), "{good}");
    }
    for bad in [
        "http://localhost:11434/v1",
        "http://127.0.0.2:11434",
        "http://10.0.0.5:11434",
        "http://[::2]:80",
        "http://example.com:80",
        "https://127.0.0.1:11434",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://user@127.0.0.1:80",
        "http://127.0.0.1:80/v1?key=x",
        "http://127.0.0.1:80/../x",
    ] {
        assert!(LoopbackAdapter::new(bad, "m", LONG).is_err(), "{bad}");
    }
    assert!(LoopbackAdapter::new("http://127.0.0.1:80", "", LONG).is_err());
}

#[test]
fn streams_text_and_sends_only_what_was_approved() {
    let long = "é".repeat(900);
    let (endpoint, bodies) = serve(vec![done(&[says("Hello "), says(&long)])]);
    let redactor = Redactor::new(Vec::new());
    let mut builder = ContextBuilder::new("ais-1", "ctx-1", &redactor).unwrap();
    let root = std::env::temp_dir().join(format!("mvx-transport-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.bas"), "Sub Approved()\nEnd Sub\n").unwrap();
    builder
        .add_project_file(&root, "a.bas", Sensitivity::Refuse)
        .unwrap();
    let mut ask = request(AiMode::Ask);
    let preview = builder.preview();
    let digest = preview.digest().to_string();
    ask.context = preview
        .decide(ConsentDecision::Approved, &digest)
        .unwrap()
        .entries()
        .to_vec();
    ask.tool_exchanges.push(ToolExchange {
        tool_call_id: "call-1".into(),
        name_wire: "readSearch".into(),
        arguments: "{}".into(),
        result: "a.bas:1: Sub".into(),
    });
    let (result, text) = run(&endpoint, LONG, &AtomicBool::new(false), &ask);
    let _ = std::fs::remove_dir_all(&root);
    assert!(result.unwrap().completed);
    assert_eq!(text, format!("Hello {long}"));

    let body: Value = serde_json::from_str(&bodies.recv().unwrap()).unwrap();
    assert_eq!(body["model"], "test-model");
    assert!(body.get("tools").is_none(), "Ask mode offers no tools");
    let messages = body["messages"].as_array().unwrap();
    assert!(
        messages[1]["content"]
            .as_str()
            .unwrap()
            .contains("Sub Approved()")
    );
    assert_eq!(messages[2]["tool_calls"][0]["id"], "call-1");
    assert_eq!(messages[3]["content"], "a.bas:1: Sub");
}

#[test]
fn offers_only_the_tools_the_mode_allows() {
    let names = |mode| -> Vec<String> {
        tools(&request(mode))
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(names(AiMode::Ask).is_empty());
    assert_eq!(names(AiMode::Plan).len(), 3);
    assert!(names(AiMode::Edit).contains(&"proposePatch".to_string()));
    assert!(
        !names(AiMode::Agent)
            .iter()
            .any(|n| n == "runMacro" || n == "terminal")
    );
}

#[test]
fn assembles_a_tool_call_sent_in_pieces() {
    let (endpoint, _bodies) = serve(vec![done(&[
        calls("readSearch", r#"{"query":"#),
        json!({ "choices": [{ "delta": { "tool_calls": [
            { "index": 0, "function": { "arguments": r#""x"}"# } }
        ] }, "finish_reason": "tool_calls" }] }),
    ])]);
    let (result, _) = run(
        &endpoint,
        LONG,
        &AtomicBool::new(false),
        &request(AiMode::Agent),
    );
    let call = result.unwrap().declared_tool_calls.remove(0);
    assert_eq!(call.tool_call_id, "call-1");
    assert_eq!(call.arguments, r#"{"query":"x"}"#);
    assert_eq!(call.arguments_digest, sha256_hex(call.arguments.as_bytes()));
}

#[test]
fn bad_replies_are_refused() {
    use AiProviderError as Error;
    // The redirect target is another local listener, which must stay unused.
    let elsewhere = TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nlocation: http://{}/\r\ncontent-length: 0\r\n\r\n",
        elsewhere.local_addr().unwrap()
    );
    assert!(matches!(fails(redirect), Error::Transport(_)));
    assert!(elsewhere.accept().is_err(), "the redirect was followed");
    let refused = "HTTP/1.1 500 Oops\r\ncontent-length: 0\r\n\r\n";
    assert!(matches!(fails(refused.into()), Error::Transport(_)));
    // No end marker: a half-received tool call is never declared.
    assert!(matches!(
        fails(ok(&[calls("readSearch", "{}")])),
        Error::Transport(_)
    ));
    assert!(matches!(
        fails(done(&[json!({ "error": "x" })])),
        Error::Transport(_)
    ));
    assert!(matches!(
        fails(ok(&[]) + "data: not json\n\n"),
        Error::MalformedFrame(_)
    ));
    assert!(matches!(
        fails(ok(&[]) + "<html>\n"),
        Error::MalformedFrame(_)
    ));
    assert!(matches!(
        fails(done(&[calls("deleteEverything", "{}")])),
        Error::MalformedFrame(_)
    ));
    assert!(matches!(
        fails(done(&[calls("readSearch", &"x".repeat(3000))])),
        Error::MalformedFrame(_)
    ));
    assert_eq!(
        fails(ok(&[]) + &"x".repeat(70_000)),
        Error::BudgetExhausted("streamBytes")
    );
}

#[test]
fn a_silent_server_can_be_cancelled_and_times_out() {
    // Accepts the connection and never answers.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    let (result, _) = run(&endpoint, LONG, &cancel, &request(AiMode::Ask));
    assert_eq!(result.unwrap_err(), AiProviderError::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));

    let (result, _) = run(
        &endpoint,
        Duration::from_millis(300),
        &AtomicBool::new(false),
        &request(AiMode::Ask),
    );
    assert_eq!(result.unwrap_err(), AiProviderError::DeadlineExceeded);
}

/// The adapter behind the real session: policy and approvals still apply.
#[test]
fn a_session_runs_over_the_transport_and_refuses_a_forbidden_tool() {
    let root = std::env::temp_dir().join(format!("mvx-transport-run-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.bas"), "Sub needle()\nEnd Sub\n").unwrap();
    let (endpoint, bodies) = serve(vec![
        done(&[calls("readSearch", r#"{"query":"needle"}"#)]),
        done(&[calls("runMacro", "{}")]),
    ]);
    let gates = Gates {
        trust: WorkspaceTrust::Trusted,
        build_open: false,
    };
    let mut session = AiSession::start(
        "ais-1",
        AiMode::Agent,
        "find it",
        &[],
        None,
        Box::new(LoopbackAdapter::new(&endpoint, "m", LONG).unwrap()),
        Redactor::new(Vec::new()),
        Redactor::new(Vec::new()),
        ProjectService::new(root.clone()),
        root.join("no-metadata"),
    )
    .unwrap();
    let digest = session.preview().unwrap().digest().to_string();
    let step = session
        .decide_context(&digest, ConsentDecision::Approved, gates)
        .unwrap();
    let Some(Step::Tool { call, .. }) = step else {
        panic!("expected a tool approval")
    };
    session
        .decide_tool(&call.tool_call_id, ConsentDecision::Approved)
        .unwrap();
    let end = session.resume(gates, SystemTime::now()).unwrap();
    assert_eq!(end, Step::Done("Stopped: a tool call was denied.".into()));
    bodies.recv().unwrap();
    assert!(bodies.recv().unwrap().contains("a.bas:1: Sub needle()"));
    let _ = std::fs::remove_dir_all(&root);
}

/// The token and line numbers the server is told are enough for a proposal
/// that reaches the file, through both operator gates.
#[test]
fn a_proposal_made_from_what_was_sent_can_be_applied() {
    let root = std::env::temp_dir().join(format!("mvx-transport-patch-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let source = "Sub A()\r\n    x = 1\r\nEnd Sub\r\n";
    std::fs::write(root.join("a.bas"), source).unwrap();
    std::fs::write(root.join("b.bas"), "password = \"hunter2hunter2\"\n").unwrap();
    let token = revision_token_from_bytes(source.as_bytes());
    let patch = json!({
        "targetPath": "a.bas",
        "baseRevisionToken": token,
        "summary": "Set x to 2",
        "hunks": [{ "startLine": 2, "lineCount": 1, "replacement": "    x = 2" }],
    });
    let (endpoint, bodies) = serve(vec![
        done(&[calls("proposePatch", &patch.to_string())]),
        done(&[says("Proposed.")]),
    ]);
    let gates = Gates {
        trust: WorkspaceTrust::Trusted,
        build_open: false,
    };
    let mut session = AiSession::start(
        "ais-1",
        AiMode::Edit,
        "set x to 2",
        &["a.bas".to_string(), "b.bas".to_string()],
        None,
        Box::new(LoopbackAdapter::new(&endpoint, "m", LONG).unwrap()),
        Redactor::new(Vec::new()),
        Redactor::new(Vec::new()),
        ProjectService::new(root.clone()),
        root.join("no-metadata"),
    )
    .unwrap();
    let digest = session.preview().unwrap().digest().to_string();
    let step = session
        .decide_context(&digest, ConsentDecision::Approved, gates)
        .unwrap();
    let Some(Step::Tool { call, .. }) = step else {
        panic!("expected a tool approval")
    };
    session
        .decide_tool(&call.tool_call_id, ConsentDecision::Approved)
        .unwrap();
    let Step::Diff(review) = session.resume(gates, SystemTime::now()).unwrap() else {
        panic!("expected a proposal")
    };

    let first: Value = serde_json::from_str(&bodies.recv().unwrap()).unwrap();
    let sent = first["messages"][1]["content"].as_str().unwrap();
    assert!(sent.contains(&format!("a.bas (projectFile, revision {token})")));
    assert!(sent.contains("2|     x = 1"));
    // A redacted file gets neither, and no hash of what was withheld.
    assert!(sent.contains("b.bas (projectFile) ---"));
    assert_eq!(sent.matches("mvxrev-").count(), 1);

    let id = review.proposal.proposal_id.clone();
    session
        .decide_proposal(
            &id,
            &review.digest,
            ConsentDecision::Approved,
            SystemTime::now(),
        )
        .unwrap();
    session.apply(&id, gates.trust, SystemTime::now()).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("a.bas")).unwrap(),
        source.replace("x = 1", "x = 2")
    );
    let _ = std::fs::remove_dir_all(&root);
}
