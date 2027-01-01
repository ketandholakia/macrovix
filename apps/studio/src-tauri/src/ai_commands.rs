//! The six AI commands (`T6-08`, ACL 50 -> 56). They authorize the caller,
//! supply current trust, persist history and translate to contract types; the
//! rules live in `macrovix-ai-core`. The only provider is the offline mock.

use crate::{Studio, WORKSPACE, workbench_commands};
use macrovix_ai_core::{
    AiSession, Gates, MockProviderAdapter, MockTurn, Redactor, SessionError, Step,
};
use macrovix_database::ai::{AiProposalRow, AiToolCallRow};
use macrovix_protocol::ai::{
    AiCancelRequest, AiContextDecisionRequest, AiContextEntry, AiContextPreviewRequest,
    AiContextStep, AiDiffStep, AiDoneStep, AiMode, AiProposalApplyRequest,
    AiProposalDecisionRequest, AiToolDecisionRequest, AiToolStep, ConsentDecision, check_ai_value,
};
use macrovix_security::secrets::CredentialManagerVault;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{State, WebviewWindow};
use tokio::sync::Mutex;

const SIMULATED_ANSWER: &str =
    "Simulated answer. No model was contacted and nothing left this computer.";
const HISTORY_ERROR: &str = "AI history could not be recorded, so the request was stopped.";

/// The one AI request in progress.
#[derive(Default)]
pub(crate) struct AiSlot {
    session: Mutex<Option<AiSession>>,
    sequence: AtomicU64,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

fn main_window(window: &WebviewWindow) -> Result<(), String> {
    main_label(window.label())
}

fn main_label(label: &str) -> Result<(), String> {
    if label == "main" {
        Ok(())
    } else {
        Err("AI is available only in the main Studio window.".into())
    }
}

/// Contract bounds are checked here; deserialization alone does not.
fn checked<T: Serialize>(name: &str, value: &T) -> Result<(), String> {
    serde_json::to_value(value)
        .ok()
        .filter(|value| check_ai_value(name, value).is_ok())
        .map(drop)
        .ok_or_else(|| "The AI request is outside the accepted bounds.".into())
}

fn wire<T: Serialize>(value: T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Generated enum fields arrive as strings, so each is parsed before use.
fn parsed<T: DeserializeOwned>(value: &str) -> Result<T, String> {
    serde_json::from_value(Value::String(value.into()))
        .map_err(|_| "The AI request is outside the accepted bounds.".into())
}

fn to_value<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|_| "The AI response could not be encoded.".into())
}

fn message(error: SessionError) -> String {
    error.to_string()
}

async fn gates(studio: &Studio) -> Result<Gates, String> {
    let trust = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| "Workspace state is unavailable.")?;
    // validateBuild is not wired to the controlled build gate yet.
    Ok(Gates {
        trust,
        build_open: false,
    })
}

/// Vaulted provider keys, so they can never appear in context or output.
fn redactor() -> Result<Redactor, String> {
    let unavailable = |_| "The credential vault is unavailable.".to_string();
    let vault = CredentialManagerVault::new("ai").map_err(unavailable)?;
    Redactor::from_vault(&vault).map_err(unavailable)
}

/// Appends everything new, and ends the session row once it is over.
async fn persist(studio: &Studio, session: &mut AiSession) -> Result<(), String> {
    let id = session.id().to_string();
    for record in session.new_tool_records() {
        studio
            .store
            .append_ai_tool_call(
                AiToolCallRow {
                    session_id: &id,
                    tool_call_id: &record.tool_call_id,
                    name: &record.name,
                    status: &record.status,
                    detail: &record.detail,
                },
                now_ms(),
            )
            .await
            .map_err(|_| HISTORY_ERROR)?;
    }
    for (review, status) in session.new_proposal_records() {
        studio
            .store
            .append_ai_proposal(
                AiProposalRow {
                    session_id: &id,
                    proposal_id: &review.proposal.proposal_id,
                    target_path: &review.proposal.target_path,
                    base_revision: &review.proposal.base_revision_token,
                    digest: &review.digest,
                    status: &wire(status),
                },
                now_ms(),
            )
            .await
            .map_err(|_| HISTORY_ERROR)?;
    }
    if session.is_closed() {
        studio
            .store
            .end_ai_session(&id, now_ms())
            .await
            .map_err(|_| HISTORY_ERROR)?;
    }
    Ok(())
}

