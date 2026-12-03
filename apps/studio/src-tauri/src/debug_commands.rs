//! Stage F2 `netcoredbg`-only production external debugger commands
//! (`debug_external_start`, `debug_external_command`), gated by `Scope::DebugExternal`
//! and `NETCOREDBG_DEBUGGER_ENABLED` (`DEBUGPY_DEBUGGER_ENABLED` remains `false`).

use crate::{BROKER_ACTOR, Studio, WORKSPACE};
use macrovix_database::sqlx;
use macrovix_execution_manager::external_debugger::{
    DEBUGPY_DEBUGGER_ENABLED, EXPECTED_NETCOREDBG_SHA256, ExternalDebuggerService,
    NETCOREDBG_DEBUGGER_ENABLED,
};
use macrovix_execution_manager::external_worker::sha256_hex_file;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_security::Scope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

struct ActiveDebugSession {
    project_id: String,
    artifact_full: PathBuf,
    generation: u64,
    seq: i64,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    active_frame_ids: BTreeSet<i64>,
    active_var_refs: BTreeSet<i64>,
}

#[derive(Default)]
struct DebugManagerState {
    sessions: BTreeMap<String, ActiveDebugSession>,
    spawn_attempts: AtomicUsize,
}

static DEBUG_STATE: std::sync::LazyLock<Mutex<DebugManagerState>> =
    std::sync::LazyLock::new(|| Mutex::new(DebugManagerState::default()));

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalStartInput {
    pub project_id: String,
    pub session_id: String,
    pub adapter: String,
    pub artifact_path: String,
    pub operator_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalStartOutput {
    pub session_id: String,
    pub adapter: String,
    pub adapter_sha256: String,
    pub adapter_signed: bool,
    pub generation: u64,
    pub lifecycle: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalCommandInput {
    pub session_id: String,
    pub generation: u64,
    pub action: String,
    pub thread_id: Option<i64>,
    pub frame_id: Option<i64>,
    pub variables_reference: Option<i64>,
    pub source_path: Option<String>,
    pub lines: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugExternalCommandOutput {
    pub session_id: String,
    pub action: String,
    pub generation: u64,
    pub lifecycle: String,
    pub message: String,
    pub dap_body: Option<serde_json::Value>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn installed_netcoredbg_exe() -> Result<PathBuf, &'static str> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA unavailable.")?;
    Ok(
        PathBuf::from(local)
            .join(r"MacroVix\tools\netcoredbg-3.2.0-1092\netcoredbg\netcoredbg.exe"),
    )
}

async fn require_trusted_debug_grant(studio: &Studio) -> Result<i64, &'static str> {
    if !NETCOREDBG_DEBUGGER_ENABLED {
        return Err("External netcoredbg debugger is disabled.");
    }
    let known = studio
        .store
        .workspace_known(WORKSPACE)
        .await
        .map_err(|_| "Workspace state unavailable.")?;
    if !known {
        return Err("Workspace is not registered.");
    }
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace trust unavailable.")?;
    if trust != WorkspaceTrust::Trusted {
        return Err("Restricted workspaces cannot launch external debuggers.");
    }
    let Some((grant_id, _)) = studio
        .store
        .active_grant_with_id(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::DebugExternal,
            SystemTime::now(),
        )
        .await
        .map_err(|_| "Debug authorization unavailable.")?
    else {
        return Err("A live debug_external grant is required.");
    };
    Ok(grant_id)
}

#[tauri::command]
pub async fn debug_external_start(
    studio: tauri::State<'_, Studio>,
    request: DebugExternalStartInput,
) -> Result<DebugExternalStartOutput, &'static str> {
    if !request.operator_confirmed {
        return Err("Explicit debug confirmation is required.");
    }
    if request.adapter == "debugpy" && !DEBUGPY_DEBUGGER_ENABLED {
        return Err("Production debugpy is disabled pending internal transport authentication.");
    }
    if request.adapter != "netcoredbg" {
        return Err("Only qualified netcoredbg adapter is supported.");
    }
    let grant_id = require_trusted_debug_grant(&studio).await?;
    let project_root = {
        let services = studio.workbench_services.lock().await;
        let svc = services
            .get(&request.project_id)
            .ok_or("Project is not open.")?;
        svc.workspace_root().to_path_buf()
    };

    let artifact_full = project_root.join(request.artifact_path.replace('/', "\\"));
    if !artifact_full.is_file() {
        return Err("Target .NET assembly does not exist.");
    }
    let artifact_sha =
        sha256_hex_file(&artifact_full).map_err(|_| "Failed to hash target .NET assembly.")?;

    let exe_path = installed_netcoredbg_exe()?;
    let actual_exe_sha = sha256_hex_file(&exe_path).map_err(|_| "netcoredbg.exe unavailable.")?;
    if !actual_exe_sha.eq_ignore_ascii_case(EXPECTED_NETCOREDBG_SHA256) {
        return Err("netcoredbg.exe SHA-256 mismatch.");
    }

    let now = now_ms();
    sqlx::query(
        "INSERT INTO external_debug_sessions(session_id, actor, workspace_id, project_id, grant_id, adapter, adapter_sha256, artifact_path, artifact_sha256, source_revision, generation, lifecycle, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, 'netcoredbg', ?, ?, ?, ?, 1, 'starting', ?, ?)",
    )
    .bind(&request.session_id)
    .bind(BROKER_ACTOR)
    .bind(WORKSPACE)
    .bind(&request.project_id)
    .bind(grant_id)
    .bind(EXPECTED_NETCOREDBG_SHA256)
    .bind(&request.artifact_path)
    .bind(&artifact_sha)
    .bind(&artifact_sha)
    .bind(now)
    .bind(now)
    .execute(studio.store.pool_handle())
    .await
    .map_err(|_| "Could not persist debug launch intent (duplicate or invalid session).")?;

    let mut st = DEBUG_STATE.lock().await;
    st.spawn_attempts.fetch_add(1, Ordering::AcqRel);
    let mut child = Command::new(&exe_path)
        .args(["--interpreter=vscode"])
        .current_dir(&project_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Failed to spawn netcoredbg.exe.")?;
    let stdin = child.stdin.take().ok_or("Missing netcoredbg stdin.")?;
    let stdout = BufReader::new(child.stdout.take().ok_or("Missing netcoredbg stdout.")?);

    st.sessions.insert(
        request.session_id.clone(),
        ActiveDebugSession {
            project_id: request.project_id,
            artifact_full,
            generation: 1,
            seq: 1,
            child,
            stdin,
            stdout,
            active_frame_ids: BTreeSet::new(),
            active_var_refs: BTreeSet::new(),
        },
    );

    Ok(DebugExternalStartOutput {
        session_id: request.session_id,
        adapter: "netcoredbg".to_string(),
        adapter_sha256: EXPECTED_NETCOREDBG_SHA256.to_string(),
        adapter_signed: false,
        generation: 1,
        lifecycle: "starting".to_string(),
    })
}

#[tauri::command]
pub async fn debug_external_command(
    studio: tauri::State<'_, Studio>,
    request: DebugExternalCommandInput,
) -> Result<DebugExternalCommandOutput, &'static str> {
    ExternalDebuggerService::validate_dap_command_allowed(&request.action)?;
    let _grant_id = require_trusted_debug_grant(&studio).await?;

    let mut st = DEBUG_STATE.lock().await;
    let sess = st
        .sessions
        .get_mut(&request.session_id)
        .ok_or("Unknown or terminated debug session.")?;
    if sess.generation != request.generation {
        return Err("Stale debug session generation.");
    }
    if let Some(fid) = request.frame_id
        && !sess.active_frame_ids.contains(&fid)
    {
        return Err("Stale or unowned frameId.");
    }
    if let Some(vref) = request.variables_reference
        && !sess.active_var_refs.contains(&vref)
    {
        return Err("Stale or unowned variablesReference.");
    }
    let _ = &sess.project_id;

    let mut lifecycle = "running".to_string();
    let mut dap_body: Option<serde_json::Value> = None;

    if request.action == "terminate" || request.action == "disconnect" {
        let _ = send_dap_request(
            sess,
            &request.action,
            serde_json::json!({ "terminateDebuggee": true }),
        );
        let _ = sess.child.kill();
        let _ = sess.child.wait();
        let session_gen = sess.generation;
        st.sessions.remove(&request.session_id);
        sqlx::query(
            "UPDATE external_debug_sessions SET lifecycle = 'terminated', updated_at = ? WHERE session_id = ?",
        )
        .bind(now_ms())
        .bind(&request.session_id)
        .execute(studio.store.pool_handle())
        .await
        .map_err(|_| "Could not persist debug termination.")?;
        return Ok(DebugExternalCommandOutput {
            session_id: request.session_id,
            action: request.action,
            generation: session_gen,
            lifecycle: "terminated".to_string(),
            message: "netcoredbg session terminated.".to_string(),
            dap_body: None,
        });
    }

    let args = match request.action.as_str() {
        "initialize" => serde_json::json!({
            "adapterID": "coreclr",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path"
        }),
        "launch" => serde_json::json!({
            "program": sess.artifact_full.to_string_lossy(),
            "stopAtEntry": true
        }),
        "setBreakpoints" => {
            let sp = request.source_path.as_deref().unwrap_or("Program.cs");
            let bps: Vec<_> = request
                .lines
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|l| serde_json::json!({ "line": l }))
                .collect();
            serde_json::json!({ "source": { "path": sp }, "breakpoints": bps })
        }
        "configurationDone" => serde_json::json!({}),
        "continue" | "pause" | "next" | "stepIn" | "stepOut" | "stackTrace" => {
            serde_json::json!({ "threadId": request.thread_id.unwrap_or(1) })
        }
        "scopes" => serde_json::json!({ "frameId": request.frame_id.unwrap_or(0) }),
        "variables" => {
            serde_json::json!({ "variablesReference": request.variables_reference.unwrap_or(0) })
        }
        _ => serde_json::json!({}),
    };

    let resp = send_dap_request(sess, &request.action, args)?;
    if let Some(body) = resp.get("body") {
        if request.action == "stackTrace"
            && let Some(frames) = body.get("stackFrames").and_then(|v| v.as_array())
        {
            for f in frames {
                if let Some(id) = f.get("id").and_then(|x| x.as_i64()) {
                    sess.active_frame_ids.insert(id);
                }
            }
        }
        if request.action == "scopes"
            && let Some(scopes) = body.get("scopes").and_then(|v| v.as_array())
        {
            for s in scopes {
                if let Some(vr) = s.get("variablesReference").and_then(|x| x.as_i64())
                    && vr > 0
                {
                    sess.active_var_refs.insert(vr);
                }
            }
        }
        dap_body = Some(body.clone());
    }

    match request.action.as_str() {
        "continue" | "next" | "stepIn" | "stepOut" => {
            sess.generation += 1;
            sess.active_frame_ids.clear();
            sess.active_var_refs.clear();
        }
        "pause" | "setBreakpoints" | "stackTrace" | "scopes" | "variables" => {
            lifecycle = "paused".to_string();
        }
        _ => {}
    }

    Ok(DebugExternalCommandOutput {
        session_id: request.session_id,
        action: request.action,
        generation: sess.generation,
        lifecycle,
        message: "DAP command executed on netcoredbg.".to_string(),
        dap_body,
    })
}

