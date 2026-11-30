//! Local development helper: issues the trusted-workspace elevation plus a
//! `workbench_write` grant for the Studio's local workspace into the given
//! application database. This is the operator-equivalent action that the
//! acceptance harness performs against a disposable `MACROVIX_DATA_DIR` state
//! directory; it never targets a production database automatically.
//!
//! Usage: cargo run -p macrovix-workbench --example issue_local_grant -- <db-path> [hours]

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
    let hours: u64 = arguments
        .next()
        .map(|value| value.parse().expect("hours"))
        .unwrap_or(8);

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
        store
            .set_trust(WORKSPACE, WorkspaceTrust::Trusted)
            .await
            .expect("elevate workspace trust");
        let id = store
            .issue_grant(
                BROKER_ACTOR,
                WORKSPACE,
                Scope::WorkbenchWrite,
                SystemTime::now() + Duration::from_secs(hours * 3600),
            )
            .await
            .expect("issue the workbench_write grant");
        println!("grant {id} issued to {BROKER_ACTOR}/{WORKSPACE} for {hours}h");
        store.close().await;
    });
}
