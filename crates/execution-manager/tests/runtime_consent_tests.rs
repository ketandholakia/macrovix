use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, EXPECTED_NODE_EXE,
    EXPECTED_NODE_SHA256, sha256_hex_file,
};
use macrovix_execution_manager::runtime_consent::{
    ArtifactBoundConsent, ArtifactConsentRegistry, ConsentDispatchRequest, ConsentError,
    ExternalRuntimeKind,
};
use std::fs::OpenOptions;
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
fn artifact_bound_consent_enforces_bindings_immutable_staging_and_replay() {
    let dir = temp_dir("consent");
    let staging = dir.join("staged");
    let artifact = dir.join("synthetic-worker.mjs");
    std::fs::write(&artifact, b"// v1\n").expect("write v1");
    let sha_v1 = sha256_hex_file(&artifact).expect("sha v1");

    let mut reg = ArtifactConsentRegistry::new();
    let consent = ArtifactBoundConsent {
        consent_id: "consent-1".to_string(),
        actor: "operator@local".to_string(),
        workspace_id: "ws-1".to_string(),
        project_id: "proj-1".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        executable_sha256: EXPECTED_NODE_SHA256.to_string(),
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
        project_id: "proj-1".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        executable_sha256: EXPECTED_NODE_SHA256.to_string(),
        artifact_path: artifact.clone(),
        arguments_summary: "--mode=identify".to_string(),
        context_id: "ctx-1".to_string(),
        now_epoch_ms: 1_500,
    };

    let mut bad = base_req.clone();
    bad.actor = "other@local".to_string();
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::ActorMismatch)
    );

    let mut bad = base_req.clone();
    bad.workspace_id = "ws-2".to_string();
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::WorkspaceMismatch)
    );

    let mut bad = base_req.clone();
    bad.project_id = "proj-2".to_string();
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::ProjectMismatch)
    );

    let mut bad = base_req.clone();
    bad.runtime = ExternalRuntimeKind::DotNet;
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::RuntimeMismatch)
    );

    let mut bad = base_req.clone();
    bad.executable_sha256 = "0".repeat(64);
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::ExecutableDigestMismatch)
    );

    let mut bad = base_req.clone();
    bad.arguments_summary = "--mode=tampered".to_string();
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::ArgumentsMismatch)
    );

    let mut bad = base_req.clone();
    bad.context_id = "ctx-other".to_string();
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::ContextMismatch)
    );

    let mut bad = base_req.clone();
    bad.now_epoch_ms = 2_000;
    assert_eq!(
        reg.authorize_consume_and_stage(&bad, &staging).err(),
        Some(ConsentError::ConsentExpired)
    );

    // Artifact modified between approval and dispatch
    std::fs::write(&artifact, b"// v2-modified\n").expect("write v2");
    assert_eq!(
        reg.authorize_consume_and_stage(&base_req, &staging).err(),
        Some(ConsentError::ArtifactDigestChanged)
    );

    // Restore v1, stage immutably, verify staged file cannot be opened for write while held
    std::fs::write(&artifact, b"// v1\n").expect("restore v1");
    let staged = reg
        .authorize_consume_and_stage(&base_req, &staging)
        .expect("stage v1");
    assert_eq!(staged.sha256, sha_v1);
    assert!(
        OpenOptions::new()
            .write(true)
            .open(&staged.staged_path)
            .is_err(),
        "staged artifact must reject concurrent write/substitution"
    );
    let renamed_parent = dir.join("staged_renamed");
    assert!(
        std::fs::rename(&staging, &renamed_parent).is_err(),
        "parent staging directory rename/substitution must be blocked while staged handle is held"
    );

    // Duplicate execution ID & replay refusal
    assert_eq!(
        reg.authorize_consume_and_stage(&base_req, &staging).err(),
        Some(ConsentError::DuplicateExecutionId)
    );
    let mut replay_new_exec = base_req.clone();
    replay_new_exec.execution_id = "exec-2".to_string();
    assert_eq!(
        reg.authorize_consume_and_stage(&replay_new_exec, &staging)
            .err(),
        Some(ConsentError::ConsentAlreadyConsumed)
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
        reg.authorize_consume_and_stage(&req2, &staging).err(),
        Some(ConsentError::ConsentRevoked)
    );

    reg.set_recovery_blocked(true);
    assert_eq!(
        reg.authorize_consume_and_stage(&req2, &staging).err(),
        Some(ConsentError::RecoveryBlocked)
    );

    drop(staged);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn synthetic_dotnet_and_nodejs_workers_run_from_immutable_staged_artifacts() {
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
        project_id: "proj-synth".to_string(),
        runtime: ExternalRuntimeKind::DotNet,
        executable_sha256: EXPECTED_DOTNET_SHA256.to_string(),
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
        project_id: "proj-synth".to_string(),
        runtime: ExternalRuntimeKind::NodeJs,
        executable_sha256: EXPECTED_NODE_SHA256.to_string(),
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

    let dir = temp_dir("consent-workers");
    let staging = dir.join("staged");

    // Note: .NET worker requires runtimeconfig.json beside DLL when launched via dotnet <dll>,
    // so we verify immutable staged hash + spawn from verified DLL path while staging lock is active.
    let staged_dotnet = reg
        .authorize_consume_and_stage(
            &ConsentDispatchRequest {
                execution_id: "exec-dotnet-1".to_string(),
                consent_id: "c-dotnet".to_string(),
                actor: "operator@local".to_string(),
                workspace_id: "ws-synth".to_string(),
                project_id: "proj-synth".to_string(),
                runtime: ExternalRuntimeKind::DotNet,
                executable_sha256: EXPECTED_DOTNET_SHA256.to_string(),
                artifact_path: dotnet_dll.clone(),
                arguments_summary: "identify".to_string(),
                context_id: "ctx-dotnet".to_string(),
                now_epoch_ms: 500,
            },
            &staging,
        )
        .expect("authorize dotnet");
    assert_eq!(staged_dotnet.sha256, dotnet_sha);

    let dotnet_cmd = format!("\"{}\" \"{}\"", dotnet_exe.display(), dotnet_dll.display());
    let mut w_dotnet = ContainedWorker::spawn_verified(
        &dotnet_exe,
        EXPECTED_DOTNET_SHA256,
        &dotnet_dll,
        Some(&staged_dotnet.sha256),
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

    // Node.js worker executes directly from the immutable staged artifact path!
    let staged_node = reg
        .authorize_consume_and_stage(
            &ConsentDispatchRequest {
                execution_id: "exec-node-1".to_string(),
                consent_id: "c-node".to_string(),
                actor: "operator@local".to_string(),
                workspace_id: "ws-synth".to_string(),
                project_id: "proj-synth".to_string(),
                runtime: ExternalRuntimeKind::NodeJs,
                executable_sha256: EXPECTED_NODE_SHA256.to_string(),
                artifact_path: node_script.clone(),
                arguments_summary: "identify".to_string(),
                context_id: "ctx-node".to_string(),
                now_epoch_ms: 500,
            },
            &staging,
        )
        .expect("authorize node");
    assert_eq!(staged_node.sha256, node_sha);

    let node_cmd = format!(
        "\"{}\" \"{}\"",
        node_exe.display(),
        staged_node.staged_path.display()
    );
    let mut w_node = ContainedWorker::spawn_verified(
        &node_exe,
        EXPECTED_NODE_SHA256,
        &staged_node.staged_path,
        Some(&staged_node.sha256),
        &node_cmd,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn synthetic node from staged path");
    w_node
        .send_line(r#"{"protocolVersion":"1.0","requestId":"r2","executionId":"exec-node-1","generation":1,"op":"identify"}"#)
        .expect("send identify");
    let reply = w_node.read_json_line().expect("read identify");
    assert_eq!(reply["ok"], serde_json::json!(true));
    let term = w_node.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert_eq!(term.remaining_active_processes, 0);
    assert!(term.quiescence_proven);

    drop(staged_dotnet);
    drop(staged_node);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn staged_artifact_locks_staging_dir_ancestors_and_runtime_executable() {
    use macrovix_execution_manager::runtime_consent::StagedArtifact;

    let dir = temp_dir("handle-locks");
    let parent = dir.join("parent");
    let staging = parent.join("staging");
    std::fs::create_dir_all(&staging).expect("create staging");

    let artifact_a = dir.join("worker_a.mjs");
    std::fs::write(&artifact_a, b"console.log('a');\n").expect("write a");
    let sha_a = sha256_hex_file(&artifact_a).expect("sha a");

    let artifact_b = dir.join("worker_b.mjs");
    std::fs::write(&artifact_b, b"console.log('b');\n").expect("write b");
    let sha_b = sha256_hex_file(&artifact_b).expect("sha b");

    let node_exe = PathBuf::from(EXPECTED_NODE_EXE);
    assert!(
        node_exe.exists(),
        "node.exe must exist for runtime lock test"
    );

    let staged_a = StagedArtifact::stage_verified_with_runtime_and_dependencies(
        &artifact_a,
        &[],
        Some(&node_exe),
        &staging,
        "c-lock-a",
        &sha_a,
    )
    .expect("stage a with runtime lock");

    // 1. Renaming staging_dir or its parent directory must fail while staged_a is alive.
    let staging_renamed = parent.join("staging-renamed");
    assert!(
        std::fs::rename(&staging, &staging_renamed).is_err(),
        "staging_dir must not be renameable while StagedArtifact holds directory handle"
    );
    let parent_renamed = dir.join("parent-renamed");
    assert!(
        std::fs::rename(&parent, &parent_renamed).is_err(),
        "parent dir must not be renameable while StagedArtifact holds ancestor directory handle"
    );

    // 2. Runtime executable cannot be opened for write while staged_a holds FILE_SHARE_READ.
    assert!(
        OpenOptions::new().write(true).open(&node_exe).is_err(),
        "runtime executable must not be openable for write while StagedArtifact holds FILE_SHARE_READ"
    );

    // 3. Sibling StagedArtifact in the same staging_dir still succeeds.
    let staged_b = StagedArtifact::stage_verified_with_runtime_and_dependencies(
        &artifact_b,
        &[],
        Some(&node_exe),
        &staging,
        "c-lock-b",
        &sha_b,
    )
    .expect("sibling stage in same staging_dir");

    drop(staged_a);
    drop(staged_b);

    // 4. After dropping both StagedArtifacts, staging_dir and parent can be renamed cleanly.
    std::fs::rename(&staging, &staging_renamed).expect("rename staging after drop");
    std::fs::rename(&parent, &parent_renamed).expect("rename parent after drop");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mjs_analyzer_handles_multiline_comments_strings_and_rejects_escapes_attrs_urls() {
    use macrovix_execution_manager::runtime_consent::extract_supported_mjs_specifiers;

    let ok_src = r#"
// import("should-be-ignored-in-comment");
/* require("ignored-in-block-comment"); */
const s = "require('ignored-in-string') // not a comment";
const t = `template ${1 + 2} /* not a comment */`;
import {
  alpha,
  beta
} from "./multi.mjs";
export {
  gamma
} from "./reexport.mjs";
import "node:fs";
"#;
    let specs = extract_supported_mjs_specifiers(ok_src).expect("valid multiline & comments");
    assert_eq!(
        specs,
        vec![
            "./multi.mjs".to_string(),
            "./reexport.mjs".to_string(),
            "node:fs".to_string()
        ]
    );

    // Rejected cases
    for bad in [
        r#"import x from "./dep\u002emjs";"#,
        r#"import cfg from "./cfg.json" with { type: "json" };"#,
        r#"import cfg from "./cfg.json" assert { type: "json" };"#,
        r#"import x from "file:///C:/evil.mjs";"#,
        r#"const m = await import("./dyn.mjs");"#,
        r#"const s = `a ${import("./tpl.mjs")}`;"#,
        r#"import { createRequire } from "node:module";"#,
    ] {
        assert!(
            extract_supported_mjs_specifiers(bad).is_err(),
            "expected rejection for: {bad}"
        );
    }
}
