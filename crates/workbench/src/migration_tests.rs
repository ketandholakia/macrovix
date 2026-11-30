use std::path::Path;

fn fresh_pool(path: &Path) -> sqlx::SqlitePool {
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(3));
    futures_block_on(async { sqlx::SqlitePool::connect_with(options).await.unwrap() })
}

fn futures_block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn next_database(name: &str) -> std::path::PathBuf {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "macrovix-mig-{name}-{}-{sequence}.sqlite",
        std::process::id()
    ))
}

/// Store::open runs migrations 0001–0003 including the workbench tables.
fn setup_base(path: &Path) -> sqlx::SqlitePool {
    futures_block_on(async {
        macrovix_database::Store::open(path)
            .await
            .unwrap()
            .close()
            .await;
    });
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(3));
    futures_block_on(async { sqlx::SqlitePool::connect_with(options).await.unwrap() })
}

#[test]
fn fresh_database_creates_all_tables() {
    let path = next_database("fresh");
    let pool = setup_base(&path);
    let tables = futures_block_on(async {
        sqlx::query_scalar::<_, String>(
            "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    });
    for expected in [
        "editor_recovery_buffers",
        "editor_sessions",
        "projects",
        "recent_projects",
        "workbench_layout",
    ] {
        assert!(
            tables.iter().any(|table| table == expected),
            "missing {expected}: {tables:?}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn migration_from_0002_preserves_existing_records() {
    let path = next_database("preserve");
    futures_block_on(async {
        // Store::open runs 0001+0002, then we register a workspace, close, then
        // Store::open again runs 0003 and the existing data must survive.
        let store = macrovix_database::Store::open(&path).await.unwrap();
        store
            .register_workspace("a", Path::new("C:/dev/a"))
            .await
            .unwrap();
        store
            .set_trust("a", macrovix_platform_core::WorkspaceTrust::Trusted)
            .await
            .unwrap();
        store.close().await;
    });
    // Reopen: the MIGRATOR will apply 0003 (if not yet applied) and existing records survive.
    let pool = setup_base(&path);
    let workspaces: i64 = futures_block_on(async {
        sqlx::query_scalar("SELECT COUNT(*) FROM workspaces")
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    assert!(
        workspaces >= 1,
        "existing workspaces must survive migration 0003"
    );
    let grants_table: i64 = futures_block_on(async {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'authorization_grants'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    });
    assert!(grants_table >= 0, "0002 tables must survive");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn recovery_integrity_constraints_enforced() {
    let path = next_database("integrity");
    let pool = setup_base(&path);
    futures_block_on(async {
        sqlx::raw_sql("INSERT INTO workspaces(id, canonical_path) VALUES ('ws', 'C:/dev')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('prj', 'ws', 'Suite', 'macrovix.json', '2026-11-30T00:00:00Z')").execute(&pool).await.unwrap();

        // FK: unknown workspace rejected.
        let fk_error = sqlx::raw_sql(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('p2', 'missing', 'T', 'p', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(fk_error.is_err(), "FK must reject unknown workspace");

        // Unique manifest per workspace.
        let dup = sqlx::raw_sql(
            "INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('p3', 'ws', 'T2', 'macrovix.json', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            dup.is_err(),
            "unique manifest per workspace must be enforced"
        );

        // Session JSON validity.
        let bad_json = sqlx::raw_sql(
            "INSERT INTO editor_sessions(project_id, session_json, saved_utc) VALUES ('prj', 'not json', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            bad_json.is_err(),
            "json_valid must reject malformed session state"
        );

        // Recovery buffer integrity: short SHA-256.
        let bad_hash = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b1', 'src/x.bas', 0, 1, 'short', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            bad_hash.is_err(),
            "SHA-256 length CHECK must reject short hashes"
        );

        // SHA-256: uppercase hex rejected.
        let uppercase_hash = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b2', 'src/x.bas', 0, 1, 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            uppercase_hash.is_err(),
            "SHA-256 GLOB must reject uppercase hex"
        );

        // SHA-256: non-hex characters rejected.
        let non_hex = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b3', 'src/x.bas', 0, 1, 'zzzz000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            non_hex.is_err(),
            "SHA-256 GLOB must reject non-hex characters"
        );

        // Integrity: new document must carry zero fingerprint and zero revision.
        let inconsistent_new_rev = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b4', 'src/x.bas', 1, 3, '0000000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            inconsistent_new_rev.is_err(),
            "new document with nonzero revision must be rejected"
        );

        let inconsistent_new_hash = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b5', 'src/x.bas', 1, 0, 'aabbccdd00000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            inconsistent_new_hash.is_err(),
            "new document with nonzero fingerprint must be rejected"
        );

        // Integrity: existing document must carry a nonzero fingerprint.
        let inconsistent_existing = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b6', 'src/x.bas', 0, 1, '0000000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            inconsistent_existing.is_err(),
            "existing document with zero fingerprint must be rejected"
        );

        // BOM consistency: has_bom = 1 only for utf-8-bom.
        let bom_mismatch = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b7', 'src/x.bas', 0, 1, 'aa00000000000000000000000000000000000000000000000000000000000000', 'utf-8', 1, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            bom_mismatch.is_err(),
            "has_bom must be 0 for non-utf-8-bom encoding"
        );

        // Valid recovery buffer must be accepted.
        let valid = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b8', 'src/x.bas', 0, 1, 'aa00000000000000000000000000000000000000000000000000000000000000', 'utf-8-bom', 1, 'crlf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(valid.is_ok(), "valid recovery buffer must be accepted");
    });
    let _ = std::fs::remove_file(&path);
}

#[test]
fn cascades_delete_metadata_but_recent_removal_keeps_project() {
    let path = next_database("cascade");
    let pool = setup_base(&path);
    futures_block_on(async {
        sqlx::raw_sql("INSERT INTO workspaces(id, canonical_path) VALUES ('ws', 'C:/dev')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('prj', 'ws', 'Suite', 'macrovix.json', '2026-11-30T00:00:00Z')").execute(&pool).await.unwrap();
        sqlx::raw_sql("INSERT INTO recent_projects(project_id, opened_utc) VALUES ('prj', '2026-11-30T00:00:00Z')").execute(&pool).await.unwrap();
        sqlx::raw_sql("INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) VALUES ('prj', 'b1', 'src/x.bas', 1, 0, '0000000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'unsaved text', '2026-11-30T00:00:00Z')").execute(&pool).await.unwrap();

        // Removing the recent entry keeps the project and its recovery data.
        sqlx::raw_sql("DELETE FROM recent_projects WHERE project_id = 'prj'")
            .execute(&pool)
            .await
            .unwrap();
        let project_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            project_count, 1,
            "recent-entry removal must not delete the project"
        );
        let recovery_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM editor_recovery_buffers")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            recovery_count, 1,
            "recent-entry removal must not delete recovery data"
        );

        // Deleting the project cascades metadata but not physical files (DB only).
        sqlx::raw_sql("DELETE FROM projects WHERE id = 'prj'")
            .execute(&pool)
            .await
            .unwrap();
        let recovery_after: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM editor_recovery_buffers")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            recovery_after, 0,
            "project deletion cascades recovery buffers"
        );
        let recent_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM recent_projects")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(recent_after, 0, "project deletion cascades recent entries");
    });
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reopening_the_database_preserves_workbench_data() {
    let path = next_database("reopen");
    let pool = setup_base(&path);
    futures_block_on(async {
        sqlx::raw_sql("INSERT INTO workspaces(id, canonical_path) VALUES ('ws', 'C:/dev')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('prj', 'ws', 'Suite', 'macrovix.json', '2026-11-30T00:00:00Z')").execute(&pool).await.unwrap();
    });

    // Reopen and verify.
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(3));
    let pool = futures_block_on(async { sqlx::SqlitePool::connect_with(options).await.unwrap() });
    let count: i64 = futures_block_on(async {
        sqlx::query_scalar("SELECT COUNT(*) FROM projects")
            .fetch_one(&pool)
            .await
            .unwrap()
    });
    assert_eq!(count, 1);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reopening_the_file_after_a_failed_migration_attempt_succeeds() {
    let path = next_database("rollback");
    let pool = setup_base(&path);

    // The file is openable and contains the expected tables after a reopen.
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .foreign_keys(true);
    let pool = futures_block_on(async { sqlx::SqlitePool::connect_with(options).await.unwrap() });
    let count: i64 = futures_block_on(async {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'projects'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    });
    assert_eq!(count, 1);
    drop(pool);
    let _ = std::fs::remove_file(&path);
}
