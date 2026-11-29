use macrovix_platform_core::{Settings, WorkspaceTrust};
use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::{error::Error, path::Path, time::Duration};

static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");
pub type StoreError = Box<dyn Error + Send + Sync>;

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

    pub async fn close(self) {
        self.pool.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macrovix_platform_core::{BridgeMode, Theme};
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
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
