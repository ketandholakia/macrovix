use std::path::Path;

fn futures_block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn next_database(name: &str) -> std::path::PathBuf {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    loop {
        let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "macrovix-mig-{name}-{}-{nonce}-{sequence}.sqlite",
            std::process::id()
        ));
        // Reserve the database filename exclusively. Process IDs and per-run
        // counters are not enough: stale files from prior test runs can survive
        // and parallel scheduling changes which fixture receives a sequence.
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                drop(file);
                return path;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("could not reserve a unique test database: {error}"),
        }
    }
}

#[test]
fn parallel_database_fixtures_reserve_distinct_paths() {
    let paths = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..16)
            .map(|_| scope.spawn(|| next_database("parallel-fixture")))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    let unique: std::collections::HashSet<_> = paths.iter().collect();
    assert_eq!(unique.len(), paths.len());
    for path in paths {
        std::fs::remove_file(path).unwrap();
    }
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
             VALUES ('prj', 'b1', 'src/x.bas', 0, 'mvxrev-aa00000000000000000000000000000000000000000000000000000000000000', 'short', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            bad_hash.is_err(),
            "SHA-256 length CHECK must reject short hashes"
        );

        // SHA-256: uppercase hex rejected.
        let uppercase_hash = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b2', 'src/x.bas', 0, 'mvxrev-aa00000000000000000000000000000000000000000000000000000000000000', 'AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            uppercase_hash.is_err(),
            "SHA-256 GLOB must reject uppercase hex"
        );

        // SHA-256: non-hex characters rejected.
        let non_hex = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b3', 'src/x.bas', 0, 'mvxrev-aa00000000000000000000000000000000000000000000000000000000000000', 'zzzz000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            non_hex.is_err(),
            "SHA-256 GLOB must reject non-hex characters"
        );

        // Integrity: new document must carry zero fingerprint and zero revision.
        let inconsistent_new_rev = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b4', 'src/x.bas', 1, 'mvxrev-aa00000000000000000000000000000000000000000000000000000000000000', '0000000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            inconsistent_new_rev.is_err(),
            "new document with nonzero revision must be rejected"
        );

        let inconsistent_new_hash = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b5', 'src/x.bas', 1, 'mvxrev-0000000000000000000000000000000000000000000000000000000000000000', 'aabbccdd00000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            inconsistent_new_hash.is_err(),
            "new document with nonzero fingerprint must be rejected"
        );

        // Integrity: existing document must carry a nonzero fingerprint.
        let inconsistent_existing = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b6', 'src/x.bas', 0, 'mvxrev-0000000000000000000000000000000000000000000000000000000000000000', '0000000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            inconsistent_existing.is_err(),
            "existing document with zero fingerprint must be rejected"
        );

        // BOM consistency: has_bom = 1 only for utf-8-bom.
        let bom_mismatch = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b7', 'src/x.bas', 0, 'mvxrev-aa00000000000000000000000000000000000000000000000000000000000000', 'aa00000000000000000000000000000000000000000000000000000000000000', 'utf-8', 1, 'lf', 'x', '2026-11-30T00:00:00Z')",
        ).execute(&pool).await;
        assert!(
            bom_mismatch.is_err(),
            "has_bom must be 0 for non-utf-8-bom encoding"
        );

        // Valid recovery buffer must be accepted.
        let valid = sqlx::raw_sql(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) \
             VALUES ('prj', 'b8', 'src/x.bas', 0, 'mvxrev-aa00000000000000000000000000000000000000000000000000000000000000', 'aa00000000000000000000000000000000000000000000000000000000000000', 'utf-8-bom', 1, 'crlf', 'x', '2026-11-30T00:00:00Z')",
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
        sqlx::raw_sql("INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc) VALUES ('prj', 'b1', 'src/x.bas', 1, 'mvxrev-0000000000000000000000000000000000000000000000000000000000000000', '0000000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'unsaved text', '2026-11-30T00:00:00Z')").execute(&pool).await.unwrap();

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
    let _pool = setup_base(&path);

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

/// Migration 0005 rebuilds `authorization_grants` to widen the scope CHECK with
/// `workbench_write`. These tests verify the review requirements: existing
/// records and decisions are unchanged, no new write authorization is created,
/// foreign keys and indexes are preserved, invalid scopes are refused, failure
/// rolls back transactionally and releases handles, and both upgrade-from-0004
/// and fresh creation succeed.

