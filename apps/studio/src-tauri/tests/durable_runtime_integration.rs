#![cfg(windows)]

use macrovix_database::Store;
use macrovix_database::execution::{
    NewRuntimeConsent, RecoveryWitnessToken, RuntimeConsentConsumeRequest,
    VerifiedProcessTermination, now_unix_ms, redact_db_log,
};
use macrovix_database::sqlx;
use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, EXPECTED_DOTNET_SHA256, EXPECTED_NODE_EXE,
    EXPECTED_NODE_SHA256, RetainedProcessHandle, sha256_hex_file,
};
use macrovix_execution_manager::runtime_consent::StagedArtifact;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "macrovix_durable_rt_{tag}_{}_{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

async fn setup_store_with_grant(db_path: &Path) -> (Store, i64) {
    let store = Store::open(db_path).await.unwrap();
    store
        .register_workspace("ws_rt", &PathBuf::from(r"D:\tmp\ws_rt"))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc)
         VALUES ('proj_rt', 'ws_rt', 'RT Proj', 'D:\\tmp\\ws_rt\\macrovix.json', '2026-12-03T00:00:00Z')",
    )
    .execute(store.pool_handle())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
         VALUES ('op@local', 'ws_rt', 'execute_runtime', ?)",
    )
    .bind(now_unix_ms() + 600_000)
    .execute(store.pool_handle())
    .await
    .unwrap();
    let grant_id: i64 = sqlx::query_scalar(
        "SELECT id FROM authorization_grants WHERE actor = 'op@local' AND workspace_id = 'ws_rt' AND scope = 'execute_runtime'",
    )
    .fetch_one(store.pool_handle())
    .await
    .unwrap();
    (store, grant_id)
}

