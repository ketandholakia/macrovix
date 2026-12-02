use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, EXPECTED_NODE_EXE,
    EXPECTED_NODE_SHA256, sha256_hex_file,
};
use macrovix_execution_manager::runtime_consent::{
    ArtifactBoundConsent, ArtifactConsentRegistry, ConsentDispatchRequest, ConsentError,
    ExternalRuntimeKind,
};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("macrovix-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

#[test]
fn artifact_bound_consent_enforces_bindings_expiry_revocation_tamper_replay_and_recovery() {
    let dir = temp_dir("consent");
    let artifact = dir.join("synthetic-worker.mjs");
    std::fs::write(&artifact, b"// v1\n").expect("write v1");
    let sha_v1 = sha256_hex_file(&artifact).expect("sha v1");

    let mut reg = ArtifactConsentRegistry::new();
    let consent = ArtifactBoundConsent {
        consent_id: "consent-1".to_string(),
        actor: "operator@local".to_string(),
        workspace_id: "ws-1".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        artifact_path: artifact.clone(),
        approved_artifact_sha256: sha_v1.clone(),
        arguments_summary: "--mode=identify".to_string(),
        context_id: "ctx-1".to_string(),
        issued_at_epoch_ms: 1_000,
        expires_at_epoch_ms: 2_000,
        revoked: false,
        consumed: false,
    };
    reg.register(consent.clone()).expect("register");

    let base_req = ConsentDispatchRequest {
        execution_id: "exec-1".to_string(),
        consent_id: "consent-1".to_string(),
        actor: "operator@local".to_string(),
        workspace_id: "ws-1".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        artifact_path: artifact.clone(),
        arguments_summary: "--mode=identify".to_string(),
        context_id: "ctx-1".to_string(),
        now_epoch_ms: 1_500,
    };

    // Actor mismatch
    let mut bad = base_req.clone();
    bad.actor = "other@local".to_string();
    assert_eq!(
        reg.authorize_and_consume(&bad),
        Err(ConsentError::ActorMismatch)
    );

    // Workspace mismatch
    let mut bad = base_req.clone();
    bad.workspace_id = "ws-2".to_string();
    assert_eq!(
        reg.authorize_and_consume(&bad),
        Err(ConsentError::WorkspaceMismatch)
    );

    // Runtime mismatch
    let mut bad = base_req.clone();
    bad.runtime = ExternalRuntimeKind::DotNet;
    assert_eq!(
        reg.authorize_and_consume(&bad),
        Err(ConsentError::RuntimeMismatch)
    );

    // Argument mismatch
    let mut bad = base_req.clone();
    bad.arguments_summary = "--mode=tampered".to_string();
    assert_eq!(
        reg.authorize_and_consume(&bad),
        Err(ConsentError::ArgumentsMismatch)
    );

    // Context mismatch
    let mut bad = base_req.clone();
    bad.context_id = "ctx-other".to_string();
    assert_eq!(
        reg.authorize_and_consume(&bad),
        Err(ConsentError::ContextMismatch)
    );

    // Expiry refusal
    let mut bad = base_req.clone();
    bad.now_epoch_ms = 2_000;
    assert_eq!(
        reg.authorize_and_consume(&bad),
        Err(ConsentError::ConsentExpired)
    );

    // Artifact modified between approval and dispatch
    std::fs::write(&artifact, b"// v2-modified\n").expect("write v2");
    assert_eq!(
        reg.authorize_and_consume(&base_req),
        Err(ConsentError::ArtifactDigestChanged)
    );

    // Restore v1, consume once, then refuse duplicate consumption & replay
    std::fs::write(&artifact, b"// v1\n").expect("restore v1");
    assert_eq!(reg.authorize_and_consume(&base_req), Ok(sha_v1));
    assert_eq!(
        reg.authorize_and_consume(&base_req),
        Err(ConsentError::DuplicateExecutionId)
    );

    let mut replay_new_exec = base_req.clone();
    replay_new_exec.execution_id = "exec-2".to_string();
    assert_eq!(
        reg.authorize_and_consume(&replay_new_exec),
        Err(ConsentError::ConsentAlreadyConsumed)
    );

    // Revocation + recovery block
    let mut c2 = consent;
    c2.consent_id = "consent-2".to_string();
    reg.register(c2).expect("register c2");
    assert!(reg.revoke("consent-2"));
    let mut req2 = base_req.clone();
    req2.execution_id = "exec-3".to_string();
    req2.consent_id = "consent-2".to_string();
    assert_eq!(
        reg.authorize_and_consume(&req2),
        Err(ConsentError::ConsentRevoked)
    );

    reg.set_recovery_blocked(true);
    assert_eq!(
        reg.authorize_and_consume(&req2),
        Err(ConsentError::RecoveryBlocked)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn synthetic_dotnet_and_nodejs_workers_require_matching_artifact_consent() {
    let root = repo_root();
    let dotnet_exe = PathBuf::from(EXPECTED_DOTNET_EXE);
    let dotnet_dll = root.join(
        r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.dll",
    );
    let node_exe = PathBuf::from(EXPECTED_NODE_EXE);
    let node_script = root.join(r"tools\workers\synthetic-node-worker.mjs");

    let dotnet_sha = sha256_hex_file(&dotnet_dll).expect("dotnet dll sha");
    let node_sha = sha256_hex_file(&node_script).expect("node script sha");

    let mut reg = ArtifactConsentRegistry::new();
    reg.register(ArtifactBoundConsent {
        consent_id: "c-dotnet".to_string(),
        actor: "operator@local".to_string(),
        workspace_id: "ws-synth".to_string(),
        runtime: ExternalRuntimeKind::DotNet,
        artifact_path: dotnet_dll.clone(),
        approved_artifact_sha256: dotnet_sha.clone(),
        arguments_summary: "identify".to_string(),
        context_id: "ctx-dotnet".to_string(),
        issued_at_epoch_ms: 100,
        expires_at_epoch_ms: 10_000,
        revoked: false,
        consumed: false,
    })
    .expect("reg dotnet");
    reg.register(ArtifactBoundConsent {
        consent_id: "c-node".to_string(),
        actor: "operator@local".to_string(),
        workspace_id: "ws-synth".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        artifact_path: node_script.clone(),
        approved_artifact_sha256: node_sha.clone(),
        arguments_summary: "identify".to_string(),
        context_id: "ctx-node".to_string(),
        issued_at_epoch_ms: 100,
        expires_at_epoch_ms: 10_000,
        revoked: false,
        consumed: false,
    })
    .expect("reg node");

    let approved_dotnet_sha = reg
        .authorize_and_consume(&ConsentDispatchRequest {
            execution_id: "exec-dotnet-1".to_string(),
            consent_id: "c-dotnet".to_string(),
            actor: "operator@local".to_string(),
            workspace_id: "ws-synth".to_string(),
            runtime: ExternalRuntimeKind::DotNet,
            artifact_path: dotnet_dll.clone(),
            arguments_summary: "identify".to_string(),
            context_id: "ctx-dotnet".to_string(),
            now_epoch_ms: 500,
        })
        .expect("authorize dotnet");
    assert_eq!(approved_dotnet_sha, dotnet_sha);

    let dir = temp_dir("consent-workers");
    let dotnet_cmd = format!("\"{}\" \"{}\"", dotnet_exe.display(), dotnet_dll.display());
    let mut w_dotnet = ContainedWorker::spawn_verified(
        &dotnet_exe,
        EXPECTED_DOTNET_SHA256,
        &dotnet_dll,
        Some(&approved_dotnet_sha),
        &dotnet_cmd,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn synthetic dotnet");
    w_dotnet
        .send_line(r#"{"protocolVersion":"1.0","requestId":"r1","executionId":"exec-dotnet-1","generation":1,"op":"identify"}"#)
        .expect("send identify");
    let reply = w_dotnet.read_json_line().expect("read identify");
    assert_eq!(reply["ok"], serde_json::json!(true));
    let term = w_dotnet.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert_eq!(term.remaining_active_processes, 0);
    assert!(term.quiescence_proven);

    let approved_node_sha = reg
        .authorize_and_consume(&ConsentDispatchRequest {
            execution_id: "exec-node-1".to_string(),
            consent_id: "c-node".to_string(),
            actor: "operator@local".to_string(),
            workspace_id: "ws-synth".to_string(),
            runtime: ExternalRuntimeKind::NodeJs,
            artifact_path: node_script.clone(),
            arguments_summary: "identify".to_string(),
            context_id: "ctx-node".to_string(),
            now_epoch_ms: 500,
        })
        .expect("authorize node");
    assert_eq!(approved_node_sha, node_sha);

    let node_cmd = format!("\"{}\" \"{}\"", node_exe.display(), node_script.display());
    let mut w_node = ContainedWorker::spawn_verified(
        &node_exe,
        EXPECTED_NODE_SHA256,
        &node_script,
        Some(&approved_node_sha),
        &node_cmd,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn synthetic node");
    w_node
        .send_line(r#"{"protocolVersion":"1.0","requestId":"r2","executionId":"exec-node-1","generation":1,"op":"identify"}"#)
        .expect("send identify");
    let reply = w_node.read_json_line().expect("read identify");
    assert_eq!(reply["ok"], serde_json::json!(true));
    let term = w_node.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert_eq!(term.remaining_active_processes, 0);
    assert!(term.quiescence_proven);

    let _ = std::fs::remove_dir_all(&dir);
}
