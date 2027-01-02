use macrovix_database::{Store, sqlx};
use std::path::PathBuf;

async fn run(pool: &sqlx::SqlitePool, sql: String) -> bool {
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await
        .is_ok()
}

#[tokio::test]
async fn a_database_at_0018_keeps_its_rows_and_gains_checked_package_tables() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("macrovix_db_0019_{nanos}"));
    let old = dir.join("migrations");
    std::fs::create_dir_all(&old).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().as_ref() < "0019" {
            std::fs::copy(entry.path(), old.join(entry.file_name())).unwrap();
        }
    }
    let database = dir.join("test.sqlite");
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    sqlx::migrate::Migrator::new(old.as_path())
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();
    assert!(
        run(
            &pool,
            "INSERT INTO workspaces(id, canonical_path) VALUES ('ws', 'D:\\ws')".into()
        )
        .await
    );
    pool.close().await;

    let store = Store::open(&database).await.unwrap();
    let pool = store.pool_handle();
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM workspaces")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(kept, 1);

    let (a, b, c) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
    let version = |version: &str, sha: &str, publisher: &str, active: u8| {
        format!(
            "INSERT INTO package_versions VALUES
             ('p','{version}','{sha}','{publisher}','{{}}','[]',{active},1)"
        )
    };
    assert!(
        run(
            &pool.clone(),
            "INSERT INTO packages(id,kind) VALUES ('p','theme')".into()
        )
        .await
    );
    assert!(run(pool, version("1.0.0", &a, &a, 1)).await);
    for refused in [
        version("1.1.0", &b, &a, 1),
        version("1.1.0", &a, &a, 0),
        version("1.1.0", &b, &"Z".repeat(64), 0),
        "UPDATE packages SET enabled = 1 WHERE id = 'p'".to_string(),
        "INSERT INTO packages(id,kind) VALUES ('q','script')".to_string(),
    ] {
        assert!(!run(pool, refused.clone()).await, "accepted: {refused}");
    }
    assert!(run(pool, version("1.1.0", &c, &a, 0)).await);
    assert!(run(pool, "DELETE FROM packages WHERE id = 'p'".into()).await);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM package_versions")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    store.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}
