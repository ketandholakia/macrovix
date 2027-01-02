use super::*;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::ai::{AiMode, AiToolCall, AiToolName, ConsentDecision, check_ai_value};
use macrovix_security::secrets::SecretValue;
use macrovix_workbench::sha256_hex;
use std::sync::atomic::{AtomicBool, Ordering};

const KEY: &str = "vaulted-key-000001";
const OPEN: Gates = Gates {
    trust: WorkspaceTrust::Trusted,
    build_open: false,
};

/// Stands in for the services; no real tool runs in these tests.
struct FakeHost {
    gates: Vec<Gates>,
    decision: ConsentDecision,
    result: Result<String, ToolFailure>,
    asked: u32,
    executed: Vec<String>,
}

impl FakeHost {
    fn approving() -> Self {
        Self {
            gates: vec![OPEN],
            decision: ConsentDecision::Approved,
            result: Ok("found".into()),
            asked: 0,
            executed: Vec::new(),
        }
    }
}

impl ToolHost for FakeHost {
    fn gates(&mut self) -> Gates {
        if self.gates.len() > 1 {
            self.gates.remove(0)
        } else {
            self.gates[0]
        }
    }
    fn approve(&mut self, _call: &DeclaredToolCall) -> ConsentDecision {
        self.asked += 1;
        self.decision
    }
    fn execute(&mut self, call: &DeclaredToolCall) -> Result<String, ToolFailure> {
        self.executed.push(call.arguments.clone());
        self.result.clone()
    }
}

fn call(id: &str, name: AiToolName, arguments: &str) -> MockTurn {
    MockTurn {
        tool_call: Some(MockToolCallSpec {
            tool_call_id: id.into(),
            name,
            arguments_digest: sha256_hex(arguments.as_bytes()),
            arguments: arguments.into(),
        }),
        ..MockTurn::default()
    }
}

fn redactor() -> Redactor {
    Redactor::new(vec![SecretValue::new(KEY).unwrap()])
}

fn run_with(
    mode: AiMode,
    script: Vec<MockTurn>,
    host: &mut FakeHost,
    budget: &mut AiBudget,
    cancel: bool,
) -> (AgentRun, AuditLog) {
    let adapter = RedactingAdapter::new(MockProviderAdapter::new(script), redactor());
    let request = AiCompletionRequest::new("ais_1", mode, "go", None).unwrap();
    let mut audit = AuditLog::default();
    let cancel = AtomicBool::new(cancel);
    let run = run_agent_loop(
        &adapter,
        &redactor(),
        &request,
        budget,
        &cancel,
        host,
        &mut audit,
    );
    cancel.store(false, Ordering::Relaxed);
    for record in audit.records() {
        let value = serde_json::to_value::<&AiToolCall>(record).unwrap();
        check_ai_value("AiToolCall", &value).unwrap();
    }
    (run, audit)
}

fn run(mode: AiMode, script: Vec<MockTurn>, host: &mut FakeHost) -> (AgentRun, AuditLog) {
    run_with(mode, script, host, &mut AiBudget::default_offline(), false)
}

fn statuses(audit: &AuditLog) -> Vec<&str> {
    audit.records().iter().map(|r| r.status.as_str()).collect()
}

#[test]
fn policy_is_deny_by_default() {
    use AiMode::{Agent, Ask, Debug, Edit, Plan, Review};
    use AiToolName::*;
    let built = Gates {
        build_open: true,
        ..OPEN
    };
    let restricted = Gates {
        trust: WorkspaceTrust::Restricted,
        build_open: true,
    };
    for mode in [Ask, Plan, Edit, Agent, Debug, Review] {
        assert_eq!(decide(RunMacro, mode, built), Err(Refusal::Unsupported));
        assert_eq!(decide(Terminal, mode, built), Err(Refusal::Unsupported));
        for tool in [
            ReadSearch,
            ApiLookup,
            InspectSelection,
            ProposePatch,
            ValidateBuild,
        ] {
            assert_eq!(decide(tool, mode, restricted), Err(Refusal::Untrusted));
        }
        assert_eq!(decide(ReadSearch, mode, OPEN).is_ok(), mode != Ask);
        assert_eq!(
            decide(ProposePatch, mode, OPEN).is_ok(),
            matches!(mode, Edit | Agent)
        );
        assert_eq!(decide(ValidateBuild, mode, built).is_ok(), mode == Agent);
    }
    assert_eq!(
        decide(ValidateBuild, Agent, OPEN),
        Err(Refusal::BuildGateClosed)
    );
}

#[test]
fn an_approved_call_runs_once_and_is_audited() {
    let mut host = FakeHost::approving();
    host.result = Ok(format!("key is {KEY}"));
    let script = vec![
        call("t1", AiToolName::ReadSearch, "{\"q\":\"a\"}"),
        MockTurn::default(),
    ];
    let (run, audit) = run(AiMode::Agent, script, &mut host);
    assert_eq!(run.stop, StopReason::Finished);
    assert_eq!(host.executed, ["{\"q\":\"a\"}"]);
    assert_eq!(run.outcomes[0].result, "key is [REDACTED]");
    assert_eq!(
        statuses(&audit),
        ["pendingApproval", "approved", "executing", "completed"]
    );
}