/// `simulated` marks text that stands in for a provider's answer.
fn step(session_id: &str, step: Step, simulated: bool) -> Result<Value, String> {
    let session_id = session_id.to_string();
    match step {
        Step::Tool { call, arguments } => to_value(AiToolStep {
            session_id,
            kind: "tool".into(),
            call,
            arguments,
        }),
        Step::Diff(review) => to_value(AiDiffStep {
            session_id,
            kind: "diff".into(),
            proposal: review.proposal,
            before: review.before,
            after: review.after,
            digest: review.digest,
        }),
        Step::Done(text) => to_value(AiDoneStep {
            session_id,
            kind: "done".into(),
            text,
            simulated,
        }),
    }
}

/// Takes the named session out of the slot. It is put back only if the step
/// succeeds or the failure left it waiting, so a failed write of history ends it.
fn take(slot: &mut Option<AiSession>, session_id: &str) -> Result<AiSession, String> {
    if slot
        .as_ref()
        .is_some_and(|session| session.id() == session_id)
    {
        slot.take()
            .ok_or_else(|| "There is no such AI session.".into())
    } else {
        Err("There is no such AI session.".into())
    }
}

fn keep(slot: &mut Option<AiSession>, session: AiSession) {
    if !session.is_closed() {
        *slot = Some(session);
    }
}

async fn preview(
    studio: &Studio,
    ai: &AiSlot,
    args: AiContextPreviewRequest,
    script: Vec<MockTurn>,
) -> Result<Value, String> {
    checked("AiContextPreviewRequest", &args)?;
    let mode: AiMode = parsed(&args.mode)?;
    workbench_commands::authorize_workbench(studio, false).await?;
    let project = workbench_commands::project_service(studio, &args.project_id).await?;
    let root = project
        .workspace_root()
        .canonicalize()
        .map_err(|_| "The project workspace could not be located.")?;
    let projects = studio
        .data_directory
        .join("projects")
        .canonicalize()
        .map_err(|_| "The project workspace could not be located.")?;
    if !root.starts_with(projects) {
        return Err("The project workspace is outside the registered workspace.".into());
    }
    let diff = if args.include_git_diff {
        let inspected = tauri::async_runtime::spawn_blocking(move || {
            macrovix_workbench::git::inspect_diff(&root)
        })
        .await
        .map_err(|_| "Git inspection could not be completed.")?;
        Some(inspected.map_err(|error| error.as_str())?)
    } else {
        None
    };

    let mut slot = ai.session.lock().await;
    if slot.is_some() {
        return Err("An AI request is already in progress.".into());
    }
    let id = format!(
        "ais-{}-{}",
        now_ms(),
        ai.sequence.fetch_add(1, Ordering::Relaxed)
    );
    let files: Vec<String> = args.files.into_iter().map(|file| file.path).collect();
    let session = AiSession::start(
        &id,
        mode,
        &args.prompt,
        &files,
        diff.as_ref(),
        Box::new(MockProviderAdapter::new(script)),
        redactor()?,
        redactor()?,
        project,
        studio.data_directory.join("api-metadata"),
    )
    .map_err(message)?;
    let preview = session.preview().ok_or("The preview is unavailable.")?;
    studio
        .store
        .insert_ai_session(
            &id,
            WORKSPACE,
            &args.mode,
            "mock",
            preview.digest(),
            now_ms(),
        )
        .await
        .map_err(|_| HISTORY_ERROR)?;
    let response = to_value(AiContextStep {
        session_id: id,
        kind: "context".into(),
        digest: preview.digest().to_string(),
        pack: preview.pack().clone(),
        entries: preview
            .entries()
            .iter()
            .map(|entry| AiContextEntry {
                item: entry.item.clone(),
                content: entry.content.clone(),
            })
            .collect(),
    })?;
    *slot = Some(session);
    Ok(response)
}