#[tokio::test]
async fn durable_dotnet_and_nodejs_success_failure_timeout_and_abrupt_recovery() {
    let dir = temp_dir("integration");
    let staging = dir.join("staging");
    let db_path = dir.join("runtime.sqlite");
    let (store, grant_id) = setup_store_with_grant(&db_path).await;

    let root = repo_root();
    let dotnet_exe = PathBuf::from(EXPECTED_DOTNET_EXE);
    let dotnet_dll = root.join(
        r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.dll",
    );
    let dotnet_rc = root.join(
        r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.runtimeconfig.json",
    );
    let dotnet_deps = root.join(
        r"native\src\MacroVix.SyntheticWorker\bin\Debug\net10.0\MacroVix.SyntheticWorker.deps.json",
    );
    let node_exe = PathBuf::from(EXPECTED_NODE_EXE);
    let node_script = root.join(r"tools\workers\synthetic-node-worker.mjs");

    // 1. .NET success with dependency manifest locking (runtimeconfig.json + deps.json)
    let dotnet_sha = sha256_hex_file(&dotnet_dll).unwrap();
    let staged_dotnet = StagedArtifact::stage_verified_with_dependencies(
        &dotnet_dll,
        &[dotnet_rc.as_path(), dotnet_deps.as_path()],
        &staging,
        "c-dotnet-ok",
        &dotnet_sha,
    )
    .unwrap();

    let now = now_unix_ms();
    store
        .issue_runtime_consent(NewRuntimeConsent {
            consent_id: "c-dotnet-ok",
            actor: "op@local",
            workspace_id: "ws_rt",
            project_id: "proj_rt",
            grant_id,
            runtime: "dotnet",
            executable_sha256: EXPECTED_DOTNET_SHA256,
            artifact_sha256: &staged_dotnet.sha256,
            dependency_manifest_sha256: &staged_dotnet.dependency_manifest_sha256,
            artifact_path: &dotnet_dll.to_string_lossy(),
            canonical_arguments: "identify+execute",
            context_id: "ctx-dotnet-ok",
            issued_at: now - 100,
            expires_at: now + 60_000,
        })
        .await
        .unwrap();

    store
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: "exec-dotnet-ok",
            consent_id: "c-dotnet-ok",
            actor: "op@local",
            workspace_id: "ws_rt",
            project_id: "proj_rt",
            runtime: "dotnet",
            executable_sha256: EXPECTED_DOTNET_SHA256,
            artifact_sha256: &staged_dotnet.sha256,
            dependency_manifest_sha256: &staged_dotnet.dependency_manifest_sha256,
            artifact_path: &dotnet_dll.to_string_lossy(),
            canonical_arguments: "identify+execute",
            context_id: "ctx-dotnet-ok",
            staged_artifact_sha256: &staged_dotnet.sha256,
            session_id: "sess-1",
            generation: 1,
            now_epoch_ms: now,
        })
        .await
        .unwrap();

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
    .unwrap();
    w_dotnet
        .send_line(r#"{"protocolVersion":"1.0","requestId":"r1","executionId":"exec-dotnet-ok","generation":1,"op":"execute","action":"ok"}"#)
        .unwrap();
    let reply = w_dotnet.read_json_line().unwrap();
    assert_eq!(reply["ok"], serde_json::json!(true));
    let term = w_dotnet.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert_eq!(term.remaining_active_processes, 0);
    assert!(term.quiescence_proven);
    drop(staged_dotnet);

    let redacted = redact_db_log("ok token=supersecret");
    assert!(!redacted.contains("supersecret"));
    sqlx::query(
        "UPDATE execution_runs SET lifecycle = 'completed', rpc_outcome = 'SUCCEEDED', updated_at = ? WHERE execution_id = 'exec-dotnet-ok'",
    )
    .bind(now_unix_ms())
    .execute(store.pool_handle())
    .await
    .unwrap();

    // 2. Node.js failure + timeout/descendant termination -> UNKNOWN -> verified witness recovery
    let node_sha = sha256_hex_file(&node_script).unwrap();
    let staged_node =
        StagedArtifact::stage_verified(&node_script, &staging, "c-node-unk", &node_sha).unwrap();

    let now2 = now_unix_ms();
    store
        .issue_runtime_consent(NewRuntimeConsent {
            consent_id: "c-node-unk",
            actor: "op@local",
            workspace_id: "ws_rt",
            project_id: "proj_rt",
            grant_id,
            runtime: "nodejs",
            executable_sha256: EXPECTED_NODE_SHA256,
            artifact_sha256: &staged_node.sha256,
            dependency_manifest_sha256: &staged_node.dependency_manifest_sha256,
            artifact_path: &node_script.to_string_lossy(),
            canonical_arguments: "spawn_descendant_then_kill",
            context_id: "ctx-node-unk",
            issued_at: now2 - 100,
            expires_at: now2 + 60_000,
        })
        .await
        .unwrap();

    store
        .consume_consent_and_persist_dispatch_intent(RuntimeConsentConsumeRequest {
            execution_id: "exec-node-unk",
            consent_id: "c-node-unk",
            actor: "op@local",
            workspace_id: "ws_rt",
            project_id: "proj_rt",
            runtime: "nodejs",
            executable_sha256: EXPECTED_NODE_SHA256,
            artifact_sha256: &staged_node.sha256,
            dependency_manifest_sha256: &staged_node.dependency_manifest_sha256,
            artifact_path: &node_script.to_string_lossy(),
            canonical_arguments: "spawn_descendant_then_kill",
            context_id: "ctx-node-unk",
            staged_artifact_sha256: &staged_node.sha256,
            session_id: "sess-2",
            generation: 1,
            now_epoch_ms: now2,
        })
        .await
        .unwrap();

    // Also test abrupt owner helper termination + RetainedProcessHandle + UNKNOWN reconciliation
    let helper_exe = root.join(r"target\debug\worker_owner_helper.exe");
    if helper_exe.exists() {
        let mut child = Command::new(&helper_exe)
            .arg("nodejs")
            .arg(EXPECTED_NODE_EXE)
            .arg(EXPECTED_NODE_SHA256)
            .arg(&staged_node.staged_path)
            .arg(&dir)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pids_line = {
            use std::io::BufRead;
            let mut reader = std::io::BufReader::new(child.stdout.take().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            line
        };
        let parts: Vec<&str> = pids_line.split_whitespace().collect();
        let wpid: u32 = parts[0].parse().unwrap();
        let dpid: u32 = parts[1].parse().unwrap();
        let h_w = RetainedProcessHandle::retain(wpid).unwrap();
        let h_d = RetainedProcessHandle::retain(dpid).unwrap();
        let _ = child.kill();
        let _ = child.wait();
        let w_exit = h_w.wait_signalled(Duration::from_secs(5)).unwrap();
        let d_exit = h_d.wait_signalled(Duration::from_secs(5)).unwrap();

        sqlx::query(
            "UPDATE execution_runs SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1, updated_at = ? WHERE execution_id = 'exec-node-unk'",
        )
        .bind(now_unix_ms())
        .execute(store.pool_handle())
        .await
        .unwrap();

        let term =
            VerifiedProcessTermination::from_signalled_exits(wpid, 1, w_exit, dpid, 1, d_exit)
                .unwrap();
        let witness = RecoveryWitnessToken::from_backend_witness(
            "exec-node-unk",
            "job_object_abrupt_kill",
            &term,
        )
        .unwrap();
        store
            .record_verified_recovery_resolution("ws_rt", "op@local", &witness, now_unix_ms())
            .await
            .unwrap();
        assert!(
            store
                .unresolved_recovery_runs("ws_rt")
                .await
                .unwrap()
                .is_empty()
        );
    } else {
        // Still exercise contained Node.js failure + timeout termination directly from staged path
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
        .unwrap();
        w_node
            .send_line(r#"{"protocolVersion":"1.0","requestId":"r2","executionId":"exec-node-unk","generation":1,"op":"fail"}"#)
            .unwrap();
        let reply = w_node.read_json_line().unwrap();
        assert_eq!(reply["ok"], serde_json::json!(false));
        w_node
            .send_line(r#"{"protocolVersion":"1.0","requestId":"r3","executionId":"exec-node-unk","generation":1,"op":"spawnDescendant"}"#)
            .unwrap();
        let spawn_reply = w_node.read_json_line().unwrap();
        assert_eq!(spawn_reply["ok"], serde_json::json!(true));
        let term = w_node.terminate_and_prove_quiescence(1, Duration::from_secs(3));
        assert_eq!(term.remaining_active_processes, 0);
        assert!(term.quiescence_proven);
    }

    drop(staged_node);
    store.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}