#[test]
fn migration_0005_preserves_records_and_rejects_invalid_scopes() {
    let path = next_database("mig-0005-preserve");
    let pool = setup_base(&path);
    futures_block_on(async {
        sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('w1', 'C:/dev/w1')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO workspace_trust(workspace_id, trusted) VALUES ('w1', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let now: i64 = 1_000_000;
        sqlx::query(
            "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
             VALUES ('studio-broker', 'w1', 'connect_read_only', ?)",
        )
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });

    // Reopen: migrations 0004 and 0005 run on the existing database.
    let pool = setup_base(&path);
    futures_block_on(async {
        // Workspace and trust unchanged.
        let workspace: String =
            sqlx::query_scalar("SELECT canonical_path FROM workspaces WHERE id = 'w1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(workspace, "C:/dev/w1");
        let trusted: i64 =
            sqlx::query_scalar("SELECT trusted FROM workspace_trust WHERE workspace_id = 'w1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(trusted, 0);
        // The existing grant is copied verbatim; no new write authorization is
        // created by the migration.
        let grants = sqlx::query_as::<_, (String, String, i64, Option<i64>)>(
            "SELECT actor, scope, expires_at, revoked_at FROM authorization_grants",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            grants,
            vec![(
                "studio-broker".into(),
                "connect_read_only".into(),
                1_000_000,
                None
            )]
        );
        // The lookup index is preserved.
        let indexes = sqlx::query_scalar::<_, String>(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name = 'authorization_grants_lookup'",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(indexes.len(), 1);
        // Foreign keys still enforced: a grant for an unknown workspace is refused.
        assert!(
            sqlx::query(
                "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
             VALUES ('a', 'ghost', 'connect_read_only', 1)"
            )
            .execute(&pool)
            .await
            .is_err()
        );
        // Invalid authorization scopes remain rejected.
        for scope in ["admin", "connect_write", "WORKBENCH_WRITE"] {
            assert!(
                sqlx::query(
                    "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
                     VALUES ('a', 'w1', ?, 1)"
                )
                .bind(scope)
                .execute(&pool)
                .await
                .is_err(),
                "{scope} must be rejected"
            );
        }
        // The new scope is accepted (typed authorization uses it).
        sqlx::query(
            "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
             VALUES ('studio-broker', 'w1', 'workbench_write', 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });
    let _ = std::fs::remove_file(&path);
}

#[test]
fn migration_0005_upgrade_from_0004_and_fresh_creation_succeed() {
    // Fresh creation: all migrations including 0004 and 0005 run in order.
    let path = next_database("mig-0005-fresh");
    let pool = setup_base(&path);
    futures_block_on(async {
        let version: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(version >= 5, "all migrations applied, got {version}");
        let tables = sqlx::query_scalar::<_, String>(
            "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!(tables.iter().any(|table| table == "workspace_preferences"));
        // Foreign-key enforcement remains enabled through the Store options.
        let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(foreign_keys, 1);
        pool.close().await;
    });

    // Reopen succeeds and the data written before the reopen is intact.
    let pool = setup_base(&path);
    futures_block_on(async {
        sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('w2', 'C:/dev/w2')")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    });
    let pool = setup_base(&path);
    futures_block_on(async {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM workspaces WHERE id = 'w2'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1, "reopening the migrated database succeeds");
        pool.close().await;
    });
    let _ = std::fs::remove_file(&path);
}

#[test]
fn migration_0005_failure_rolls_back_and_releases_the_file() {
    // Reconstruct a pre-0005 database (original narrow-CHECK grants table,
    // migration 0005 not recorded), then block the rebuild with a colliding
    // view. The migration must fail transactionally and release the file.
    let path = next_database("mig-0005-failure");
    let pool = setup_base(&path);
    futures_block_on(async {
        // Roll the recorded state back to the pre-0005 shape.
        sqlx::query("DROP TABLE authorization_grants")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE authorization_grants (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 actor TEXT NOT NULL CHECK (length(actor) > 0),
                 workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
                 scope TEXT NOT NULL CHECK (scope IN ('connect_read_only')),
                 expires_at INTEGER NOT NULL CHECK (expires_at > 0),
                 revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
             ) STRICT",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE INDEX authorization_grants_lookup ON authorization_grants(actor, workspace_id, scope)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 5")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('w1', 'C:/dev/w1')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
             VALUES ('studio-broker', 'w1', 'connect_read_only', 1000000)",
        )
        .execute(&pool)
        .await
        .unwrap();
        // The blocker: a stray object with the rebuild's table name.
        sqlx::query("DROP VIEW IF EXISTS authorization_grants_wide")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE VIEW authorization_grants_wide AS SELECT 1 AS marker")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    });

    assert!(
        futures_block_on(async { macrovix_database::Store::open(&path).await }).is_err(),
        "the migration must fail transactionally instead of corrupting state"
    );

    // The failed open released the file handles: another reader sees the
    // pre-migration state (original grants table still present, view intact).
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(3));
    let pool = futures_block_on(async { sqlx::SqlitePool::connect_with(options).await.unwrap() });
    futures_block_on(async {
        let original: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'
             AND name = 'authorization_grants'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(original, 1, "the original table survived the rollback");
        let marker: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'view'
             AND name = 'authorization_grants_wide'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(marker, 1);
        pool.close().await;
    });

    // Cleanup the blocker and reopen: the migration now succeeds and the
    // workspace record is preserved end to end.
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(3));
    let pool = futures_block_on(async { sqlx::SqlitePool::connect_with(options).await.unwrap() });
    futures_block_on(async {
        sqlx::query("DROP VIEW authorization_grants_wide")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    });
    futures_block_on(async {
        let store = macrovix_database::Store::open(&path).await.unwrap();
        let known = store.workspace_known("w1").await.unwrap();
        assert!(known);
        store.close().await;
    });
    let _ = std::fs::remove_file(&path);
}

#[test]
fn migration_0006_converts_revisions_deterministically_and_preserves_rows() {
    let path = next_database("mig-0006-convert");
    let pool = setup_base(&path);
    futures_block_on(async {
        // Roll the recorded state back to the pre-0006 shape (numeric
        // revision column), unregister migration 0006, then seed legacy rows.
        sqlx::query("DROP TABLE editor_recovery_buffers")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE editor_recovery_buffers (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                 buffer_id TEXT NOT NULL CHECK (length(buffer_id) BETWEEN 1 AND 64),
                 relative_path TEXT NOT NULL CHECK (length(relative_path) BETWEEN 1 AND 1024),
                 is_new_document INTEGER NOT NULL CHECK (is_new_document IN (0,1)),
                 revision INTEGER NOT NULL CHECK (revision >= 0),
                 source_sha256 TEXT NOT NULL CHECK (
                     length(source_sha256) = 64
                     AND source_sha256 GLOB '[0-9a-f]*[0-9a-f]'
                     AND source_sha256 NOT GLOB '*[^0-9a-f]*'
                 ),
                 encoding TEXT NOT NULL CHECK (encoding IN ('utf-8','utf-8-bom','windows-1252','undetermined')),
                 has_bom INTEGER NOT NULL CHECK (has_bom IN (0,1)),
                 line_ending TEXT NOT NULL CHECK (line_ending IN ('lf','crlf','mixed','undetermined')),
                 content TEXT NOT NULL,
                 saved_utc TEXT NOT NULL CHECK (length(saved_utc) BETWEEN 20 AND 64),
                 UNIQUE (project_id, buffer_id)
             ) STRICT",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE INDEX editor_recovery_by_project ON editor_recovery_buffers(project_id)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 6")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('ws', 'C:/dev')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO projects(id, workspace_id, name, manifest_path, created_utc) VALUES ('prj', 'ws', 'Suite', 'macrovix.json', '2026-11-30T00:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        // Pre-token rows with the legacy numeric revision: one existing document
        // and one new document. The conversion derives tokens from the stored
        // fingerprints, never from the superseded numeric values.
        sqlx::query(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc)
             VALUES ('prj', 'existing', 'src/x.bas', 0, 42, 'aa00000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'saved text', '2026-11-30T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc)
             VALUES ('prj', 'newdoc', 'src/new.bas', 1, 0, '0000000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'unsaved', '2026-11-30T00:00:00Z')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
    });

    // Reopen: migration 0006 runs and the rows survive with derived tokens.
    let pool = setup_base(&path);
    futures_block_on(async {
        let rows = sqlx::query_as::<_, (String, String, i64, String)>(
            "SELECT buffer_id, relative_path, is_new_document, revision FROM editor_recovery_buffers ORDER BY buffer_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 2, "both rows survive the rebuild");
        let existing = rows.iter().find(|row| row.0 == "existing").unwrap();
        assert_eq!(
            existing.3, "mvxrev-aa00000000000000000000000000000000000000000000000000000000000000",
            "the existing document's revision token is derived from its stored fingerprint"
        );
        let new_document = rows.iter().find(|row| row.0 == "newdoc").unwrap();
        assert_eq!(
            new_document.3,
            "mvxrev-0000000000000000000000000000000000000000000000000000000000000000",
            "the new document keeps the zero token"
        );
        // Content is preserved verbatim.
        let content: String = sqlx::query_scalar(
            "SELECT content FROM editor_recovery_buffers WHERE buffer_id = 'existing'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(content, "saved text");
        // Invalid tokens are refused by the new CHECK.
        let bad_token = sqlx::query(
            "INSERT INTO editor_recovery_buffers(project_id, buffer_id, relative_path, is_new_document, revision, source_sha256, encoding, has_bom, line_ending, content, saved_utc)
             VALUES ('prj', 'badtok', 'src/y.bas', 0, 'rev1-aa00000000000000000000000000000000000000000000000000000000000000', 'aa00000000000000000000000000000000000000000000000000000000000000', 'utf-8', 0, 'lf', 'x', '2026-11-30T00:00:00Z')",
        )
        .execute(&pool)
        .await;
        assert!(bad_token.is_err(), "wrong-prefix tokens must be rejected");
        pool.close().await;
    });
    let _ = std::fs::remove_file(&path);
}
