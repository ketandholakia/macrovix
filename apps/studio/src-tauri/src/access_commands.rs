//! Workspace trust and write access (`F-05`, Gate 7, ACL 58 -> 61). Granting is
//! confirmed in a Windows box shown from here, which page script cannot click.
//! It issues only `workbench_write`; running, building, debugging and connecting
//! keep their own grants.

use crate::{BROKER_ACTOR, Studio, WORKSPACE, workbench_commands};
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::{AccessGrantRequest, WorkspaceAccess};
use macrovix_security::Scope;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{State, WebviewWindow};
use tokio::sync::Mutex;

const UNAVAILABLE: &str = "Workspace state is unavailable.";

/// One confirmation box at a time.
#[derive(Default)]
pub(crate) struct AccessSlot(Mutex<()>);

async fn access(studio: &Studio) -> Result<WorkspaceAccess, String> {
    workbench_commands::authorize_workbench(studio, false).await?;
    let trusted = studio
        .store
        .trust(WORKSPACE)
        .await
        .map_err(|_| UNAVAILABLE)?
        == WorkspaceTrust::Trusted;
    let grant = studio
        .store
        .active_grant(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::WorkbenchWrite,
            SystemTime::now(),
        )
        .await
        .map_err(|_| UNAVAILABLE)?;
    // Without trust a grant gives nothing, so it is not reported.
    let write_expires_at = grant
        .filter(|_| trusted)
        .and_then(|grant| grant.expires_at.duration_since(UNIX_EPOCH).ok())
        .and_then(|since| u32::try_from(since.as_secs()).ok())
        .unwrap_or(0);
    Ok(WorkspaceAccess {
        trusted,
        write_expires_at,
    })
}

fn question(hours: u32) -> String {
    format!(
        "Allow MacroVix Studio to change files for {hours} hour(s)?\n\n\
         This trusts the workspace, which holds every project, including imported ones:\n\
         - create, save, rename, delete and import\n\
         - apply AI changes you approve, and let AI tools read project files\n\
         - stage and commit with Git, with their own previews\n\n\
         It does not allow running, building, debugging or connecting.\n\
         Trust stays until you revoke it."
    )
}

async fn grant(
    studio: &Studio,
    slot: &AccessSlot,
    args: AccessGrantRequest,
    confirm: impl AsyncFnOnce(String) -> bool,
) -> Result<WorkspaceAccess, String> {
    let hours = args.hours;
    if hours != 1 && hours != 8 {
        return Err("Write access lasts 1 or 8 hours.".into());
    }
    workbench_commands::authorize_workbench(studio, false).await?;
    let _only = slot
        .0
        .try_lock()
        .map_err(|_| "A confirmation is already open.")?;
    if !confirm(question(hours)).await {
        return Err("Access was not granted.".into());
    }
    let failed = |_| "Access could not be granted.".to_string();
    // A shorter choice must not leave a longer grant behind.
    studio
        .store
        .revoke_grants(BROKER_ACTOR, WORKSPACE, Scope::WorkbenchWrite)
        .await
        .map_err(failed)?;
    studio
        .store
        .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
        .await
        .map_err(failed)?;
    studio
        .store
        .issue_grant(
            BROKER_ACTOR,
            WORKSPACE,
            Scope::WorkbenchWrite,
            SystemTime::now() + Duration::from_secs(u64::from(hours) * 3600),
        )
        .await
        .map_err(failed)?;
    access(studio).await
}

/// Needs no confirmation: it only takes permission away.
async fn revoke(studio: &Studio) -> Result<WorkspaceAccess, String> {
    workbench_commands::authorize_workbench(studio, false).await?;
    let failed = |_| "Access could not be revoked.".to_string();
    // Restrict first, so a later failure still leaves everything refused.
    studio
        .store
        .set_trust(WORKSPACE, WorkspaceTrust::Restricted)
        .await
        .map_err(failed)?;
    // Every kind, so trusting again revives nothing.
    for scope in [
        Scope::ConnectReadOnly,
        Scope::WorkbenchWrite,
        Scope::ExecuteMock,
        Scope::ExecuteRuntime,
        Scope::BuildWorkspace,
        Scope::DebugExternal,
    ] {
        studio
            .store
            .revoke_grants(BROKER_ACTOR, WORKSPACE, scope)
            .await
            .map_err(failed)?;
    }
    access(studio).await
}

fn message_box(owner: isize, text: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW,
    };
    let wide = |value: &str| -> Vec<u16> { value.encode_utf16().chain([0]).collect() };
    let (text, title) = (wide(text), wide("MacroVix Studio"));
    // SAFETY: both strings are NUL-terminated and outlive the call, and the
    // owner is the live main window's handle.
    let answer = unsafe {
        MessageBoxW(
            owner as _,
            text.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    answer == IDYES
}

/// Debug builds only, like `MACROVIX_DATA_DIR`: a file holding `accept` or
/// `decline` answers for the operator in the real-window acceptance. Compiled
/// out of release builds.
#[cfg(debug_assertions)]
fn stand_in() -> Option<bool> {
    let path = std::env::var_os("MACROVIX_CONFIRM")?;
    Some(std::fs::read_to_string(path).is_ok_and(|answer| answer.trim() == "accept"))
}

async fn ask(owner: isize, text: String) -> bool {
    #[cfg(debug_assertions)]
    if let Some(answer) = stand_in() {
        return answer;
    }
    tauri::async_runtime::spawn_blocking(move || message_box(owner, &text))
        .await
        .unwrap_or(false)
}

fn main_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Access can be changed only in the main Studio window.".into())
    }
}

