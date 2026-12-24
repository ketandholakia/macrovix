//! Test-only external Debug Adapter Protocol (DAP) feasibility qualification (Stage D).
//!
//! Qualifies stdio-based DAP adapters for:
//! - Python via `debugpy.adapter` (isolated venv)
//! - .NET via `netcoredbg --interpreter=vscode` (isolated tools dir)
//!
//! External debugger production activation, `evaluate`, Node `--inspect`,
//! and native VBA debugging remain DISABLED.

use macrovix_execution_manager::external_worker::{
    ContainedWorker, EXPECTED_DOTNET_EXE, sha256_hex_file,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_DAP_FRAME_BYTES: usize = 256 * 1024;
const EXPECTED_NETCOREDBG_EXE_SHA256: &str =
    "23FC802866A03C5AA02484937D61ECBCCF0CA731718D1840B0871F153340A823";

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "macrovix-dap-{label}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct DapStdioSession {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    seq: i64,
    session_id: String,
    active_frame_ids: std::collections::BTreeSet<i64>,
}

impl DapStdioSession {
    fn spawn(cmd: &mut Command, session_id: &str) -> Self {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn DAP adapter");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            seq: 1,
            session_id: session_id.to_string(),
            active_frame_ids: std::collections::BTreeSet::new(),
        }
    }

    fn send_request(&mut self, command: &str, args: serde_json::Value) -> i64 {
        let req_seq = self.seq;
        self.seq += 1;
        let msg = serde_json::json!({
            "seq": req_seq,
            "type": "request",
            "command": command,
            "arguments": args
        });
        let body = serde_json::to_string(&msg).unwrap();
        let header = format!("Content-Length: {}\r\n\r\n", body.len());
        self.stdin.write_all(header.as_bytes()).unwrap();
        self.stdin.write_all(body.as_bytes()).unwrap();
        self.stdin.flush().unwrap();
        req_seq
    }

    fn read_message(&mut self) -> Result<serde_json::Value, String> {
        let mut content_len: Option<usize> = None;
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| format!("read header: {e}"))?;
            if n == 0 {
                return Err("DAP adapter closed stdout (EOF).".into());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                content_len = Some(rest.trim().parse::<usize>().map_err(|e| e.to_string())?);
            }
        }
        let len = content_len.ok_or("Missing Content-Length header.")?;
        if len > MAX_DAP_FRAME_BYTES {
            return Err("DAP frame exceeded MAX_DAP_FRAME_BYTES.".into());
        }
        let mut buf = vec![0u8; len];
        self.stdout
            .read_exact(&mut buf)
            .map_err(|e| format!("read body: {e}"))?;
        serde_json::from_slice(&buf).map_err(|e| format!("invalid DAP JSON: {e}"))
    }

    fn wait_for_response(&mut self, req_seq: i64) -> Result<serde_json::Value, String> {
        for _ in 0..64 {
            let msg = self.read_message()?;
            if msg["type"] == "response" && msg["request_seq"] == req_seq {
                return Ok(msg);
            }
        }
        Err("Timed out waiting for DAP response.".into())
    }

    fn wait_for_event(&mut self, event_name: &str) -> Result<serde_json::Value, String> {
        for _ in 0..64 {
            let msg = self.read_message()?;
            if msg["type"] == "event" && msg["event"] == event_name {
                return Ok(msg);
            }
        }
        Err(format!("Timed out waiting for DAP event '{event_name}'."))
    }

    fn validate_frame_access(&self, session_id: &str, frame_id: i64) -> Result<(), &'static str> {
        if session_id != self.session_id {
            return Err("DAP session ownership mismatch.");
        }
        if !self.active_frame_ids.contains(&frame_id) {
            return Err("Stale or unknown DAP frame reference.");
        }
        Ok(())
    }

    fn terminate(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn qualifies_netcoredbg_stdio_dap_lifecycle_stepping_and_policy_guards() {
    let local_app_data = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA");
    let netcoredbg_exe = PathBuf::from(&local_app_data)
        .join(r"MacroVix\tools\netcoredbg-3.2.0-1092\netcoredbg\netcoredbg.exe");
    assert!(netcoredbg_exe.exists(), "netcoredbg.exe must be installed");
    assert_eq!(
        sha256_hex_file(&netcoredbg_exe).unwrap(),
        EXPECTED_NETCOREDBG_EXE_SHA256
    );

    let dir = temp_dir("netcoredbg");
    let src_dir = dir.join("app");
    std::fs::create_dir_all(&src_dir).unwrap();
    // Build a tiny debuggable C# console app with local symbols (`dotnet build`)
    let csproj = src_dir.join("DapApp.csproj");
    std::fs::write(
        &csproj,
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
</Project>"#,
    )
    .unwrap();
    std::fs::write(
        src_dir.join("Program.cs"),
        r#"using System;
int Helper(int x) {
    int y = x + 10;
    return y;
}
int a = 5;
int b = Helper(a);
Console.WriteLine(b);
"#,
    )
    .unwrap();

    let status = Command::new(EXPECTED_DOTNET_EXE)
        .env_remove("Platform")
        .args([
            "build",
            &csproj.to_string_lossy(),
            "-c",
            "Debug",
            "-m:1",
            "-p:Platform=AnyCPU",
            "-p:UseSharedCompilation=false",
        ])
        .current_dir(&src_dir)
        .status()
        .expect("build DapApp");
    assert!(status.success());
    let dll_path = src_dir.join(r"bin\Debug\net10.0\DapApp.dll");
    assert!(
        dll_path.is_file(),
        "DapApp.dll must exist at {}",
        dll_path.display()
    );
    let prog_cs = src_dir.join("Program.cs");

    let mut cmd = Command::new(&netcoredbg_exe);
    cmd.arg("--interpreter=vscode").current_dir(&src_dir);
    let mut dap = DapStdioSession::spawn(&mut cmd, "dap-dotnet-1");

    // 1. Initialize & capabilities
    let init_seq = dap.send_request(
        "initialize",
        serde_json::json!({
            "adapterID": "coreclr",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path"
        }),
    );
    let init_resp = dap.wait_for_response(init_seq).unwrap();
    assert_eq!(init_resp["success"], serde_json::json!(true));
    assert!(init_resp["body"].is_object());

    // 2. Launch + setBreakpoints + configurationDone + stopped
    let launch_seq = dap.send_request(
        "launch",
        serde_json::json!({
            "name": "DapApp",
            "type": "coreclr",
            "request": "launch",
            "program": EXPECTED_DOTNET_EXE,
            "args": [dll_path.to_string_lossy()],
            "cwd": src_dir.to_string_lossy(),
            "stopAtEntry": true
        }),
    );
    let _ = dap.wait_for_response(launch_seq).unwrap();

    let bp_seq = dap.send_request(
        "setBreakpoints",
        serde_json::json!({
            "source": { "path": prog_cs.to_string_lossy() },
            "breakpoints": [{ "line": 7 }]
        }),
    );
    let bp_resp = dap.wait_for_response(bp_seq).unwrap();
    assert_eq!(bp_resp["success"], serde_json::json!(true));

    let cfg_seq = dap.send_request("configurationDone", serde_json::json!({}));
    let _ = dap.wait_for_response(cfg_seq).unwrap();
    let stopped = dap.wait_for_event("stopped").unwrap();
    let thread_id = stopped["body"]["threadId"].as_i64().unwrap_or(1);

    // 3. Continue to breakpoint at line 7, then stepIn / next / stepOut
    let cont_seq = dap.send_request("continue", serde_json::json!({ "threadId": thread_id }));
    let _ = dap.wait_for_response(cont_seq).unwrap();
    let stopped_bp = dap.wait_for_event("stopped").unwrap();
    let tid = stopped_bp["body"]["threadId"].as_i64().unwrap_or(thread_id);

    let st_seq = dap.send_request("stackTrace", serde_json::json!({ "threadId": tid }));
    let st_resp = dap.wait_for_response(st_seq).unwrap();
    let frames = st_resp["body"]["stackFrames"].as_array().unwrap();
    assert!(!frames.is_empty());
    let frame_id = frames[0]["id"].as_i64().unwrap();
    dap.active_frame_ids.insert(frame_id);

    // Session ownership & stale reference checks
    assert!(
        dap.validate_frame_access("wrong-session", frame_id)
            .is_err()
    );
    assert!(dap.validate_frame_access("dap-dotnet-1", 999_999).is_err());
    assert!(dap.validate_frame_access("dap-dotnet-1", frame_id).is_ok());

    let sc_seq = dap.send_request("scopes", serde_json::json!({ "frameId": frame_id }));
    let sc_resp = dap.wait_for_response(sc_seq).unwrap();
    let scopes = sc_resp["body"]["scopes"].as_array().unwrap();
    assert!(!scopes.is_empty());
    let var_ref = scopes[0]["variablesReference"].as_i64().unwrap();
    let var_seq = dap.send_request(
        "variables",
        serde_json::json!({ "variablesReference": var_ref }),
    );
    let var_resp = dap.wait_for_response(var_seq).unwrap();
    assert_eq!(var_resp["success"], serde_json::json!(true));

    // Step in -> next -> stepOut
    let si_seq = dap.send_request("stepIn", serde_json::json!({ "threadId": tid }));
    let _ = dap.wait_for_response(si_seq).unwrap();
    let _ = dap.wait_for_event("stopped").unwrap();
    let next_seq = dap.send_request("next", serde_json::json!({ "threadId": tid }));
    let _ = dap.wait_for_response(next_seq).unwrap();
    let _ = dap.wait_for_event("stopped").unwrap();
    let so_seq = dap.send_request("stepOut", serde_json::json!({ "threadId": tid }));
    let _ = dap.wait_for_response(so_seq).unwrap();
    let _ = dap.wait_for_event("stopped").unwrap();

    // Disconnect / terminate
    let disc_seq = dap.send_request(
        "disconnect",
        serde_json::json!({ "terminateDebuggee": true }),
    );
    let _ = dap.wait_for_response(disc_seq);
    dap.terminate();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn qualifies_debugpy_stdio_dap_and_job_object_adapter_crash_handling() {
    let local_app_data = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA");
    let venv_py =
        PathBuf::from(&local_app_data).join(r"MacroVix\tools\debugpy-venv\Scripts\python.exe");
    assert!(venv_py.exists(), "debugpy venv python.exe must exist");

    let dir = temp_dir("debugpy");
    let script = dir.join("app.py");
    std::fs::write(
        &script,
        "def helper(x):\n    y = x + 10\n    return y\na = 5\nb = helper(a)\nprint(b)\n",
    )
    .unwrap();

    // 1. Verify debugpy.adapter initializes over stdio & handles abrupt crash cleanly
    let mut cmd = Command::new(&venv_py);
    cmd.args(["-m", "debugpy.adapter"]).current_dir(&dir);
    let mut dap = DapStdioSession::spawn(&mut cmd, "dap-py-1");

    let init_seq = dap.send_request(
        "initialize",
        serde_json::json!({
            "adapterID": "debugpy",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path"
        }),
    );
    let init_resp = dap.wait_for_response(init_seq).unwrap();
    assert_eq!(init_resp["success"], serde_json::json!(true));
    assert_eq!(
        init_resp["body"]["supportsConfigurationDoneRequest"],
        serde_json::json!(true)
    );

    // Simulate adapter crash -> draining any already-buffered event reaches EOF cleanly
    let _ = dap.child.kill();
    let _ = dap.child.wait();
    let mut saw_eof = false;
    for _ in 0..16 {
        if dap.read_message().is_err() {
            saw_eof = true;
            break;
        }
    }
    assert!(saw_eof, "killed debugpy adapter must reach EOF");

    // 2. Verify Job Object containment kills debugpy adapter tree cleanly
    let exe_sha = sha256_hex_file(&venv_py).unwrap();
    let cmd_line = format!("\"{}\" -m debugpy.adapter", venv_py.display());
    let contained = ContainedWorker::spawn_verified(
        &venv_py,
        &exe_sha,
        &script,
        None,
        &cmd_line,
        &dir,
        8,
        256 * 1024 * 1024,
    )
    .expect("spawn contained debugpy adapter");
    let term = contained.terminate_and_prove_quiescence(1, Duration::from_secs(3));
    assert!(term.quiescence_proven);
    assert_eq!(term.remaining_active_processes, 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn qualifies_debugpy_full_dap_lifecycle_stepping_variables_and_cleanup() {
    let local_app_data = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA");
    let venv_py =
        PathBuf::from(&local_app_data).join(r"MacroVix\tools\debugpy-venv\Scripts\python.exe");
    assert!(venv_py.exists(), "debugpy venv python.exe must exist");

    let dir = temp_dir("debugpy-full");
    let script = dir.join("app.py");
    std::fs::write(
        &script,
        "def helper(x):\n    y = x + 10\n    return y\na = 5\nb = helper(a)\nprint(b)\n",
    )
    .unwrap();

    let mut cmd = Command::new(&venv_py);
    cmd.args(["-m", "debugpy.adapter"]).current_dir(&dir);
    let mut dap = DapStdioSession::spawn(&mut cmd, "dap-py-full");

    // 1. Initialize
    let init_seq = dap.send_request(
        "initialize",
        serde_json::json!({
            "adapterID": "debugpy",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path"
        }),
    );
    let init_resp = dap.wait_for_response(init_seq).unwrap();
    assert_eq!(init_resp["success"], serde_json::json!(true));

    // 2. Launch (Wait: debugpy.adapter sends 'initialized' event after 'launch' starts!)
    let launch_seq = dap.send_request(
        "launch",
        serde_json::json!({
            "name": "PyDapApp",
            "type": "python",
            "request": "launch",
            "program": script.to_string_lossy(),
            "cwd": dir.to_string_lossy(),
            "console": "internalConsole",
            "stopOnEntry": true,
            "justMyCode": true
        }),
    );
    let _ = dap.wait_for_event("initialized").unwrap();

    // 3. setBreakpoints (line 5: b = helper(a)) + configurationDone
    let bp_seq = dap.send_request(
        "setBreakpoints",
        serde_json::json!({
            "source": { "path": script.to_string_lossy() },
            "breakpoints": [{ "line": 5 }]
        }),
    );
    let bp_resp = dap.wait_for_response(bp_seq).unwrap();
    assert_eq!(bp_resp["success"], serde_json::json!(true));

    let cfg_seq = dap.send_request("configurationDone", serde_json::json!({}));
    let _ = dap.wait_for_response(cfg_seq).unwrap();
    let _ = dap.wait_for_response(launch_seq).unwrap();

    // 4. Stopped at entry -> continue to breakpoint line 5
    let stopped_entry = dap.wait_for_event("stopped").unwrap();
    let tid = stopped_entry["body"]["threadId"].as_i64().unwrap_or(1);
    let cont_seq = dap.send_request("continue", serde_json::json!({ "threadId": tid }));
    let _ = dap.wait_for_response(cont_seq).unwrap();

    let stopped_bp = dap.wait_for_event("stopped").unwrap();
    let tid = stopped_bp["body"]["threadId"].as_i64().unwrap_or(tid);

    // 5. stackTrace -> scopes -> variables -> stale reference checks
    let st_seq = dap.send_request("stackTrace", serde_json::json!({ "threadId": tid }));
    let st_resp = dap.wait_for_response(st_seq).unwrap();
    let frames = st_resp["body"]["stackFrames"].as_array().unwrap();
    assert!(!frames.is_empty());
    let frame_id = frames[0]["id"].as_i64().unwrap();
    dap.active_frame_ids.insert(frame_id);

    assert!(
        dap.validate_frame_access("wrong-session", frame_id)
            .is_err()
    );
    assert!(dap.validate_frame_access("dap-py-full", 999_999).is_err());
    assert!(dap.validate_frame_access("dap-py-full", frame_id).is_ok());

    let sc_seq = dap.send_request("scopes", serde_json::json!({ "frameId": frame_id }));
    let sc_resp = dap.wait_for_response(sc_seq).unwrap();
    let scopes = sc_resp["body"]["scopes"].as_array().unwrap();
    assert!(!scopes.is_empty());
    let var_ref = scopes[0]["variablesReference"].as_i64().unwrap();
    let var_seq = dap.send_request(
        "variables",
        serde_json::json!({ "variablesReference": var_ref }),
    );
    let var_resp = dap.wait_for_response(var_seq).unwrap();
    assert_eq!(var_resp["success"], serde_json::json!(true));

    // 6. stepIn -> next -> stepOut
    let si_seq = dap.send_request("stepIn", serde_json::json!({ "threadId": tid }));
    let _ = dap.wait_for_response(si_seq).unwrap();
    let _ = dap.wait_for_event("stopped").unwrap();
    let next_seq = dap.send_request("next", serde_json::json!({ "threadId": tid }));
    let _ = dap.wait_for_response(next_seq).unwrap();
    let _ = dap.wait_for_event("stopped").unwrap();
    let so_seq = dap.send_request("stepOut", serde_json::json!({ "threadId": tid }));
    let _ = dap.wait_for_response(so_seq).unwrap();
    let _ = dap.wait_for_event("stopped").unwrap();

    // 7. Terminate & Disconnect
    let term_seq = dap.send_request("terminate", serde_json::json!({}));
    let _ = dap.wait_for_response(term_seq);
    let disc_seq = dap.send_request(
        "disconnect",
        serde_json::json!({ "terminateDebuggee": true }),
    );
    let _ = dap.wait_for_response(disc_seq);
    dap.terminate();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn external_debugger_remains_inactive_and_resists_cross_session_hijack() {
    use macrovix_execution_manager::external_debugger::NETCOREDBG_DEBUGGER_ENABLED;
    use macrovix_execution_manager::runtime_consent::EXTERNAL_DEBUGGER_ENABLED;
    const {
        assert!(!EXTERNAL_DEBUGGER_ENABLED);
        assert!(!NETCOREDBG_DEBUGGER_ENABLED);
    }

    let local_app_data = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA");
    let venv_py =
        PathBuf::from(&local_app_data).join(r"MacroVix\tools\debugpy-venv\Scripts\python.exe");
    assert!(venv_py.exists());

    let dir = temp_dir("debugpy-sec");
    let mut cmd = Command::new(&venv_py);
    cmd.args(["-m", "debugpy.adapter"]).current_dir(&dir);
    let mut dap = DapStdioSession::spawn(&mut cmd, "owner-session-1");
    let init_seq = dap.send_request(
        "initialize",
        serde_json::json!({
            "adapterID": "debugpy",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path"
        }),
    );
    assert!(dap.wait_for_response(init_seq).is_ok());

    dap.active_frame_ids.insert(42);
    assert!(dap.validate_frame_access("attacker-session", 42).is_err());
    assert!(dap.validate_frame_access("owner-session-1", 43).is_err());
    assert!(dap.validate_frame_access("owner-session-1", 42).is_ok());

    dap.terminate();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage_f_external_debugger_policy_bounds_and_debugpy_loopback_security() {
    use macrovix_execution_manager::external_debugger::{
        EXPECTED_DEBUGPY_VENV_PY_SHA256, EXPECTED_NETCOREDBG_SHA256, ExternalDebuggerService,
        MAX_DAP_MESSAGE_BYTES,
    };

    assert!(!ExternalDebuggerService::is_production_enabled());
    let debugger_enabled =
        macrovix_execution_manager::external_debugger::NETCOREDBG_DEBUGGER_ENABLED;
    assert!(!std::hint::black_box(debugger_enabled));
    assert_eq!(EXPECTED_NETCOREDBG_SHA256.len(), 64);
    assert_eq!(EXPECTED_DEBUGPY_VENV_PY_SHA256.len(), 64);

    // Allowed vs refused DAP commands
    for allowed in [
        "initialize",
        "launch",
        "setBreakpoints",
        "continue",
        "pause",
        "next",
        "stepIn",
        "stepOut",
        "stackTrace",
        "scopes",
        "variables",
        "terminate",
        "disconnect",
    ] {
        assert!(ExternalDebuggerService::validate_dap_command_allowed(allowed).is_ok());
    }
    for refused in ["evaluate", "setVariable", "attach", "customEval"] {
        assert!(ExternalDebuggerService::validate_dap_command_allowed(refused).is_err());
    }

    // Bounded DAP frame sizes
    assert!(ExternalDebuggerService::validate_frame_size(0).is_err());
    assert!(ExternalDebuggerService::validate_frame_size(MAX_DAP_MESSAGE_BYTES + 1).is_err());
    assert!(ExternalDebuggerService::validate_frame_size(1024).is_ok());

    // Session & generation ownership
    let mut refs = std::collections::BTreeSet::new();
    refs.insert(101);
    assert!(
        ExternalDebuggerService::validate_session_ownership("s1", "s2", 1, 1, &refs, 101).is_err()
    );
    assert!(
        ExternalDebuggerService::validate_session_ownership("s1", "s1", 1, 2, &refs, 101).is_err()
    );
    assert!(
        ExternalDebuggerService::validate_session_ownership("s1", "s1", 2, 2, &refs, 102).is_err()
    );
    assert!(
        ExternalDebuggerService::validate_session_ownership("s1", "s1", 2, 2, &refs, 101).is_ok()
    );
}