async fn context_decide(
    studio: &Studio,
    ai: &AiSlot,
    args: AiContextDecisionRequest,
) -> Result<Value, String> {
    checked("AiContextDecisionRequest", &args)?;
    let decision: ConsentDecision = parsed(&args.decision)?;
    let gates = gates(studio).await?;
    let mut slot = ai.session.lock().await;
    let mut session = take(&mut slot, &args.session_id)?;
    if !session
        .preview()
        .is_some_and(|preview| preview.digest() == args.digest)
    {
        keep(&mut slot, session);
        return Err("The context changed after it was previewed.".into());
    }
    // Recorded before anything is streamed.
    studio
        .store
        .set_ai_consent(&args.session_id, &args.decision)
        .await
        .map_err(|_| HISTORY_ERROR)?;
    // Recorded before the error is returned, so a failed run still ends.
    let next = session.decide_context(&args.digest, decision, gates);
    persist(studio, &mut session).await?;
    let next = next.map_err(message)?;
    keep(&mut slot, session);
    match next {
        Some(next) => step(&args.session_id, next, true),
        None => step(
            &args.session_id,
            Step::Done("Nothing was sent.".into()),
            false,
        ),
    }
}

async fn tool_decide(
    studio: &Studio,
    ai: &AiSlot,
    args: AiToolDecisionRequest,
) -> Result<Value, String> {
    checked("AiToolDecisionRequest", &args)?;
    let decision: ConsentDecision = parsed(&args.decision)?;
    let mut slot = ai.session.lock().await;
    let mut session = take(&mut slot, &args.session_id)?;
    if let Err(error) = session.decide_tool(&args.tool_call_id, decision) {
        keep(&mut slot, session);
        return Err(message(error));
    }
    // The approval is on disk before the tool runs.
    persist(studio, &mut session).await?;
    let gates = gates(studio).await?;
    let next = session.resume(gates, SystemTime::now());
    persist(studio, &mut session).await?;
    let next = next.map_err(message)?;
    keep(&mut slot, session);
    step(&args.session_id, next, true)
}

async fn proposal_decide(
    studio: &Studio,
    ai: &AiSlot,
    args: AiProposalDecisionRequest,
) -> Result<(), String> {
    checked("AiProposalDecisionRequest", &args)?;
    let decision: ConsentDecision = parsed(&args.decision)?;
    let mut slot = ai.session.lock().await;
    let mut session = take(&mut slot, &args.session_id)?;
    let outcome =
        session.decide_proposal(&args.proposal_id, &args.digest, decision, SystemTime::now());
    persist(studio, &mut session).await?;
    keep(&mut slot, session);
    outcome.map_err(message)
}

async fn proposal_apply(
    studio: &Studio,
    ai: &AiSlot,
    args: AiProposalApplyRequest,
) -> Result<Value, String> {
    checked("AiProposalApplyRequest", &args)?;
    // Writing needs what an editor save needs: trust and a live write grant.
    // A refusal leaves the approved proposal waiting.
    workbench_commands::authorize_workbench(studio, true).await?;
    let gates = gates(studio).await?;
    let mut slot = ai.session.lock().await;
    let mut session = take(&mut slot, &args.session_id)?;
    let outcome = session.apply(&args.proposal_id, gates.trust, SystemTime::now());
    let recorded = persist(studio, &mut session).await;
    keep(&mut slot, session);
    match (outcome, recorded) {
        (Ok(next), Ok(())) => step(&args.session_id, next, false),
        // The write happened; say so rather than reporting a plain failure.
        (Ok(_), Err(_)) => Err("The change was written, but history could not be recorded.".into()),
        (Err(error), _) => Err(message(error)),
    }
}

/// An empty session id cancels whatever is in progress.
async fn cancel(studio: &Studio, ai: &AiSlot, args: AiCancelRequest) -> Result<(), String> {
    checked("AiCancelRequest", &args)?;
    let mut slot = ai.session.lock().await;
    let matches = slot
        .as_ref()
        .is_some_and(|s| args.session_id.is_empty() || s.id() == args.session_id);
    if !matches {
        return if args.session_id.is_empty() {
            Ok(())
        } else {
            Err("There is no such AI session.".into())
        };
    }
    if let Some(session) = slot.take() {
        studio
            .store
            .end_ai_session(session.id(), now_ms())
            .await
            .map_err(|_| HISTORY_ERROR)?;
    }
    Ok(())
}

fn simulated_script() -> Vec<MockTurn> {
    vec![MockTurn {
        text_chunks: vec![SIMULATED_ANSWER.into()],
        ..MockTurn::default()
    }]
}

