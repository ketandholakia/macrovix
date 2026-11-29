use hmac::{Hmac, KeyInit, Mac};
use macrovix_platform_core::{
    Classification, DiagnosticEvent, DiagnosticFileSink, DiagnosticLog, classify_rpc,
};
use macrovix_protocol::{ProtocolVersion, negotiate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    io,
    os::windows::io::AsRawHandle,
    path::Path,
    process::Stdio,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    process::{Child, Command},
    sync::{mpsc, oneshot},
    time::{sleep, timeout},
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

const MAX_FRAME: usize = 8 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(5);
const STARTUP_DEADLINE: Duration = Duration::from_secs(15);
/// Upper bound on queued requests. Rejecting overflow instead of growing the queue is
/// the backpressure contract; nothing is dropped silently or replayed later.
const REQUEST_QUEUE: usize = 8;
const VERSION: ProtocolVersion = ProtocolVersion { major: 1, minor: 0 };
type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Challenge {
    nonce: [u8; 32],
    version: ProtocolVersion,
    proof: [u8; 32],
}

#[derive(Serialize)]
struct Hello {
    nonce: [u8; 32],
    version: ProtocolVersion,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RpcErrorData {
    pub correlation_id: String,
    pub retryable: bool,
    pub outcome: ErrorOutcome,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorOutcome {
    NotDispatched,
    Failed,
    Unknown,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    pub data: RpcErrorData,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RpcSuccess {
    outcome: String,
    value: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SuccessReply {
    jsonrpc: String,
    id: String,
    result: RpcSuccess,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorReply {
    jsonrpc: String,
    id: String,
    error: RpcError,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Reply {
    Success(SuccessReply),
    Error(ErrorReply),
}

struct Job {
    method: String,
    params: Value,
    id: String,
    reply: oneshot::Sender<Result<Result<Value, RpcError>, String>>,
}

pub struct BridgeClient {
    jobs: Option<mpsc::Sender<Job>>,
    child: Option<Child>,
    executable: std::path::PathBuf,
    request: AtomicU64,
    diagnostics: std::sync::Arc<Diagnostics>,
    sink: Option<std::sync::Arc<DiagnosticFileSink>>,
}

/// Shared diagnostic recorder: bounded, classified and redacted on export.
struct Diagnostics {
    process: String,
    sink: Option<std::sync::Arc<DiagnosticFileSink>>,
    state: std::sync::Mutex<DiagnosticsState>,
}

struct DiagnosticsState {
    log: DiagnosticLog,
    session_generation: Option<u32>,
}

impl Diagnostics {
    fn new(process: String, sink: Option<std::sync::Arc<DiagnosticFileSink>>) -> Self {
        Self {
            process,
            sink,
            state: std::sync::Mutex::new(DiagnosticsState {
                log: DiagnosticLog::new(),
                session_generation: None,
            }),
        }
    }

    fn observe_generation(&self, response: &Value) {
        if let Some(generation) = response
            .get("session")
            .and_then(|session| session.get("generation"))
            .and_then(|value| value.as_u64())
            .filter(|value| (1..=u32::MAX as u64).contains(value))
        {
            self.state.lock().unwrap().session_generation = Some(generation as u32);
        }
    }

    fn record(
        &self,
        correlation_id: &str,
        operation: &str,
        classification: Classification,
        started: std::time::Instant,
        detail: &str,
    ) {
        let event = {
            let mut state = self.state.lock().unwrap();
            let event = DiagnosticEvent {
                timestamp: std::time::SystemTime::now(),
                correlation_id: correlation_id.to_string(),
                process: self.process.clone(),
                session_generation: state.session_generation,
                operation: operation.to_string(),
                classification,
                elapsed_ms: started.elapsed().as_millis() as u64,
                detail: detail.to_string(),
            };
            state.log.record(event.clone());
            event
        };
        if let Some(sink) = &self.sink {
            sink.append(&event.to_json_line());
        }
    }
}

impl BridgeClient {
    /// The executable must be resolved by the trusted Rust broker, never by the WebView.
    pub async fn launch(executable: &Path) -> Result<Self, Error> {
        Self::launch_with_sink(executable, None).await
    }

    /// Launch with an optional bounded, rotating diagnostic file sink.
    pub async fn launch_with_sink(
        executable: &Path,
        sink: Option<std::sync::Arc<DiagnosticFileSink>>,
    ) -> Result<Self, Error> {
        Self::spawn(executable, &[], sink).await
    }

    /// Launch with explicit, operator-controlled extra arguments (e.g. the one-shot
    /// native read-only attach authorization). The WebView has no path to this method.
    pub async fn launch_with_args(
        executable: &Path,
        extra_arguments: &[&str],
        sink: Option<std::sync::Arc<DiagnosticFileSink>>,
    ) -> Result<Self, Error> {
        Self::spawn(executable, extra_arguments, sink).await
    }

    async fn spawn(
        executable: &Path,
        extra_arguments: &[&str],
        sink: Option<std::sync::Arc<DiagnosticFileSink>>,
    ) -> Result<Self, Error> {
        if !executable.is_absolute() || !executable.is_file() {
            return Err("bridge executable must be an explicit local artifact".into());
        }
        let (child, pipe) =
            timeout(STARTUP_DEADLINE, Self::connect(executable, extra_arguments)).await??;
        let (jobs, receiver) = mpsc::channel(REQUEST_QUEUE);
        let process = executable
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let diagnostics = std::sync::Arc::new(Diagnostics::new(process, sink.clone()));
        tokio::spawn(Self::serve(
            pipe,
            receiver,
            std::sync::Arc::clone(&diagnostics),
        ));
        Ok(Self {
            jobs: Some(jobs),
            child: Some(child),
            executable: executable.to_path_buf(),
            request: AtomicU64::new(0),
            diagnostics,
            sink,
        })
    }

    /// Redacted, bounded diagnostic export for this client's requests.
    pub fn export_diagnostics(&self) -> String {
        self.diagnostics.state.lock().unwrap().log.export()
    }

    async fn connect(
        executable: &Path,
        extra_arguments: &[&str],
    ) -> Result<(Child, NamedPipeClient), Error> {
        let mut token = [0u8; 32];
        let mut nonce = [0u8; 32];
        getrandom::fill(&mut token).map_err(|error| io::Error::other(error.to_string()))?;
        getrandom::fill(&mut nonce).map_err(|error| io::Error::other(error.to_string()))?;
        let suffix: String = nonce[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let name = format!("macrovix-{suffix}");
        let broker_pid = std::process::id();
        let mut child = Command::new(executable)
            .arg(&name)
            .arg(broker_pid.to_string())
            .args(extra_arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut inherited = child
            .stdin
            .take()
            .ok_or("missing inherited secret channel")?;
        inherited.write_all(&token).await?;
        inherited.shutdown().await?;
        drop(inherited);

        let server_pid = child.id().ok_or("bridge exited before handshake")?;
        let mut pipe = loop {
            match ClientOptions::new().open(format!(r"\\.\pipe\{name}")) {
                Ok(pipe) => break pipe,
                Err(error) if [2, 231].contains(&error.raw_os_error().unwrap_or_default()) => {
                    if child.try_wait()?.is_some() {
                        return Err("bridge exited before opening its pipe".into());
                    }
                    sleep(Duration::from_millis(20)).await;
                }
                Err(error) => return Err(error.into()),
            }
        };
        let mut actual_pid = 0;
        // SAFETY: pipe is a live Windows pipe handle and actual_pid is writable.
        if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut actual_pid) } == 0
            || actual_pid != server_pid
        {
            return Err("pipe server identity did not match the owned bridge".into());
        }
        write_frame(
            &mut pipe,
            &serde_json::to_vec(&Hello {
                nonce,
                version: VERSION,
            })?,
        )
        .await?;
        let challenge: Challenge = serde_json::from_slice(&read_frame(&mut pipe).await?)?;
        let negotiated =
            negotiate(VERSION, challenge.version).ok_or("incompatible protocol major")?;
        let mut context = Vec::from(b"MacroVix pipe authentication v1\0".as_slice());
        context.extend(broker_pid.to_le_bytes());
        context.extend(server_pid.to_le_bytes());
        context.extend(nonce);
        context.extend(challenge.nonce);
        for version in [VERSION, challenge.version, negotiated] {
            context.extend(version.major.to_le_bytes());
            context.extend(version.minor.to_le_bytes());
        }
        proof(&token, b"server", &context).verify_slice(&challenge.proof)?;
        let client_proof: [u8; 32] = proof(&token, b"client", &context)
            .finalize()
            .into_bytes()
            .into();
        write_frame(&mut pipe, &serde_json::to_vec(&client_proof)?).await?;
        let confirmation: [u8; 32] = serde_json::from_slice(&read_frame(&mut pipe).await?)?;
        proof(&token, b"confirmed", &context).verify_slice(&confirmation)?;
        Ok((child, pipe))
    }

    /// The single worker owns the pipe and enforces the per-request deadline. Any
    /// transport failure, protocol mismatch or deadline expiry is terminal: the reply
    /// and every queued request receive a terminal failure, and the worker stops
    /// without reconnecting or replaying anything. Every request is recorded as a
    /// correlated, classified diagnostic event with elapsed time.
    async fn serve(
        mut pipe: NamedPipeClient,
        mut jobs: mpsc::Receiver<Job>,
        diagnostics: std::sync::Arc<Diagnostics>,
    ) {
        while let Some(job) = jobs.recv().await {
            let started = std::time::Instant::now();
            let request =
                json!({"jsonrpc":"2.0","id":job.id,"method":job.method,"params":job.params});
            let outcome = timeout(DEADLINE, async {
                write_frame(&mut pipe, &serde_json::to_vec(&request)?).await?;
                let frame = read_frame(&mut pipe).await?;
                match serde_json::from_slice::<Reply>(&frame)? {
                    Reply::Success(SuccessReply {
                        jsonrpc,
                        id: received,
                        result,
                    }) if jsonrpc == "2.0"
                        && received == job.id
                        && result.outcome == "SUCCEEDED" =>
                    {
                        Ok(Ok(result.value))
                    }
                    Reply::Error(ErrorReply {
                        jsonrpc,
                        id: received,
                        error,
                    }) if jsonrpc == "2.0"
                        && received == job.id
                        && !error.data.correlation_id.is_empty()
                        && (!error.data.retryable
                            || matches!(error.data.outcome, ErrorOutcome::NotDispatched)) =>
                    {
                        Ok(Err(error))
                    }
                    _ => Err::<Result<Value, RpcError>, Error>("unmatched bridge response".into()),
                }
            })
            .await;
            match &outcome {
                Ok(Ok(Ok(value))) => {
                    diagnostics.observe_generation(value);
                    diagnostics.record(&job.id, &job.method, Classification::Success, started, "");
                    let _ = job.reply.send(Ok(Ok(value.clone())));
                }
                Ok(Ok(Err(rpc))) => {
                    let classification =
                        classify_rpc(rpc.code).unwrap_or(Classification::ApplicationDenied);
                    diagnostics.record(&job.id, &job.method, classification, started, &rpc.message);
                    let _ = job.reply.send(Ok(Err(rpc.clone())));
                }
                _ => {
                    let (failure, classification) = match &outcome {
                        Err(_) => (
                            "bridge transport failed: request deadline elapsed before a response",
                            Classification::Deadline,
                        ),
                        Ok(Err(bad)) => (
                            &format!("bridge transport failed: {bad}")[..],
                            Classification::TransportFailure,
                        ),
                        Ok(Ok(_)) => unreachable!(),
                    };
                    diagnostics.record(&job.id, &job.method, classification, started, failure);
                    let _ = job.reply.send(Err(failure.to_string()));
                    // Terminate queued requests instead of replaying them against a
                    // bridge whose state can no longer be trusted; record each one.
                    while let Ok(pending) = jobs.try_recv() {
                        diagnostics.record(
                            &pending.id,
                            &pending.method,
                            Classification::TransportFailure,
                            std::time::Instant::now(),
                            failure,
                        );
                        let _ = pending.reply.send(Err(failure.to_string()));
                    }
                    break;
                }
            }
        }
    }

    pub async fn request(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, RpcError>, Error> {
        if method.is_empty() || !params.is_object() {
            return Err("method and object params are required".into());
        }
        let (reply, response) = oneshot::channel();
        let sequence = self
            .request
            .fetch_add(1, Ordering::Relaxed)
            .checked_add(1)
            .ok_or("request counter exhausted")?;
        let jobs = self.jobs.as_ref().ok_or("bridge is disconnected")?;
        let job = Job {
            method: method.to_string(),
            params,
            id: sequence.to_string(),
            reply,
        };
        match jobs.try_send(job) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                return Err("bridge request queue is full (backpressure)".into());
            }
            Err(_) => return Err("bridge is disconnected".into()),
        }
        let response = response
            .await
            .map_err(|_| "bridge worker terminated before replying")?
            .map_err(|failure| -> Error { failure.into() })?;
        Ok(response)
    }

    /// Replace the owned bridge process. This is the only restart path; it is never
    /// triggered by a failure and never reachable from the WebView command surface.
    /// The previous instance is waited out first, and the new one starts without any
    /// inherited session, handle or generation.
    pub async fn restart(&mut self) -> Result<(), Error> {
        self.jobs.take();
        if let Some(mut child) = self.child.take() {
            // Bounded by the startup deadline; a child that will not exit is killed on drop.
            timeout(STARTUP_DEADLINE, child.wait()).await??;
        }
        let (child, pipe) =
            timeout(STARTUP_DEADLINE, Self::connect(&self.executable, &[])).await??;
        let (jobs, receiver) = mpsc::channel(REQUEST_QUEUE);
        let process = self
            .executable
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let diagnostics = std::sync::Arc::new(Diagnostics::new(process, self.sink.clone()));
        tokio::spawn(Self::serve(
            pipe,
            receiver,
            std::sync::Arc::clone(&diagnostics),
        ));
        self.jobs = Some(jobs);
        self.child = Some(child);
        self.request = AtomicU64::new(0);
        self.diagnostics = diagnostics;
        Ok(())
    }

    pub async fn shutdown(mut self) -> Result<(), Error> {
        self.jobs.take();
        let mut child = self.child.take().ok_or("owned bridge child is missing")?;
        let status = timeout(DEADLINE, child.wait()).await??;
        if !status.success() {
            return Err("owned bridge exited unsuccessfully".into());
        }
        Ok(())
    }
}

fn proof(token: &[u8; 32], role: &[u8], context: &[u8]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(token).expect("fixed HMAC key length");
    mac.update(role);
    mac.update(context);
    mac
}

async fn read_frame(pipe: &mut NamedPipeClient) -> Result<Vec<u8>, Error> {
    let length = pipe.read_u32_le().await? as usize;
    if !(1..=MAX_FRAME).contains(&length) {
        return Err("invalid bridge frame length".into());
    }
    let mut frame = vec![0; length];
    pipe.read_exact(&mut frame).await?;
    Ok(frame)
}

async fn write_frame(pipe: &mut NamedPipeClient, body: &[u8]) -> Result<(), Error> {
    if !(1..=MAX_FRAME).contains(&body.len()) {
        return Err("invalid bridge frame length".into());
    }
    pipe.write_u32_le(body.len() as u32).await?;
    pipe.write_all(body).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn artifact() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../native/src/MacroVix.MockBridge/bin/Debug/net10.0-windows/MacroVix.MockBridge.exe",
        ).canonicalize().expect("build the locked .NET solution before the integration tests")
    }

    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn authenticates_and_runs_a_mock_session_with_structured_failures() {
        let bridge = BridgeClient::launch(&artifact()).await.unwrap();
        let health = bridge
            .request("system.health", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(health["mode"], "mock");
        assert_eq!(health["state"], "disconnected");
        let found = bridge
            .request("corel.discover", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found[0]["id"], "mock-coreldraw");
        let error = bridge
            .request("macro.execute", json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, -32601);
        assert!(matches!(error.data.outcome, ErrorOutcome::NotDispatched));
        let bad = bridge
            .request("corel.connect", json!({"installationId":42}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(bad.code, -32602);
        // The transport contract gate rejects empty params before the dispatcher runs.
        let empty = bridge
            .request("corel.connect", json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(empty.code, -32602);
        assert!(matches!(empty.data.outcome, ErrorOutcome::NotDispatched));
        let denied = bridge
            .request("mock.fault.denied", json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(denied.code, -32006);
        assert!(matches!(denied.data.outcome, ErrorOutcome::NotDispatched));
        let first = bridge
            .request("corel.connect", json!({"installationId":"mock-coreldraw"}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first["mode"], "mock");
        let capabilities = bridge
            .request("corel.capabilities", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(capabilities["capabilities"][0]["status"], "unsupported");
        bridge
            .request("corel.disconnect", json!({}))
            .await
            .unwrap()
            .unwrap();
        let second = bridge
            .request("corel.connect", json!({"installationId":"mock-coreldraw"}))
            .await
            .unwrap()
            .unwrap();
        assert_ne!(first["session"]["id"], second["session"]["id"]);
        assert_eq!(second["session"]["generation"], 2);
        // A mock-only fault that returns a contract-breaking payload must surface as an
        // internal error from the transport gate, never as a forwarded result.
        let bad_result = bridge
            .request("mock.fault.badResult", json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(bad_result.code, -32603);
        assert!(matches!(
            bad_result.data.outcome,
            ErrorOutcome::NotDispatched
        ));
        // A dispatcher exception is converted into a correlated UNKNOWN internal error
        // and the transport keeps running: the host never crashes on a dispatch fault.
        let dispatch_throw = bridge
            .request("mock.fault.dispatchThrow", json!({}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(dispatch_throw.code, -32603);
        assert!(matches!(dispatch_throw.data.outcome, ErrorOutcome::Unknown));
        let recovered = bridge
            .request("system.health", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recovered["mode"], "mock");
        // Correlated, classified diagnostics with redacted defaults.
        let diagnostics = bridge.export_diagnostics();
        assert!(
            diagnostics.contains(r#""operation":"corel.connect""#),
            "{diagnostics}"
        );
        assert!(diagnostics.contains(r#""classification":"success""#));
        assert!(diagnostics.contains(r#""classification":"rejected""#));
        assert!(diagnostics.contains(r#""classification":"contract-violation""#));
        assert!(diagnostics.contains(r#""classification":"application-denied""#));
        assert!(!diagnostics.contains("token"), "{diagnostics}");
        bridge.shutdown().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the built .NET native host; discovery only"]
    async fn native_host_reports_inventory_without_enabling_attachment() {
        let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../native/src/MacroVix.Bridge/bin/Debug/net10.0-windows/MacroVix.Bridge.exe")
            .canonicalize()
            .expect("build the locked .NET solution before running the integration tests");
        let mut bridge = BridgeClient::launch(&executable).await.unwrap();
        let health = bridge
            .request("system.health", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(health["mode"], "native");
        assert_eq!(health["activationAvailable"], false);
        assert_eq!(health["apartment"], "STA");
        assert!(health["threadId"].as_u64().is_some_and(|id| id > 0));
        assert!(
            bridge
                .request("corel.discover", json!({}))
                .await
                .unwrap()
                .unwrap()
                .is_array()
        );
        let connect = bridge
            .request("corel.connect", json!({"installationId":"23.5.0.506"}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(connect.code, -32001);
        assert!(matches!(connect.data.outcome, ErrorOutcome::NotDispatched));
        // Empty parameters never reach the dispatcher; the transport contract gate rejects them.
        assert_eq!(
            bridge
                .request("corel.connect", json!({}))
                .await
                .unwrap()
                .unwrap_err()
                .code,
            -32602
        );
        // Fault injection must stay mock-only.
        assert_eq!(
            bridge
                .request("mock.fault.crash", json!({}))
                .await
                .unwrap()
                .unwrap_err()
                .code,
            -32601
        );
        // Still denied after an explicit restart: restarting the owned host process
        // never reattaches to CorelDRAW and never enables attachment implicitly.
        bridge.restart().await.unwrap();
        let health = bridge
            .request("system.health", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(health["mode"], "native");
        assert_eq!(health["state"], "disconnected");
        assert_eq!(
            bridge
                .request("corel.connect", json!({"installationId":"23.5.0.506"}))
                .await
                .unwrap()
                .unwrap_err()
                .code,
            -32001
        );
        bridge.shutdown().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn crash_and_timeout_fail_closed_without_reconnect_or_replay() {
        let crashed = BridgeClient::launch(&artifact()).await.unwrap();
        crashed
            .request("corel.connect", json!({"installationId":"mock-coreldraw"}))
            .await
            .unwrap()
            .unwrap();
        assert!(
            crashed
                .request("mock.fault.crash", json!({}))
                .await
                .is_err()
        );
        // The connection stays dead: no implicit restart and no replay of the failed request.
        assert_eq!(
            crashed
                .request("system.health", json!({}))
                .await
                .unwrap_err()
                .to_string(),
            "bridge is disconnected"
        );
        assert!(crashed.shutdown().await.is_err());

        let hung = BridgeClient::launch(&artifact()).await.unwrap();
        hung.request("corel.connect", json!({"installationId":"mock-coreldraw"}))
            .await
            .unwrap()
            .unwrap();
        let elapsed = hung
            .request("mock.fault.timeout", json!({}))
            .await
            .unwrap_err();
        assert!(elapsed.to_string().contains("deadline"));
        assert_eq!(
            hung.request("system.health", json!({}))
                .await
                .unwrap_err()
                .to_string(),
            "bridge is disconnected"
        );
        // The owned child outlives the request deadline, so shutdown must report the bounded
        // timeout; dropping the client then terminates only the child this broker created.
        assert!(hung.shutdown().await.is_err());
    }

    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn rejects_wrong_proof_incompatible_major_and_invalid_frame_before_dispatch() {
        for (mode, expected_exit) in [("proof", 3), ("version", 3), ("frame", 4)] {
            timeout(STARTUP_DEADLINE, async {
                let mut nonce = [0u8; 32];
                getrandom::fill(&mut nonce).unwrap();
                let suffix: String = nonce[..16]
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let name = format!("macrovix-{suffix}");
                let mut child = Command::new(artifact())
                    .arg(&name)
                    .arg(std::process::id().to_string())
                    .stdin(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn()
                    .unwrap();
                let mut input = child.stdin.take().unwrap();
                input.write_all(&nonce).await.unwrap();
                input.shutdown().await.unwrap();
                drop(input);
                let mut pipe = loop {
                    if let Ok(pipe) = ClientOptions::new().open(format!(r"\\.\pipe\{name}")) {
                        break pipe;
                    }
                    assert!(child.try_wait().unwrap().is_none());
                    sleep(Duration::from_millis(20)).await;
                };
                if mode == "frame" {
                    pipe.write_u32_le(MAX_FRAME as u32 + 1).await.unwrap();
                } else {
                    let version = if mode == "version" {
                        ProtocolVersion { major: 2, minor: 0 }
                    } else {
                        VERSION
                    };
                    write_frame(
                        &mut pipe,
                        &serde_json::to_vec(&Hello { nonce, version }).unwrap(),
                    )
                    .await
                    .unwrap();
                    if mode == "proof" {
                        read_frame(&mut pipe).await.unwrap();
                        write_frame(&mut pipe, &serde_json::to_vec(&[0u8; 32]).unwrap())
                            .await
                            .unwrap();
                    }
                }
                assert_eq!(child.wait().await.unwrap().code(), Some(expected_exit));
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn explicit_restart_starts_a_fresh_instance_without_stale_state() {
        let mut bridge = BridgeClient::launch(&artifact()).await.unwrap();
        let first = bridge
            .request("corel.connect", json!({"installationId":"mock-coreldraw"}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first["session"]["generation"], 1);
        // Restart is the only replacement path and it always starts an empty instance.
        bridge.restart().await.unwrap();
        let health = bridge
            .request("system.health", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(health["state"], "disconnected");
        // Stale generation rejection: the restarted process holds no session, so
        // generation-bound data is unavailable until a new connect.
        assert_eq!(
            bridge
                .request("corel.capabilities", json!({}))
                .await
                .unwrap()
                .unwrap_err()
                .code,
            -32002
        );
        let second = bridge
            .request("corel.connect", json!({"installationId":"mock-coreldraw"}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second["session"]["generation"], 1);
        assert_ne!(first["session"]["id"], second["session"]["id"]);
        bridge.shutdown().await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn bounded_queue_applies_backpressure_and_terminates_pending_requests() {
        use std::sync::Arc;
        let bridge = Arc::new(BridgeClient::launch(&artifact()).await.unwrap());
        // The stall keeps the worker busy past the client deadline, so the queue state
        // is deterministic for the duration of the assertion window.
        let mut stalled = Vec::new();
        for _ in 0..8 {
            let bridge = bridge.clone();
            stalled.push(tokio::spawn(async move {
                bridge.request("mock.fault.timeout", json!({})).await
            }));
        }
        sleep(Duration::from_millis(250)).await;
        // One job dispatched, the remaining slots queued; this ninth request still fits.
        let ninth = {
            let bridge = bridge.clone();
            tokio::spawn(async move { bridge.request("mock.fault.timeout", json!({})).await })
        };
        sleep(Duration::from_millis(250)).await;
        // Backpressure: the bounded queue refuses the tenth request outright.
        let overflow = bridge
            .request("mock.fault.timeout", json!({}))
            .await
            .unwrap_err();
        assert_eq!(
            overflow.to_string(),
            "bridge request queue is full (backpressure)"
        );
        // Every queued request is terminated with the deadline failure; none is
        // replayed and none is silently dropped.
        for task in stalled.into_iter().chain([ninth]) {
            let error = task
                .await
                .unwrap()
                .expect_err("queued requests must fail terminally");
            assert!(
                error.to_string().contains("deadline"),
                "queued requests must be terminated with the deadline failure: {error}"
            );
        }
        assert_eq!(
            bridge
                .request("system.health", json!({}))
                .await
                .unwrap_err()
                .to_string(),
            "bridge is disconnected"
        );
        Arc::try_unwrap(bridge)
            .ok()
            .expect("all client clones are dropped")
            .shutdown()
            .await
            .unwrap_err();
    }

    /// Spawn a bridge and connect a raw client without authenticating, returning the
    /// child, the connected pipe and the token that was written to standard input.
    async fn spawn_raw_bridge(
        broker_pid_argument: &str,
    ) -> (Child, NamedPipeClient, [u8; 32], String) {
        let mut token = [0u8; 32];
        let mut nonce = [0u8; 32];
        getrandom::fill(&mut token).unwrap();
        getrandom::fill(&mut nonce).unwrap();
        let suffix: String = nonce[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let name = format!("macrovix-{suffix}");
        let mut child = Command::new(artifact())
            .arg(&name)
            .arg(broker_pid_argument)
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(&token).await.unwrap();
        input.shutdown().await.unwrap();
        drop(input);
        let pipe = loop {
            match ClientOptions::new().open(format!(r"\\.\pipe\{name}")) {
                Ok(pipe) => break pipe,
                Err(error) if [2, 231].contains(&error.raw_os_error().unwrap_or_default()) => {
                    if child.try_wait().unwrap().is_some() {
                        panic!("bridge exited before opening its pipe");
                    }
                    sleep(Duration::from_millis(20)).await;
                }
                Err(error) => panic!("pipe open failed: {error}"),
            }
        };
        (child, pipe, token, name)
    }

    /// Complete the authenticated handshake manually and return the transcript context.
    async fn authenticate_raw(
        child: &Child,
        pipe: &mut NamedPipeClient,
        token: &[u8; 32],
    ) -> Result<Vec<u8>, Error> {
        let mut nonce = [0u8; 32];
        getrandom::fill(&mut nonce).map_err(|error| io::Error::other(error.to_string()))?;
        write_frame(
            pipe,
            &serde_json::to_vec(&Hello {
                nonce,
                version: VERSION,
            })?,
        )
        .await?;
        let challenge: Challenge = serde_json::from_slice(&read_frame(pipe).await?)?;
        let server_pid = child.id().ok_or("bridge exited before handshake")?;
        let broker_pid = std::process::id();
        let negotiated = negotiate(VERSION, challenge.version).ok_or("incompatible major")?;
        let mut context = Vec::from(b"MacroVix pipe authentication v1\0".as_slice());
        context.extend(broker_pid.to_le_bytes());
        context.extend(server_pid.to_le_bytes());
        context.extend(nonce);
        context.extend(challenge.nonce);
        for version in [VERSION, challenge.version, negotiated] {
            context.extend(version.major.to_le_bytes());
            context.extend(version.minor.to_le_bytes());
        }
        proof(token, b"server", &context).verify_slice(&challenge.proof)?;
        let client_proof: [u8; 32] = proof(token, b"client", &context)
            .finalize()
            .into_bytes()
            .into();
        write_frame(pipe, &serde_json::to_vec(&client_proof)?).await?;
        let confirmation: [u8; 32] = serde_json::from_slice(&read_frame(pipe).await?)?;
        proof(token, b"confirmed", &context).verify_slice(&confirmation)?;
        Ok(context)
    }

    /// Deterministic cross-process negatives: a wrong broker pid, a structurally
    /// invalid hello, a zero-length frame and an expired authentication context are
    /// all rejected before any dispatcher runs, each with its own bounded exit code.
    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn wrong_process_malformed_auth_and_expired_context_fail_closed() {
        // Wrong-process rejection: the server verifies the connected client's process
        // id against the broker pid argument before reading any hello.
        timeout(STARTUP_DEADLINE, async {
            let (mut child, mut pipe, _token, _name) = spawn_raw_bridge("1").await;
            // The connection succeeds; the identity check fails and terminates the child.
            let _ = pipe.write_u32_le(4).await;
            assert_eq!(child.wait().await.unwrap().code(), Some(3));
        })
        .await
        .unwrap();

        // Malformed authentication message: a non-JSON hello frame is rejected.
        timeout(STARTUP_DEADLINE, async {
            let (mut child, mut pipe, _token, _name) =
                spawn_raw_bridge(&std::process::id().to_string()).await;
            write_frame(&mut pipe, b"not json").await.unwrap();
            assert_eq!(child.wait().await.unwrap().code(), Some(4));
        })
        .await
        .unwrap();

        // Zero-length frames are structurally invalid regardless of content.
        timeout(STARTUP_DEADLINE, async {
            let (mut child, mut pipe, _token, _name) =
                spawn_raw_bridge(&std::process::id().to_string()).await;
            pipe.write_u32_le(0).await.unwrap();
            assert_eq!(child.wait().await.unwrap().code(), Some(4));
        })
        .await
        .unwrap();

        // Expired authentication context: a client that never completes the handshake
        // is dropped when the startup deadline elapses.
        timeout(Duration::from_secs(40), async {
            let (mut child, mut pipe, _token, _name) =
                spawn_raw_bridge(&std::process::id().to_string()).await;
            let status = child.wait().await.unwrap();
            let _ = &mut pipe; // hold the connection open until the server times out
            assert_eq!(status.code(), Some(4));
        })
        .await
        .unwrap();
    }

    /// Offline diagnostic for the authorized-handshake launch path: the native host
    /// with the authorization and evidence arguments must serve health and shut down
    /// normally without ever touching CorelDRAW (no connect is dispatched).
    #[tokio::test]
    #[ignore = "requires the built .NET native host"]
    async fn authorized_host_serves_health_without_activation() {
        let evidence = std::env::temp_dir().join("macrovix-authorized-health-evidence.json");
        let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../native/src/MacroVix.Bridge/bin/Debug/net10.0-windows/MacroVix.Bridge.exe")
            .canonicalize()
            .unwrap();
        let bridge = BridgeClient::launch_with_args(
            &executable,
            &[
                "--allow-native-read-only",
                "--evidence",
                &evidence.to_string_lossy(),
            ],
            None,
        )
        .await
        .unwrap();
        let health = bridge
            .request("system.health", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(health["mode"], "native");
        // Without a connect the activation authorization must remain unconsumed.
        assert!(
            bridge
                .request("corel.capabilities", json!({}))
                .await
                .unwrap()
                .unwrap_err()
                .code
                == -32002
        );
        bridge.shutdown().await.unwrap();
    }

    /// Handshake replay: a captured, fully valid authentication exchange cannot be
    /// replayed to re-enter the authentication state or forge a second identity.
    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn replayed_authentication_cannot_reenter_the_handshake() {
        timeout(STARTUP_DEADLINE, async {
            let (mut child, mut pipe, token, _name) =
                spawn_raw_bridge(&std::process::id().to_string()).await;
            authenticate_raw(&child, &mut pipe, &token).await.unwrap();

            // Replay the exact hello bytes after authentication: the handshake state is
            // gone, so this arrives as an RPC request and must be answered as an error.
            write_frame(
                &mut pipe,
                &serde_json::to_vec(&Hello {
                    nonce: [7u8; 32],
                    version: VERSION,
                })
                .unwrap(),
            )
            .await
            .unwrap();
            let replayed: Value = serde_json::from_slice(&read_frame(&mut pipe).await?)?;
            assert!(
                replayed.get("error").is_some(),
                "a replayed hello must not re-enter authentication: {replayed}"
            );
            // The session is still alive and the correlated error contract still holds.
            write_frame(
                &mut pipe,
                &serde_json::to_vec(&json!({
                    "jsonrpc": "2.0",
                    "id": "1",
                    "method": "system.health",
                    "params": {}
                }))
                .unwrap(),
            )
            .await?;
            let health: Value = serde_json::from_slice(&read_frame(&mut pipe).await?)?;
            assert_eq!(health["result"]["value"]["mode"], "mock", "{health}");
            drop(pipe);
            assert_eq!(child.wait().await.unwrap().code(), Some(0));
            Ok::<(), Error>(())
        })
        .await
        .unwrap()
        .unwrap();
    }

    /// The one controlled, read-only native handshake against the qualified 23.5.0.506
    /// laboratory installation. It never runs inside ordinary verification: the driver
    /// must set MACROVIX_AUTHORIZED_NATIVE_HANDSHAKE=1 for exactly this invocation.
    #[test]
    fn recorded_native_handshake_evidence_passes_the_live_assertions() {
        // The authorized handshake evidence committed under docs/evidence is replayed
        // through exactly the assertions the live test applies, so the assertion logic
        // is proven without consuming another native connection attempt.
        let evidence_json: Value = serde_json::from_str(include_str!(
            "../../../docs/evidence/native-handshake-20261129-201833.json"
        ))
        .unwrap();
        let reported = evidence_json["application"]["Version"]
            .as_str()
            .expect("application version string");
        assert!(reported.contains("23.5.0.506"), "{reported}");
        assert_eq!(
            evidence_json["application"]["ZeroOpenDrawings"],
            json!(true)
        );
        assert_eq!(evidence_json["application"]["DocumentCount"], json!(0));
        assert_eq!(evidence_json["filter"]["FilterRestored"], json!(true));
        assert_eq!(
            evidence_json["cleanup"]["AllOwnedScopesReleased"],
            json!(true)
        );
        assert_eq!(evidence_json["cleanup"]["CleanupErrors"], json!([]));
        assert_eq!(evidence_json["progress"]["Outcome"], json!("DISCONNECTED"));
        assert_eq!(
            evidence_json["census"]["CorelBefore"],
            evidence_json["census"]["CorelAfter"]
        );
        assert_eq!(
            evidence_json["activation"]["ActivationHResult"],
            json!("0x00000000")
        );
        let attach = evidence_json["comCalls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|call| call["Outcome"] == "RETURNED");
        assert!(attach, "every automation read must have returned");
    }

    #[tokio::test]
    #[ignore = "requires the built .NET native host and explicit operator authorization"]
    async fn authorized_native_read_only_handshake() -> Result<(), Error> {
        if std::env::var("MACROVIX_AUTHORIZED_NATIVE_HANDSHAKE").as_deref() != Ok("1") {
            panic!("set MACROVIX_AUTHORIZED_NATIVE_HANDSHAKE=1 to authorize this live handshake");
        }
        let evidence = std::env::var("MACROVIX_HANDSHAKE_EVIDENCE")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("macrovix-native-handshake.json"));
        let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../native/src/MacroVix.Bridge/bin/Debug/net10.0-windows/MacroVix.Bridge.exe")
            .canonicalize()
            .expect("build the locked .NET solution first");
        let sink = macrovix_platform_core::FileSink::create(
            &std::env::temp_dir().join("macrovix-handshake-diagnostics"),
            "bridge",
            1024 * 1024,
            5,
        )
        .ok()
        .map(std::sync::Arc::new);
        // The explicit arguments are the operator-controlled one-shot authorization.
        let bridge = BridgeClient::launch_with_args(
            &executable,
            &[
                "--allow-native-read-only",
                "--evidence",
                &evidence.to_string_lossy(),
            ],
            sink,
        )
        .await
        .unwrap();
        let health = bridge
            .request("system.health", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(health["mode"], "native");
        assert_eq!(health["apartment"], "STA");
        // Read-only discovery over the authenticated, versioned pipe.
        let discovered = bridge
            .request("corel.discover", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert!(
            discovered
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == "CorelDRAW.Application.23"),
            "{discovered}"
        );
        // Exactly one authorized native connect attempt.
        let connected = bridge
            .request(
                "corel.connect",
                json!({"installationId":"CorelDRAW.Application.23"}),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(connected["mode"], "native");
        assert_eq!(connected["session"]["generation"], 1);
        // Qualified read-only capability information with explicit provenance.
        let capabilities = bridge
            .request("corel.capabilities", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(capabilities["installationId"], "CorelDRAW.Application.23");
        assert_eq!(capabilities["version"], "23.5.0.506");
        let entries = capabilities["capabilities"].as_array().unwrap();
        let attach = entries
            .iter()
            .find(|item| item["name"] == "readOnlyAttach")
            .unwrap();
        assert_eq!(attach["status"], "verified");
        let vba = entries
            .iter()
            .find(|item| item["name"] == "vbaExecution")
            .unwrap();
        assert_eq!(vba["status"], "unsupported");
        // Authorized disconnect: COM references released, filter restored.
        let disconnected = bridge
            .request("corel.disconnect", json!({}))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(disconnected["state"], "disconnected");
        // The disconnected session is gone and the activation authorization is consumed.
        assert_eq!(
            bridge
                .request("corel.capabilities", json!({}))
                .await
                .unwrap()
                .unwrap_err()
                .code,
            -32002
        );
        bridge.shutdown().await?;

        // Structured evidence from the native host itself. The application reports the
        // vendor display string; the adapter already verified the normalized build, so
        // the assertion checks the build is embedded in the reported version.
        let evidence_json: Value =
            serde_json::from_slice(&std::fs::read(&evidence).expect("handshake evidence file"))?;
        let reported = evidence_json["application"]["Version"]
            .as_str()
            .expect("application version string");
        assert!(
            reported.contains("23.5.0.506"),
            "the reported application version must carry the qualified build: {reported}"
        );
        assert_eq!(
            evidence_json["application"]["ZeroOpenDrawings"],
            json!(true)
        );
        assert_eq!(evidence_json["application"]["DocumentCount"], json!(0));
        assert_eq!(evidence_json["filter"]["FilterRestored"], json!(true));
        assert_eq!(
            evidence_json["cleanup"]["AllOwnedScopesReleased"],
            json!(true)
        );
        assert_eq!(evidence_json["cleanup"]["CleanupErrors"], json!([]));
        assert_eq!(evidence_json["progress"]["Outcome"], json!("DISCONNECTED"));
        assert_eq!(
            evidence_json["census"]["CorelBefore"],
            evidence_json["census"]["CorelAfter"]
        );
        assert_eq!(
            evidence_json["activation"]["ActivationHResult"],
            json!("0x00000000")
        );
        println!("handshake evidence written to {}", evidence.display());
        Ok(())
    }

    /// A second simultaneous local client cannot attach to the live session: the
    /// server pipe is single-instance, so a rogue same-user process only observes a
    /// busy pipe and never gains an authenticated channel.
    #[tokio::test]
    #[ignore = "requires the built .NET mock bridge"]
    async fn simultaneous_second_client_cannot_attach_to_the_live_session() {
        timeout(STARTUP_DEADLINE, async {
            let (mut child, mut pipe, token, name) =
                spawn_raw_bridge(&std::process::id().to_string()).await;
            authenticate_raw(&child, &mut pipe, &token).await.unwrap();
            // While the authenticated session is live, another open on the same name
            // hits the single-instance limit instead of a second server instance.
            let rogue = ClientOptions::new().open(format!(r"\\.\pipe\{name}"));
            assert_eq!(
                rogue.err().map(|error| error.raw_os_error()),
                Some(Some(231))
            );
            // The live session still works after the rogue attempt was refused.
            write_frame(
                &mut pipe,
                &serde_json::to_vec(&json!({
                    "jsonrpc": "2.0",
                    "id": "2",
                    "method": "system.health",
                    "params": {}
                }))
                .unwrap(),
            )
            .await?;
            let health: Value = serde_json::from_slice(&read_frame(&mut pipe).await?)?;
            assert_eq!(
                health["result"]["value"]["state"], "disconnected",
                "{health}"
            );
            drop(pipe);
            assert_eq!(child.wait().await.unwrap().code(), Some(0));
            Ok::<(), Error>(())
        })
        .await
        .unwrap()
        .unwrap();
    }
}