#[test]
fn refused_rejected_and_revoked_calls_never_execute() {
    let mut host = FakeHost::approving();
    let script = vec![call("t1", AiToolName::Terminal, "rm")];
    let (outcome, audit) = run(AiMode::Agent, script, &mut host);
    assert_eq!(outcome.stop, StopReason::Denied);
    assert_eq!(statuses(&audit), ["refusedUnsupported"]);
    assert_eq!(
        host.asked, 0,
        "a refused tool is never offered for approval"
    );

    let script = || vec![call("t1", AiToolName::ReadSearch, "a")];
    host.decision = ConsentDecision::Rejected;
    let (outcome, audit) = run(AiMode::Agent, script(), &mut host);
    assert_eq!(outcome.stop, StopReason::Denied);
    assert_eq!(statuses(&audit), ["pendingApproval", "denied"]);

    let mut revoked = FakeHost::approving();
    revoked.gates = vec![
        OPEN,
        Gates {
            trust: WorkspaceTrust::Restricted,
            build_open: false,
        },
    ];
    let (outcome, audit) = run(AiMode::Agent, script(), &mut revoked);
    assert_eq!(outcome.stop, StopReason::Denied);
    assert_eq!(statuses(&audit), ["pendingApproval", "approved", "denied"]);
    assert!(host.executed.is_empty() && revoked.executed.is_empty());
}

#[test]
fn replayed_ids_and_scrubbed_arguments_are_denied() {
    let mut host = FakeHost::approving();
    let script = vec![
        call("t1", AiToolName::ReadSearch, "a"),
        call("t1", AiToolName::ReadSearch, "b"),
    ];
    let (outcome, _) = run(AiMode::Agent, script, &mut host);
    assert_eq!(outcome.stop, StopReason::Denied);
    assert_eq!(host.executed, ["a"]);

    let mut host = FakeHost::approving();
    let script = vec![call("t1", AiToolName::ReadSearch, KEY)];
    let (outcome, audit) = run(AiMode::Agent, script, &mut host);
    assert_eq!(outcome.stop, StopReason::Denied);
    assert!(host.executed.is_empty() && host.asked == 0);
    assert!(!audit.records()[0].detail.contains(KEY));
}

#[test]
fn the_loop_is_bounded_and_stops_on_failure_budget_and_cancel() {
    let many = |count: u32| {
        (0..count)
            .map(|i| call(&format!("t{i}"), AiToolName::ReadSearch, "a"))
            .collect::<Vec<_>>()
    };
    let mut host = FakeHost::approving();
    let (outcome, _) = run(AiMode::Agent, many(20), &mut host);
    assert_eq!(outcome.stop, StopReason::TurnLimit);
    assert_eq!(host.executed.len(), MAX_AGENT_TURNS as usize);

    let mut host = FakeHost::approving();
    host.result = Err(ToolFailure("index unavailable"));
    let (outcome, audit) = run(AiMode::Agent, many(3), &mut host);
    assert_eq!(outcome.stop, StopReason::ToolFailed("index unavailable"));
    assert_eq!(host.executed.len(), 1);
    assert_eq!(audit.records().last().unwrap().status, "failed");

    let mut budget = AiBudget::new(1024 * 1024, 100, 1, None);
    let mut host = FakeHost::approving();
    let (outcome, _) = run_with(AiMode::Agent, many(3), &mut host, &mut budget, false);
    assert_eq!(
        outcome.stop,
        StopReason::Provider(AiProviderError::BudgetExhausted("toolCalls"))
    );

    let mut host = FakeHost::approving();
    let mut budget = AiBudget::default_offline();
    let (outcome, _) = run_with(AiMode::Agent, many(3), &mut host, &mut budget, true);
    assert_eq!(outcome.stop, StopReason::Cancelled);
    assert!(host.executed.is_empty());
}

#[test]
fn frame_arguments_must_match_their_digest_and_bound() {
    let frame = |arguments: &str, digest: &str| {
        serde_json::json!({"type":"toolCall","toolCallId":"t","name":"readSearch",
            "argumentsDigest":digest,"arguments":arguments})
        .to_string()
    };
    assert!(parse_provider_frame(frame("a", &sha256_hex(b"a")).as_bytes()).is_ok());
    assert!(parse_provider_frame(frame("a", &sha256_hex(b"b")).as_bytes()).is_err());
    let long = "a".repeat(MAX_ARGUMENTS_BYTES + 1);
    let digest = sha256_hex(long.as_bytes());
    assert!(parse_provider_frame(frame(&long, &digest).as_bytes()).is_err());
}
