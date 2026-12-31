use super::*;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::ai::{AiMode, AiToolName, ConsentDecision};
use macrovix_security::secrets::SecretValue;
use macrovix_workbench::{ProjectService, revision_token_from_bytes, sha256_hex};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const KEY: &str = "vaulted-key-000001";
const SOURCE: &str = "Sub A()\n    x = 1\nEnd Sub\n";
const TRUSTED: Gates = Gates {
    trust: WorkspaceTrust::Trusted,
    build_open: false,
};
const RESTRICTED: Gates = Gates {
    trust: WorkspaceTrust::Restricted,
    build_open: false,
};

struct Workspace(PathBuf);
impl Workspace {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mvx-session-{tag}-{nanos}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.bas"), SOURCE).unwrap();
        std::fs::write(root.join(".env"), "x = secretfile\n").unwrap();
        Self(root)
    }
    fn read(&self) -> String {
        std::fs::read_to_string(self.0.join("a.bas")).unwrap()
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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

fn says(text: &str) -> MockTurn {
    MockTurn {
        text_chunks: vec![text.into()],
        ..MockTurn::default()
    }
}

fn redactor() -> Redactor {
    Redactor::new(vec![SecretValue::new(KEY).unwrap()])
}

fn start(workspace: &Workspace, script: Vec<MockTurn>) -> AiSession {
    AiSession::start(
        "ais-1",
        AiMode::Agent,
        "go",
        &["a.bas".to_string()],
        None,
        Box::new(MockProviderAdapter::new(script)),
        redactor(),
        redactor(),
        ProjectService::new(workspace.0.clone()),
        workspace.0.join("no-metadata"),
    )
    .unwrap()
}

fn consent(session: &mut AiSession, gates: Gates) -> Step {
    let digest = session.preview().unwrap().digest().to_string();
    session
        .decide_context(&digest, ConsentDecision::Approved, gates)
        .unwrap()
        .unwrap()
}

fn allow(session: &mut AiSession, id: &str, gates: Gates) -> Step {
    session.decide_tool(id, ConsentDecision::Approved).unwrap();
    session.resume(gates, SystemTime::now()).unwrap()
}

fn patch() -> String {
    format!(
        r#"{{"targetPath":"a.bas","baseRevisionToken":"{}","summary":"x",
        "hunks":[{{"startLine":2,"lineCount":1,"replacement":"    x = 2"}}]}}"#,
        revision_token_from_bytes(SOURCE.as_bytes())
    )
}

#[test]
fn nothing_streams_before_consent_and_rejection_ends_the_session() {
    let workspace = Workspace::new("consent");
    let mut session = start(&workspace, vec![says("hello")]);
    assert_eq!(session.preview().unwrap().entries().len(), 1);
    assert_eq!(
        session.decide_context("stale", ConsentDecision::Approved, TRUSTED),
        Err(SessionError::WrongStep)
    );
    assert!(
        session.preview().is_some(),
        "a stale click keeps the preview"
    );
    let digest = session.preview().unwrap().digest().to_string();
    let step = session.decide_context(&digest, ConsentDecision::Rejected, TRUSTED);
    assert_eq!(step, Ok(None));
    assert!(session.is_closed());
    assert_eq!(
        session.decide_context(&digest, ConsentDecision::Approved, TRUSTED),
        Err(SessionError::WrongStep)
    );
}

