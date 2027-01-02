use macrovix_platform_core::{Settings, WorkspaceTrust};
use macrovix_security::{Grant, Scope};
use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::{
    error::Error,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub mod ai;
pub mod execution;
pub mod packages;
pub use sqlx;

static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");
pub type StoreError = Box<dyn Error + Send + Sync>;

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(3));
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        if let Err(error) = MIGRATOR.run(&pool).await {
            // Release the file handle before reporting failure so callers can inspect or remove it.
            pool.close().await;
            return Err(error.into());
        }
        Ok(Self { pool })
    }

    pub async fn settings(&self) -> Result<Settings, StoreError> {
        let value = sqlx::query_scalar::<_, String>(
            "SELECT json FROM application_settings WHERE singleton = 1",
        )
        .fetch_optional(&self.pool)
        .await?;
        value.map_or_else(
            || Ok(Settings::default()),
            |json| Ok(serde_json::from_str(&json)?),
        )
    }

    pub async fn save_settings(&self, settings: Settings) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO application_settings(singleton, json) VALUES (1, ?)
             ON CONFLICT(singleton) DO UPDATE SET json = excluded.json",
        )
        .bind(serde_json::to_string(&settings)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn register_workspace(
        &self,
        id: &str,
        canonical_path: &Path,
    ) -> Result<(), StoreError> {
        let canonical_path = canonical_path
            .to_str()
            .ok_or("workspace path is not UTF-8")?;
        sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES (?, ?)")
            .bind(id)
            .bind(canonical_path)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn trust(&self, id: &str) -> Result<WorkspaceTrust, StoreError> {
        let trusted = sqlx::query_scalar::<_, bool>(
            "SELECT trusted FROM workspace_trust WHERE workspace_id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(match trusted {
            Some(true) => WorkspaceTrust::Trusted,
            _ => WorkspaceTrust::Restricted,
        })
    }

    pub async fn set_trust(&self, id: &str, trust: WorkspaceTrust) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO workspace_trust(workspace_id, trusted) VALUES (?, ?)
             ON CONFLICT(workspace_id) DO UPDATE SET trusted = excluded.trusted",
        )
        .bind(id)
        .bind(trust == WorkspaceTrust::Trusted)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Register a workspace if absent; the canonical path of an existing row wins.
    pub async fn ensure_workspace(
        &self,
        id: &str,
        canonical_path: &Path,
    ) -> Result<(), StoreError> {
        let canonical_path = canonical_path
            .to_str()
            .ok_or("workspace path is not UTF-8")?;
        sqlx::query(
            "INSERT INTO workspaces(id, canonical_path) VALUES (?, ?)
             ON CONFLICT(id) DO NOTHING",
        )
        .bind(id)
        .bind(canonical_path)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Whether the workspace identity is known at all; unknown identities are denied
    /// by the trust gate before any transport dispatch.
    pub async fn workspace_known(&self, id: &str) -> Result<bool, StoreError> {
        let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM workspaces WHERE id = ?")
            .bind(id)
            .fetch_one(&self.pool)
            .await?;
        Ok(count > 0)
    }

    fn unix_ms(time: SystemTime) -> Result<i64, StoreError> {
        Ok(time
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "timestamp before the Unix epoch")?
            .as_millis() as i64)
    }

    fn from_unix_ms(ms: i64) -> SystemTime {
        if ms <= 0 {
            UNIX_EPOCH
        } else {
            UNIX_EPOCH + Duration::from_millis(ms as u64)
        }
    }

    /// Issue one scoped, expiring grant for an existing workspace.
    pub async fn issue_grant(
        &self,
        actor: &str,
        workspace_id: &str,
        scope: Scope,
        expires_at: SystemTime,
    ) -> Result<i64, StoreError> {
        if actor.is_empty() {
            return Err("grant actor is empty".into());
        }
        let result = sqlx::query(
            "INSERT INTO authorization_grants(actor, workspace_id, scope, expires_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(actor)
        .bind(workspace_id)
        .bind(scope.as_str())
        .bind(Self::unix_ms(expires_at)?)
        .execute(&self.pool)
        .await?;
        Ok(result.last_insert_rowid())
    }

    pub async fn revoke_grant(&self, id: i64) -> Result<(), StoreError> {
        let now = Self::unix_ms(SystemTime::now())?;
        sqlx::query("UPDATE authorization_grants SET revoked_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Revoke live grants for one exact actor/workspace/scope tuple. This is
    /// used by local qualification tooling and is not exposed to the WebView.
    pub async fn revoke_grants(
        &self,
        actor: &str,
        workspace_id: &str,
        scope: Scope,
    ) -> Result<u64, StoreError> {
        let now = Self::unix_ms(SystemTime::now())?;
        let result = sqlx::query(
            "UPDATE authorization_grants SET revoked_at = ?
             WHERE actor = ? AND workspace_id = ? AND scope = ? AND revoked_at IS NULL",
        )
        .bind(now)
        .bind(actor)
        .bind(workspace_id)
        .bind(scope.as_str())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected())
    }

    /// The live grant for an actor/workspace/scope, if any. Expired and revoked
    /// grants are never returned, so a stale decision cannot be reused.
    pub async fn active_grant(
        &self,
        actor: &str,
        workspace_id: &str,
        scope: Scope,
        now: SystemTime,
    ) -> Result<Option<Grant>, StoreError> {
        let row = sqlx::query_as::<_, (i64, i64)>(
            "SELECT id, expires_at FROM authorization_grants
             WHERE actor = ? AND workspace_id = ? AND scope = ?
               AND revoked_at IS NULL AND expires_at > ?
             ORDER BY expires_at DESC LIMIT 1",
        )
        .bind(actor)
        .bind(workspace_id)
        .bind(scope.as_str())
        .bind(Self::unix_ms(now)?)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(_id, expires_at)| Grant {
            actor: actor.to_string(),
            workspace: workspace_id.to_string(),
            scope,
            expires_at: Self::from_unix_ms(expires_at),
            revoked: false,
        }))
    }

    pub async fn close(self) {
        self.pool.close().await;
    }

    /// A shared handle to the underlying pool for sibling persistence layers
    /// (the workbench store runs on the same connection pool and migrations).
    pub fn pool_handle(&self) -> &SqlitePool {
        &self.pool
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_platform_core::{BridgeMode, Theme};
    use macrovix_security::Scope;
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, SystemTime},
    };

    static NEXT_DATABASE: AtomicU64 = AtomicU64::new(0);

    /// A private directory per test. `create_dir` is atomic, so a name already taken by a
    /// concurrent test process is detected and retried instead of sharing one database file.
    /// The wall clock is never used: Windows resolves it too coarsely for tests that start in
    /// the same tick, and a reused process id would otherwise revive an abandoned path.
    struct TestDatabase {
        directory: PathBuf,
    }

    impl TestDatabase {
        fn new() -> Self {
            let base = std::env::temp_dir();
            loop {
                let sequence = NEXT_DATABASE.fetch_add(1, Ordering::Relaxed);
                let directory = base.join(format!("macrovix-db-{}-{sequence}", std::process::id()));
                match std::fs::create_dir(&directory) {
                    Ok(()) => return Self { directory },
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("cannot create a test database directory: {error}"),
                }
            }
        }

        fn path(&self) -> PathBuf {
            self.directory.join("store.sqlite3")
        }
    }

    impl Drop for TestDatabase {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    #[tokio::test]
    async fn migrates_fresh_store_and_persists_validated_settings_and_trust() {
        let database = TestDatabase::new();
        let path = database.path();
        let store = Store::open(&path).await.unwrap();
        assert_eq!(store.settings().await.unwrap(), Settings::default());
        assert_eq!(
            store.trust("missing").await.unwrap(),
            WorkspaceTrust::Restricted
        );
        assert!(
            store
                .set_trust("missing", WorkspaceTrust::Trusted)
                .await
                .is_err()
        );
        let settings = Settings {
            theme: Theme::Dark,
            bridge_mode: BridgeMode::Mock,
        };
        store.save_settings(settings).await.unwrap();
        store
            .register_workspace("a", Path::new("C:/dev/a"))
            .await
            .unwrap();
        assert!(
            store
                .register_workspace("b", Path::new("C:/dev/a"))
                .await
                .is_err()
        );
        store.set_trust("a", WorkspaceTrust::Trusted).await.unwrap();
        store.close().await;
        let store = Store::open(&path).await.unwrap();
        assert_eq!(store.settings().await.unwrap(), settings);
        assert_eq!(store.trust("a").await.unwrap(), WorkspaceTrust::Trusted);
        store
            .set_trust("a", WorkspaceTrust::Restricted)
            .await
            .unwrap();
        assert_eq!(store.trust("a").await.unwrap(), WorkspaceTrust::Restricted);
        store.close().await;
    }

    #[tokio::test]
    async fn failed_migration_rolls_back_and_preserves_existing_data() {
        let database = TestDatabase::new();
        let path = database.path();
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(options.clone()).await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE workspaces(marker TEXT); INSERT INTO workspaces VALUES ('prior data');",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        assert!(Store::open(&path).await.is_err());

        let pool = SqlitePool::connect_with(options).await.unwrap();
        let marker: String = sqlx::query_scalar("SELECT marker FROM workspaces")
            .fetch_one(&pool)
            .await
            .unwrap();
        let rolled_back: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'application_settings'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(marker, "prior data");
        assert_eq!(rolled_back, 0);
        pool.close().await;
    }
    #[tokio::test]
    async fn grants_are_scoped_expiring_and_survive_restart() {
        let database = TestDatabase::new();
        let path = database.path();
        let store = Store::open(&path).await.unwrap();
        store
            .register_workspace("studio-local", Path::new("C:/dev/studio"))
            .await
            .unwrap();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let id = store
            .issue_grant(
                "studio-broker",
                "studio-local",
                Scope::ConnectReadOnly,
                now + Duration::from_secs(60),
            )
            .await
            .unwrap();
        let live = store
            .active_grant("studio-broker", "studio-local", Scope::ConnectReadOnly, now)
            .await
            .unwrap()
            .expect("live grant expected");
        assert_eq!(live.workspace, "studio-local");
        // Foreign actor, workspace, scope or later time find nothing.
        assert!(
            store
                .active_grant("other", "studio-local", Scope::ConnectReadOnly, now)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .active_grant("studio-broker", "elsewhere", Scope::ConnectReadOnly, now)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .active_grant(
                    "studio-broker",
                    "studio-local",
                    Scope::ConnectReadOnly,
                    now + Duration::from_secs(61)
                )
                .await
                .unwrap()
                .is_none()
        );
        // Revocation removes the grant immediately, and the state survives a reopen.
        store.revoke_grant(id).await.unwrap();
        assert!(
            store
                .active_grant("studio-broker", "studio-local", Scope::ConnectReadOnly, now)
                .await
                .unwrap()
                .is_none()
        );
        let second = store
            .issue_grant(
                "studio-broker",
                "studio-local",
                Scope::ConnectReadOnly,
                now + Duration::from_secs(60),
            )
            .await
            .unwrap();
        drop(store);
        let reopened = Store::open(&path).await.unwrap();
        assert!(
            reopened
                .active_grant("studio-broker", "studio-local", Scope::ConnectReadOnly, now)
                .await
                .unwrap()
                .is_some(),
            "the fresh grant survives a restart"
        );
        reopened.revoke_grant(second).await.unwrap();
        reopened.close().await;
    }

    #[tokio::test]
    async fn grants_require_a_known_workspace() {
        let database = TestDatabase::new();
        let store = Store::open(&database.path()).await.unwrap();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let issued = store
            .issue_grant("studio-broker", "ghost", Scope::ConnectReadOnly, now)
            .await;
        // The foreign-key constraint refuses grants for unknown workspaces.
        assert!(issued.is_err());
        assert!(!store.workspace_known("ghost").await.unwrap());
    }

    #[tokio::test]
    async fn failed_migration_releases_the_database_file() {
        let database = TestDatabase::new();
        let path = database.path();
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(options.clone()).await.unwrap();
        sqlx::raw_sql("CREATE TABLE workspaces(marker TEXT);")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        assert!(Store::open(&path).await.is_err());

        // A failed open must not hold the file: another reader and a delete both succeed.
        let pool = SqlitePool::connect_with(options).await.unwrap();
        let tables: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name = 'workspaces'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(tables, 1);
        pool.close().await;
        std::fs::remove_file(&path).unwrap();
        assert!(!path.exists());
    }
}
