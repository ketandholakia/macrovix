//! Test-only build-owning process helper for F1-R4 actual in-flight OS crash/restart qualification.
//! Never packaged or exposed as a production capability.

use macrovix_database::{Store, sqlx};
use macrovix_execution_manager::csharp_build::{
    BuildProcessObserver, CSharpBuildPreviewRequest, CSharpBuildService,
};
use macrovix_execution_manager::external_worker::{
    WatchdogBinding, WatchdogConfig, WatchdogSubject, WorkerTerminationWitness,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

struct CrashHelperObserver {
    pool: sqlx::SqlitePool,
    db_path: PathBuf,
    build_id: String,
    ready_file: PathBuf,
    rt: tokio::runtime::Handle,
    step_seq: AtomicU64,
}

impl BuildProcessObserver for CrashHelperObserver {
    fn watchdog_config_for_step(&self, step: &str) -> Result<Option<WatchdogConfig>, String> {
        let exe = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("macrovix-job-watchdog.exe"))
            .ok_or_else(|| "cannot resolve macrovix-job-watchdog.exe".to_string())?;
        let expected_sha256 = macrovix_execution_manager::external_worker::sha256_hex_file(&exe)?;
        let seq = self.step_seq.fetch_add(1, Ordering::AcqRel) + 1;
        Ok(Some(WatchdogConfig {
            executable: exe,
            expected_sha256,
            subject: WatchdogSubject::Build {
                build_id: self.build_id.clone(),
                step: step.to_string(),
            },
            containment_instance_id: format!("cnt_{}_{}_{}", self.build_id, step, seq),
            db_path: self.db_path.clone(),
        }))
    }

    fn on_worker_spawned(
        &mut self,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
    ) -> Result<(), String> {
        self.on_worker_spawned_with_watchdog(step, root_pid, creation_time_100ns, None)
    }

    fn on_worker_spawned_with_watchdog(
        &mut self,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
        watchdog: Option<&WatchdogBinding>,
    ) -> Result<(), String> {
        let pool = self.pool.clone();
        let build_id = self.build_id.clone();
        let step_owned = step.to_string();
        let cid = watchdog.map(|w| w.containment_instance_id.clone());
        let wd_pid = watchdog.map(|w| i64::from(w.watchdog_pid));
        let wd_ctime = watchdog.map(|w| w.watchdog_creation_time_100ns as i64);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        self.rt.block_on(async move {
            sqlx::query(
                "INSERT INTO build_process_witnesses(
                    build_id, step, root_pid, creation_time_100ns, containment_kind,
                    containment_instance_id, watchdog_pid, watchdog_creation_time_100ns, observed_at
                 ) VALUES (?, ?, ?, ?, 'windows_job_object_kill_on_close', ?, ?, ?, ?)",
            )
            .bind(&build_id)
            .bind(&step_owned)
            .bind(i64::from(root_pid))
            .bind(creation_time_100ns as i64)
            .bind(cid)
            .bind(wd_pid)
            .bind(wd_ctime)
            .bind(now)
            .execute(&pool)
            .await
            .map_err(|e| format!("insert witness: {e}"))?;
            Ok::<(), String>(())
        })?;
        // Publish atomically (sibling temporary file + rename) so the parent test can never
        // read an empty or partially written readiness file.
        let mut staged_ready = self.ready_file.as_os_str().to_os_string();
        staged_ready.push(format!(".{}.tmp", std::process::id()));
        let _ = std::fs::write(
            &staged_ready,
            format!(
                "{{\"buildId\":\"{}\",\"step\":\"{}\",\"rootPid\":{},\"creationTime100ns\":{}}}",
                self.build_id, step, root_pid, creation_time_100ns
            ),
        );
        let _ = std::fs::rename(&staged_ready, &self.ready_file);
        // Hold briefly so parent can abruptly terminate this build-owning process mid-flight
        std::thread::sleep(std::time::Duration::from_secs(10));
        Ok(())
    }

    fn on_worker_exited(&mut self, _: &str, _: &WorkerTerminationWitness) {}
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 8 {
        eprintln!(
            "usage: f1_crash_owner_helper <db> <proj_dir> <staging_base> <proj_id> <build_id> <grant_id> <ready_file>"
        );
        std::process::exit(2);
    }
    let db_path = PathBuf::from(&args[1]);
    let proj_dir = PathBuf::from(&args[2]);
    let staging_base = PathBuf::from(&args[3]);
    let proj_id = args[4].clone();
    let build_id = args[5].clone();
    let grant_id: i64 = args[6].parse().expect("grant_id");
    let ready_file = PathBuf::from(&args[7]);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async move {
        let store = Store::open(&db_path).await.unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        let svc = CSharpBuildService::default();
        let prev = svc
            .prepare_preview(
                &proj_dir,
                &CSharpBuildPreviewRequest {
                    actor: "studio-broker".into(),
                    workspace_id: "studio-local".into(),
                    project_id: proj_id.clone(),
                    build_id: build_id.clone(),
                    assembly_name: "CrashApp".into(),
                    target_framework: "net10.0".into(),
                    source_rel_paths: vec!["src/Program.cs".into()],
                    timeout_ms: 25_000,
                    now_epoch_ms: now,
                },
            )
            .unwrap();
        let consent_id = format!("bcons_{}", prev.preview_id);
        sqlx::query(
            "INSERT INTO build_consents(consent_id, actor, workspace_id, project_id, grant_id, assembly_name, target_framework, source_revision, csproj_sha256, dotnet_sha256, issued_at, expires_at, consumed_at, consumed_build_id)
             VALUES (?, 'studio-broker', 'studio-local', ?, ?, ?, 'net10.0', ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&consent_id)
        .bind(&proj_id)
        .bind(grant_id)
        .bind(&prev.assembly_name)
        .bind(&prev.source_revision)
        .bind(&prev.csproj_sha256)
        .bind(&prev.dotnet_sha256)
        .bind(now)
        .bind(prev.expires_at_epoch_ms)
        .bind(now)
        .bind(&build_id)
        .execute(store.pool_handle())
        .await
        .unwrap();

        sqlx::query(
            "INSERT INTO build_runs(build_id, actor, workspace_id, project_id, grant_id, consent_id, assembly_name, target_framework, source_revision, csproj_sha256, staging_dir_name, lifecycle, created_at, updated_at)
             VALUES (?, 'studio-broker', 'studio-local', ?, ?, ?, ?, 'net10.0', ?, ?, ?, 'running', ?, ?)",
        )
        .bind(&build_id)
        .bind(&proj_id)
        .bind(grant_id)
        .bind(&consent_id)
        .bind(&prev.assembly_name)
        .bind(&prev.source_revision)
        .bind(&prev.csproj_sha256)
        .bind(&prev.staging_dir_name)
        .bind(now)
        .bind(now)
        .execute(store.pool_handle())
        .await
        .unwrap();

        let mut observer = CrashHelperObserver {
            pool: store.pool_handle().clone(),
            db_path: db_path.clone(),
            build_id: build_id.clone(),
            ready_file,
            rt: tokio::runtime::Handle::current(),
            step_seq: AtomicU64::new(0),
        };
        let _ = tokio::task::spawn_blocking(move || {
            let cancel = AtomicBool::new(false);
            svc.execute_build_with_observer(
                &proj_dir,
                &staging_base,
                &prev,
                "studio-broker",
                "studio-local",
                true,
                now,
                &cancel,
                &mut observer,
            )
        })
        .await;
    });
}