#[test]
fn search_then_patch_is_approved_reviewed_and_applied() {
    let workspace = Workspace::new("apply");
    let script = vec![
        call("t1", AiToolName::ReadSearch, r#"{"query":"x ="}"#),
        call("t2", AiToolName::ProposePatch, &patch()),
        says("done"),
    ];
    let mut session = start(&workspace, script);
    let Step::Tool { call, arguments } = consent(&mut session, TRUSTED) else {
        panic!("expected a tool step");
    };
    assert_eq!(call.name, "readSearch");
    assert!(arguments.contains("x ="));
    assert_eq!(
        session.decide_tool("t9", ConsentDecision::Approved),
        Err(SessionError::WrongStep)
    );
    let Step::Tool { call, .. } = allow(&mut session, "t1", TRUSTED) else {
        panic!("expected the second tool");
    };
    let Step::Diff(review) = allow(&mut session, &call.tool_call_id, TRUSTED) else {
        panic!("expected a proposal");
    };
    assert_eq!(workspace.read(), SOURCE);
    let id = review.proposal.proposal_id.clone();
    let now = SystemTime::now();
    session
        .decide_proposal(&id, &review.digest, ConsentDecision::Approved, now)
        .unwrap();
    assert_eq!(
        session.apply(&id, WorkspaceTrust::Restricted, now),
        Err(SessionError::Proposal(ProposalError::Untrusted))
    );
    assert_eq!(workspace.read(), SOURCE);
    assert!(matches!(
        session.apply(&id, WorkspaceTrust::Trusted, now),
        Ok(Step::Done(_))
    ));
    assert!(workspace.read().contains("x = 2"));
    assert!(session.is_closed());
    let statuses: Vec<_> = session
        .new_tool_records()
        .into_iter()
        .map(|r| r.status)
        .collect();
    assert_eq!(statuses.len(), 8, "{statuses:?}");
    assert_eq!(session.new_proposal_records().len(), 3);
    assert!(session.new_tool_records().is_empty());
}

/// Registered project roots are canonical, which the path check once refused.
#[test]
fn a_canonical_project_root_is_readable() {
    let workspace = Workspace::new("canonical");
    let session = AiSession::start(
        "ais-3",
        AiMode::Ask,
        "go",
        &["a.bas".to_string()],
        None,
        Box::new(MockProviderAdapter::new(Vec::new())),
        redactor(),
        redactor(),
        ProjectService::new(workspace.0.canonicalize().unwrap()),
        workspace.0.clone(),
    )
    .unwrap();
    assert_eq!(session.preview().unwrap().entries().len(), 1);
}

#[test]
fn an_untrusted_workspace_gets_no_tools() {
    let workspace = Workspace::new("untrusted");
    let script = vec![call("t1", AiToolName::ProposePatch, &patch())];
    let mut session = start(&workspace, script);
    let Step::Done(text) = consent(&mut session, RESTRICTED) else {
        panic!("expected the run to stop");
    };
    assert!(text.contains("denied"));
    assert_eq!(workspace.read(), SOURCE);
}

#[test]
fn denial_bad_arguments_and_unavailable_tools_stop_the_run() {
    let workspace = Workspace::new("denied");
    let mut session = start(
        &workspace,
        vec![call("t1", AiToolName::ReadSearch, r#"{"query":"x"}"#)],
    );
    consent(&mut session, TRUSTED);
    session
        .decide_tool("t1", ConsentDecision::Rejected)
        .unwrap();
    let step = session.resume(TRUSTED, SystemTime::now()).unwrap();
    assert!(matches!(step, Step::Done(text) if text.contains("denied")));

    for (name, arguments) in [
        (AiToolName::ReadSearch, r#"{"query":"x","path":"C:/"}"#),
        (AiToolName::ValidateBuild, ""),
    ] {
        let mut session = start(&workspace, vec![call("t1", name, arguments)]);
        let step = consent(&mut session, TRUSTED);
        // validateBuild is refused by the closed gate before it is offered.
        let step = match step {
            Step::Tool { .. } => allow(&mut session, "t1", TRUSTED),
            other => other,
        };
        assert!(matches!(step, Step::Done(text) if text.starts_with("Stopped")));
    }
}

#[test]
fn search_skips_credential_and_hidden_files_and_secrets_stop_at_start() {
    let workspace = Workspace::new("search");
    let script = vec![
        call("t1", AiToolName::ReadSearch, r#"{"query":"secretfile"}"#),
        says("done"),
    ];
    let mut session = start(&workspace, script);
    consent(&mut session, TRUSTED);
    allow(&mut session, "t1", TRUSTED);
    assert!(session.runner.outcomes[0].result.is_empty());

    let refused = AiSession::start(
        "ais-2",
        AiMode::Ask,
        KEY,
        &[],
        None,
        Box::new(MockProviderAdapter::new(Vec::new())),
        redactor(),
        redactor(),
        ProjectService::new(workspace.0.clone()),
        workspace.0.clone(),
    );
    assert!(matches!(
        refused.map(|_| ()),
        Err(SessionError::Provider(AiProviderError::SecretInRequest))
    ));
}