#[tauri::command]
pub(crate) async fn workspace_access_get(
    window: WebviewWindow,
    studio: State<'_, Studio>,
) -> Result<WorkspaceAccess, String> {
    main_window(&window)?;
    access(&studio).await
}

#[tauri::command]
pub(crate) async fn workspace_access_grant(
    window: WebviewWindow,
    studio: State<'_, Studio>,
    slot: State<'_, AccessSlot>,
    args: AccessGrantRequest,
) -> Result<WorkspaceAccess, String> {
    main_window(&window)?;
    let owner = window
        .hwnd()
        .map_err(|_| "The confirmation could not be shown.")?
        .0 as isize;
    grant(&studio, &slot, args, async |text| ask(owner, text).await).await
}

#[tauri::command]
pub(crate) async fn workspace_access_revoke(
    window: WebviewWindow,
    studio: State<'_, Studio>,
) -> Result<WorkspaceAccess, String> {
    main_window(&window)?;
    revoke(&studio).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_database::Store;

    async fn studio(tag: &str) -> Studio {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!("mvx-access-{tag}-{nanos}"));
        std::fs::create_dir_all(&directory).unwrap();
        let store = Store::open(&directory.join("access.sqlite3"))
            .await
            .unwrap();
        store.ensure_workspace(WORKSPACE, &directory).await.unwrap();
        Studio {
            store,
            data_directory: directory,
            mock: Mutex::new(None),
            capabilities: Mutex::new(Default::default()),
            workbench_services: Mutex::new(Default::default()),
            gate_log: None,
            gate_sequence: Default::default(),
            language_indexes: Default::default(),
            execution_state: Default::default(),
        }
    }

    async fn allow(studio: &Studio, hours: u32, answer: bool) -> Result<WorkspaceAccess, String> {
        let args = AccessGrantRequest { hours };
        grant(studio, &AccessSlot::default(), args, async |_| answer).await
    }

    async fn live(studio: &Studio, scope: Scope) -> bool {
        studio
            .store
            .active_grant(BROKER_ACTOR, WORKSPACE, scope, SystemTime::now())
            .await
            .unwrap()
            .is_some()
    }

    async fn can_write(studio: &Studio) -> bool {
        workbench_commands::authorize_workbench(studio, true)
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn only_a_confirmed_grant_allows_writing_and_only_writing() {
        let studio = studio("grant").await;
        assert!(!access(&studio).await.unwrap().trusted);
        assert!(!can_write(&studio).await);
        assert!(allow(&studio, 8, false).await.is_err(), "declined");
        assert!(allow(&studio, 24, true).await.is_err(), "too long");
        assert!(!access(&studio).await.unwrap().trusted);

        let long = allow(&studio, 8, true).await.unwrap();
        assert!(long.trusted && can_write(&studio).await);
        for scope in [
            Scope::ConnectReadOnly,
            Scope::ExecuteMock,
            Scope::ExecuteRuntime,
            Scope::BuildWorkspace,
            Scope::DebugExternal,
        ] {
            assert!(!live(&studio, scope).await, "{}", scope.as_str());
        }
        // Choosing less replaces the longer grant.
        let short = allow(&studio, 1, true).await.unwrap();
        assert!(short.write_expires_at + 3600 < long.write_expires_at);
    }

    #[tokio::test]
    async fn revoking_removes_every_grant() {
        let studio = studio("revoke").await;
        allow(&studio, 8, true).await.unwrap();
        let later = SystemTime::now() + Duration::from_secs(600);
        studio
            .store
            .issue_grant(BROKER_ACTOR, WORKSPACE, Scope::BuildWorkspace, later)
            .await
            .unwrap();
        let after = revoke(&studio).await.unwrap();
        assert!(!after.trusted && after.write_expires_at == 0);
        assert!(!can_write(&studio).await);
        assert!(!live(&studio, Scope::BuildWorkspace).await);
        allow(&studio, 1, true).await.unwrap();
        assert!(!live(&studio, Scope::BuildWorkspace).await, "revived");
    }

    #[tokio::test]
    async fn a_second_confirmation_is_refused_while_one_is_open() {
        let studio = studio("busy").await;
        let slot = AccessSlot::default();
        let _open = slot.0.lock().await;
        let args = AccessGrantRequest { hours: 8 };
        let error = grant(&studio, &slot, args, async |_| true).await;
        assert!(error.unwrap_err().contains("already open"));
    }
}
