//! Local development helper: issues the trusted-workspace elevation plus a
//! `workbench_write` grant for the Studio's local workspace into the given
//! application database. This is the operator-equivalent action that the
//! acceptance harness performs against a disposable `MACROVIX_DATA_DIR` state
//! directory; it never targets a production database automatically.
//!
//! Usage: cargo run -p macrovix-workbench --example issue_local_grant -- <db-path> [hours|revoke|expired]

use macrovix_database::Store;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_security::Scope;
use std::time::{Duration, SystemTime};

const WORKSPACE: &str = "studio-local";
const BROKER_ACTOR: &str = "studio-broker";

fn main() {
    let mut arguments = std::env::args().skip(1);
    let database_path = arguments
        .next()
        .expect("usage: issue_local_grant <db-path> [hours]");
    let action = arguments.next().unwrap_or_else(|| "8".to_string());
    let scope_arg = arguments
        .next()
        .unwrap_or_else(|| "workbench_write".to_string());
    let scope = match scope_arg.as_str() {
        "workbench_write" => Scope::WorkbenchWrite,
        "execute_mock" => Scope::ExecuteMock,
        "execute_runtime" => Scope::ExecuteRuntime,
        "build_workspace" => Scope::BuildWorkspace,
        "debug_external" => Scope::DebugExternal,
        other => panic!("unsupported grant scope: {other}"),
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async move {
        let store = Store::open(std::path::Path::new(&database_path))
            .await
            .expect("open the studio database");
        let known = store
            .workspace_known(WORKSPACE)
            .await
            .expect("workspace state");
        if !known {
            store
                .register_workspace(WORKSPACE, std::path::Path::new(&database_path))
                .await
                .expect("register the workspace");
        }
        if action == "restrict" {
            store
                .set_trust(WORKSPACE, WorkspaceTrust::Restricted)
                .await
                .expect("restrict workspace trust");
            println!("restricted workspace trust for {WORKSPACE}");
            store.close().await;
            return;
        }
        if action == "revoke" {
            let count = store
                .revoke_grants(BROKER_ACTOR, WORKSPACE, scope)
                .await
                .expect("revoke grants");
            println!("revoked {count} {scope_arg} grant(s) for the local acceptance database");
            store.close().await;
            return;
        }
        store
            .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
            .await
            .expect("elevate workspace trust");
        let expires_at = if action == "expired" {
            SystemTime::UNIX_EPOCH + Duration::from_secs(1)
        } else {
            let hours = action
                .parse::<u64>()
                .expect("hours, revoke, expired, or restrict");
            SystemTime::now() + Duration::from_secs(hours * 3600)
        };
        let id = store
            .issue_grant(BROKER_ACTOR, WORKSPACE, scope, expires_at)
            .await
            .expect("issue grant");
        println!("grant {id} ({scope_arg}) issued to {BROKER_ACTOR}/{WORKSPACE} action={action}");
        store.close().await;
    });
}