fn send_dap_request(
    sess: &mut ActiveDebugSession,
    command: &str,
    arguments: serde_json::Value,
) -> Result<serde_json::Value, &'static str> {
    let seq = sess.seq;
    sess.seq += 1;
    let payload = serde_json::json!({
        "seq": seq,
        "type": "request",
        "command": command,
        "arguments": arguments
    })
    .to_string();
    let frame = format!("Content-Length: {}\r\n\r\n{}", payload.len(), payload);
    sess.stdin
        .write_all(frame.as_bytes())
        .and_then(|_| sess.stdin.flush())
        .map_err(|_| "Failed to write DAP request to netcoredbg.")?;

    loop {
        let mut content_len: Option<usize> = None;
        loop {
            let mut line = String::new();
            let n = sess
                .stdout
                .read_line(&mut line)
                .map_err(|_| "Failed to read DAP header from netcoredbg.")?;
            if n == 0 {
                return Err("netcoredbg closed stdout unexpectedly.");
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                content_len = rest.trim().parse::<usize>().ok();
            }
        }
        let len = content_len.ok_or("Missing Content-Length in DAP response.")?;
        ExternalDebuggerService::validate_frame_size(len)?;
        let mut buf = vec![0u8; len];
        sess.stdout
            .read_exact(&mut buf)
            .map_err(|_| "Failed to read DAP body from netcoredbg.")?;
        let msg: serde_json::Value =
            serde_json::from_slice(&buf).map_err(|_| "Malformed JSON in DAP response.")?;
        if msg.get("type").and_then(|t| t.as_str()) == Some("response")
            && msg.get("request_seq").and_then(|r| r.as_i64()) == Some(seq)
        {
            return Ok(msg);
        }
    }
}