/// Debug builds only, like `MACROVIX_DATA_DIR`: lets the real-window
/// acceptance make the mock request tools. Compiled out of release builds.
#[cfg(debug_assertions)]
fn acceptance_script() -> Option<Vec<MockTurn>> {
    #[derive(serde::Deserialize)]
    struct Call {
        name: macrovix_protocol::ai::AiToolName,
        arguments: String,
    }
    let path = std::env::var_os("MACROVIX_AI_SCRIPT")?;
    let calls: Vec<Call> = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let turn = |(index, call): (usize, Call)| MockTurn {
        tool_call: Some(macrovix_ai_core::MockToolCallSpec {
            tool_call_id: format!("call-{index}"),
            name: call.name,
            arguments_digest: macrovix_workbench::sha256_hex(call.arguments.as_bytes()),
            arguments: call.arguments,
        }),
        ..MockTurn::default()
    };
    Some(calls.into_iter().enumerate().map(turn).collect())
}

fn provider_script() -> Vec<MockTurn> {
    #[cfg(debug_assertions)]
    if let Some(script) = acceptance_script() {
        return script;
    }
    simulated_script()
}

#[tauri::command]
pub(crate) async fn ai_context_preview(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    ai: State<'_, AiSlot>,
    args: AiContextPreviewRequest,
) -> Result<Value, String> {
    main_window(&window)?;
    preview(&studio, &ai, args, provider_script()).await
}

#[tauri::command]
pub(crate) async fn ai_context_decide(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    ai: State<'_, AiSlot>,
    args: AiContextDecisionRequest,
) -> Result<Value, String> {
    main_window(&window)?;
    context_decide(&studio, &ai, args).await
}

#[tauri::command]
pub(crate) async fn ai_tool_decide(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    ai: State<'_, AiSlot>,
    args: AiToolDecisionRequest,
) -> Result<Value, String> {
    main_window(&window)?;
    tool_decide(&studio, &ai, args).await
}

#[tauri::command]
pub(crate) async fn ai_proposal_decide(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    ai: State<'_, AiSlot>,
    args: AiProposalDecisionRequest,
) -> Result<(), String> {
    main_window(&window)?;
    proposal_decide(&studio, &ai, args).await
}

#[tauri::command]
pub(crate) async fn ai_proposal_apply(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    ai: State<'_, AiSlot>,
    args: AiProposalApplyRequest,
) -> Result<Value, String> {
    main_window(&window)?;
    proposal_apply(&studio, &ai, args).await
}

#[tauri::command]
pub(crate) async fn ai_cancel(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    ai: State<'_, AiSlot>,
    args: AiCancelRequest,
) -> Result<(), String> {
    main_window(&window)?;
    cancel(&studio, &ai, args).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BROKER_ACTOR;
    use macrovix_ai_core::MockToolCallSpec;
    use macrovix_database::{Store, sqlx};
    use macrovix_platform_core::WorkspaceTrust;
    use macrovix_protocol::CreateProjectRequest;
    use macrovix_protocol::ai::{AiContextFile, AiToolName};
    use macrovix_security::Scope;
    use macrovix_workbench::{
        ProjectService, WorkbenchStore, revision_token_from_bytes, sha256_hex,
    };
    use std::path::PathBuf;

    const SOURCE: &str = "Sub A()\n    marker_7f3 = 1\nEnd Sub\n";

    struct Fixture {
        studio: Studio,
        ai: AiSlot,
        directory: PathBuf,
        project_id: String,
        project: PathBuf,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    async fn grant(store: &Store, seconds: i64) {
        let from_now = std::time::Duration::from_secs(seconds.unsigned_abs());
        let expires = if seconds < 0 {
            SystemTime::now() - from_now
        } else {
            SystemTime::now() + from_now
        };
        store
            .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::WorkbenchWrite, expires)
            .await
            .unwrap();
    }

    async fn revoke(store: &Store) {
        store
            .revoke_grants(BROKER_ACTOR, WORKSPACE, Scope::WorkbenchWrite)
            .await
            .unwrap();
    }

    async fn fixture(tag: &str, trusted: bool) -> Fixture {
        let directory = std::env::temp_dir().join(format!("mvx-ai-cmd-{tag}-{}", now_ms()));
        let project = directory.join("projects").join("demo");
        std::fs::create_dir_all(&project).unwrap();
        let store = Store::open(&directory.join("ai.sqlite3")).await.unwrap();
        store.ensure_workspace(WORKSPACE, &directory).await.unwrap();
        if trusted {
            store
                .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
                .await
                .unwrap();
            grant(&store, 600).await;
        }
        let created = ProjectService::new(project.clone())
            .create_project(&CreateProjectRequest {
                name: "demo".into(),
                template: "vba".into(),
                source_dir: None,
            })
            .unwrap();
        WorkbenchStore::new(&store)
            .register_project(
                WORKSPACE,
                &created.project.project_id,
                "demo",
                &format!("projects/demo/{}", created.manifest_path),
            )
            .await
            .unwrap();
        std::fs::write(project.join("a.bas"), SOURCE).unwrap();
        let studio = Studio {
            store,
            data_directory: directory.clone(),
            mock: tokio::sync::Mutex::new(None),
            capabilities: tokio::sync::Mutex::new(Default::default()),
            workbench_services: tokio::sync::Mutex::new(Default::default()),
            gate_log: None,
            gate_sequence: Default::default(),
            language_indexes: Default::default(),
            execution_state: Default::default(),
        };
        Fixture {
            studio,
            ai: AiSlot::default(),
            directory,
            project_id: created.project.project_id,
            project,
        }
    }

    fn request(fixture: &Fixture, files: &[&str]) -> AiContextPreviewRequest {
        AiContextPreviewRequest {
            schema_version: 1,
            project_id: fixture.project_id.clone(),
            mode: "agent".into(),
            prompt: "prompt_9c1 please".into(),
            files: files
                .iter()
                .map(|path| AiContextFile {
                    path: (*path).into(),
                })
                .collect(),
            include_git_diff: false,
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

    fn script() -> Vec<MockTurn> {
        let patch = format!(
            r#"{{"targetPath":"a.bas","baseRevisionToken":"{}","summary":"s",
            "hunks":[{{"startLine":2,"lineCount":1,"replacement":"    marker_7f3 = 2"}}]}}"#,
            revision_token_from_bytes(SOURCE.as_bytes())
        );
        vec![call("t1", AiToolName::ProposePatch, &patch)]
    }

    fn text(value: &Value, key: &str) -> String {
        value[key].as_str().unwrap().to_string()
    }

    async fn consent(f: &Fixture, context: &Value) -> Result<Value, String> {
        context_decide(
            &f.studio,
            &f.ai,
            AiContextDecisionRequest {
                session_id: text(context, "sessionId"),
                digest: text(context, "digest"),
                decision: "approved".into(),
            },
        )
        .await
    }

    async fn all_rows(store: &Store) -> String {
        let mut dump = String::new();
        for query in [
            "SELECT group_concat(session_id||mode||context_digest||coalesce(consent,''), '|') FROM ai_sessions",
            "SELECT group_concat(tool_call_id||name||status||detail, '|') FROM ai_tool_calls",
            "SELECT group_concat(proposal_id||target_path||status||digest, '|') FROM ai_diff_proposals",
        ] {
            let row: Option<String> = sqlx::query_scalar(query)
                .fetch_one(store.pool_handle())
                .await
                .unwrap();
            dump.push_str(&row.unwrap_or_default());
        }
        dump
    }

    #[tokio::test]
    async fn a_full_run_writes_the_file_and_records_no_content() {
        let f = fixture("full", true).await;
        let context = preview(&f.studio, &f.ai, request(&f, &["a.bas"]), script())
            .await
            .unwrap();
        check_ai_value("AiContextStep", &context).unwrap();
        assert!(
            preview(&f.studio, &f.ai, request(&f, &[]), script())
                .await
                .is_err(),
            "one request at a time"
        );
        let tool = consent(&f, &context).await.unwrap();
        check_ai_value("AiToolStep", &tool).unwrap();
        let session_id = text(&tool, "sessionId");
        let decide = AiToolDecisionRequest {
            session_id: session_id.clone(),
            tool_call_id: "t1".into(),
            decision: "approved".into(),
        };
        let diff = tool_decide(&f.studio, &f.ai, decide.clone()).await.unwrap();
        check_ai_value("AiDiffStep", &diff).unwrap();
        assert!(tool_decide(&f.studio, &f.ai, decide).await.is_err());
        let proposal_id = text(&diff["proposal"], "proposalId");
        let apply = AiProposalApplyRequest {
            session_id: session_id.clone(),
            proposal_id: proposal_id.clone(),
        };
        assert!(
            proposal_apply(&f.studio, &f.ai, apply.clone())
                .await
                .is_err(),
            "not approved yet"
        );
        let file = f.project.join("a.bas");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SOURCE);
        proposal_decide(
            &f.studio,
            &f.ai,
            AiProposalDecisionRequest {
                session_id,
                proposal_id,
                digest: text(&diff, "digest"),
                decision: "approved".into(),
            },
        )
        .await
        .unwrap();
        let done = proposal_apply(&f.studio, &f.ai, apply.clone())
            .await
            .unwrap();
        check_ai_value("AiDoneStep", &done).unwrap();
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("marker_7f3 = 2")
        );
        assert!(proposal_apply(&f.studio, &f.ai, apply).await.is_err());

        let rows = all_rows(&f.studio.store).await;
        for status in ["pendingApproval", "executing", "completed", "applied"] {
            assert!(rows.contains(status), "{rows}");
        }
        for content in ["prompt_9c1", "marker_7f3", "Sub A", "startLine"] {
            assert!(!rows.contains(content), "{rows}");
        }
    }

    #[tokio::test]
    async fn restricted_workspaces_unknown_projects_and_bad_input_are_refused() {
        let f = fixture("refused", false).await;
        let mut unknown = request(&f, &[]);
        unknown.project_id = "nope".into();
        assert!(preview(&f.studio, &f.ai, unknown, script()).await.is_err());
        for path in ["../ai.sqlite3", "C:/Windows/win.ini", ".git/config"] {
            assert!(
                preview(&f.studio, &f.ai, request(&f, &[path]), script())
                    .await
                    .is_err(),
                "{path}"
            );
        }
        let mut long = request(&f, &[]);
        long.prompt = "x".repeat(16385);
        assert!(preview(&f.studio, &f.ai, long, script()).await.is_err());

        let context = preview(&f.studio, &f.ai, request(&f, &["a.bas"]), script())
            .await
            .unwrap();
        let mut stale = context.clone();
        stale["digest"] = Value::String("0".repeat(64));
        assert!(consent(&f, &stale).await.is_err());
        let done = consent(&f, &context).await.unwrap();
        assert!(text(&done, "text").contains("denied"), "{done}");
        assert_eq!(
            std::fs::read_to_string(f.project.join("a.bas")).unwrap(),
            SOURCE
        );
        assert!(consent(&f, &context).await.is_err(), "replay");

        let again = preview(&f.studio, &f.ai, request(&f, &[]), simulated_script())
            .await
            .unwrap();
        cancel(
            &f.studio,
            &f.ai,
            AiCancelRequest {
                session_id: String::new(),
            },
        )
        .await
        .unwrap();
        assert!(consent(&f, &again).await.is_err());
    }

    async fn set_trust(f: &Fixture, trust: WorkspaceTrust) {
        f.studio.store.set_trust(WORKSPACE, trust).await.unwrap();
    }

    async fn open_sessions(f: &Fixture) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM ai_sessions WHERE ended_at IS NULL")
            .fetch_one(f.studio.store.pool_handle())
            .await
            .unwrap()
    }

    fn allow(session_id: &str) -> AiToolDecisionRequest {
        AiToolDecisionRequest {
            session_id: session_id.into(),
            tool_call_id: "t1".into(),
            decision: "approved".into(),
        }
    }

    #[test]
    fn only_the_main_window_is_served() {
        assert!(main_label("main").is_ok());
        for label in ["", "Main", "main ", "other"] {
            assert!(main_label(label).is_err(), "{label:?}");
        }
    }

    #[tokio::test]
    async fn trust_revoked_midway_stops_the_tool_and_the_write() {
        let f = fixture("revoked", true).await;
        let file = f.project.join("a.bas");

        let context = preview(&f.studio, &f.ai, request(&f, &[]), script())
            .await
            .unwrap();
        let tool = consent(&f, &context).await.unwrap();
        set_trust(&f, WorkspaceTrust::Restricted).await;
        let done = tool_decide(&f.studio, &f.ai, allow(&text(&tool, "sessionId")))
            .await
            .unwrap();
        assert!(text(&done, "text").contains("denied"), "{done}");

        set_trust(&f, WorkspaceTrust::Trusted).await;
        let context = preview(&f.studio, &f.ai, request(&f, &[]), script())
            .await
            .unwrap();
        let tool = consent(&f, &context).await.unwrap();
        let session_id = text(&tool, "sessionId");
        assert!(
            tool_decide(&f.studio, &f.ai, allow("someone-else"))
                .await
                .is_err()
        );
        let diff = tool_decide(&f.studio, &f.ai, allow(&session_id))
            .await
            .unwrap();
        let proposal_id = text(&diff["proposal"], "proposalId");
        proposal_decide(
            &f.studio,
            &f.ai,
            AiProposalDecisionRequest {
                session_id: session_id.clone(),
                proposal_id: proposal_id.clone(),
                digest: text(&diff, "digest"),
                decision: "approved".into(),
            },
        )
        .await
        .unwrap();
        set_trust(&f, WorkspaceTrust::Restricted).await;
        let apply = AiProposalApplyRequest {
            session_id,
            proposal_id,
        };
        assert!(proposal_apply(&f.studio, &f.ai, apply).await.is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SOURCE);
    }

    #[tokio::test]
    async fn a_provider_failure_ends_the_session() {
        let f = fixture("failure", true).await;
        let context = preview(&f.studio, &f.ai, request(&f, &[]), Vec::new())
            .await
            .unwrap();
        assert!(consent(&f, &context).await.is_err());
        assert_eq!(open_sessions(&f).await, 0);
        assert!(
            preview(&f.studio, &f.ai, request(&f, &[]), simulated_script())
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn the_git_diff_is_redacted_and_withholds_sensitive_files() {
        let f = fixture("gitdiff", false).await;
        let git = |args: &[&str]| {
            let done = std::process::Command::new(r"C:\Program Files\Git\cmd\git.exe")
                .args(args)
                .current_dir(&f.project)
                .output()
                .unwrap();
            assert!(done.status.success(), "git {args:?}");
        };
        std::fs::write(f.project.join(".env"), "A=1\n").unwrap();
        git(&["init", "-q"]);
        git(&["add", "-A"]);
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "-qm",
            "base",
        ]);
        let token = "sk-abcdefghijklmnopqrstuvwxyz0123456789";
        std::fs::write(f.project.join("a.bas"), format!("diff_marker {token}\n")).unwrap();
        std::fs::write(f.project.join(".env"), "A=env_marker\n").unwrap();

        let mut wanted = request(&f, &[]);
        wanted.include_git_diff = true;
        let context = preview(&f.studio, &f.ai, wanted, simulated_script())
            .await
            .unwrap();
        let shown = context["entries"].to_string();
        assert!(shown.contains("diff_marker"), "{shown}");
        assert!(!shown.contains(token), "{shown}");
        assert!(!shown.contains("env_marker"), "{shown}");
    }

    /// Trust alone is not enough to write, exactly as for an editor save.
    #[tokio::test]
    async fn apply_needs_a_live_write_grant() {
        let f = fixture("grant", true).await;
        let file = f.project.join("a.bas");
        let context = preview(&f.studio, &f.ai, request(&f, &[]), script())
            .await
            .unwrap();
        let tool = consent(&f, &context).await.unwrap();
        let session_id = text(&tool, "sessionId");
        let diff = tool_decide(&f.studio, &f.ai, allow(&session_id))
            .await
            .unwrap();
        let proposal_id = text(&diff["proposal"], "proposalId");
        proposal_decide(
            &f.studio,
            &f.ai,
            AiProposalDecisionRequest {
                session_id: session_id.clone(),
                proposal_id: proposal_id.clone(),
                digest: text(&diff, "digest"),
                decision: "approved".into(),
            },
        )
        .await
        .unwrap();
        let apply = AiProposalApplyRequest {
            session_id,
            proposal_id,
        };

        revoke(&f.studio.store).await;
        let refused = proposal_apply(&f.studio, &f.ai, apply.clone()).await;
        assert!(refused.unwrap_err().contains("not active"));
        grant(&f.studio.store, -60).await;
        assert!(
            proposal_apply(&f.studio, &f.ai, apply.clone())
                .await
                .is_err(),
            "expired"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SOURCE);

        grant(&f.studio.store, 600).await;
        proposal_apply(&f.studio, &f.ai, apply).await.unwrap();
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("marker_7f3 = 2")
        );
    }
}
