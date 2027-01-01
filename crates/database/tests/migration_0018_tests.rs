use macrovix_database::{Store, sqlx};
use std::path::PathBuf;

/// The history tables are rebuilt, so rows recorded before must survive.
#[tokio::test]
async fn a_database_at_0017_keeps_its_ai_history() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("macrovix_db_0018_{nanos}"));
    let old = dir.join("migrations");
    std::fs::create_dir_all(&old).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().as_ref() < "0018" {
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
    let digest = "a".repeat(64);
    let revision = "b".repeat(71);
    for sql in [
        "INSERT INTO workspaces(id, canonical_path) VALUES ('ws', 'D:\\ws')".to_string(),
        format!(
            "INSERT INTO ai_sessions VALUES ('s','ws','edit','mock','{digest}','approved',1,2)"
        ),
        "INSERT INTO ai_tool_calls(session_id,tool_call_id,name,status,detail,recorded_at)
         VALUES ('s','c','readSearch','completed','',1)"
            .to_string(),
        format!(
            "INSERT INTO ai_diff_proposals(session_id,proposal_id,target_path,base_revision,digest,
             status,recorded_at) VALUES ('s','p','a.bas','{revision}','{digest}','applied',1)"
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&pool)
            .await
            .unwrap();
    }
    pool.close().await;

    let store = Store::open(&database).await.unwrap();
    assert!(store.ai_settings("ws").await.unwrap().is_none());
    store.set_ai_settings("ws", "{}", 3).await.unwrap();
    store.set_ai_settings("ws", "{\"a\":1}", 4).await.unwrap();
    assert_eq!(
        store.ai_settings("ws").await.unwrap().as_deref(),
        Some("{\"a\":1}")
    );
    store.close().await;

    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&database)
            .foreign_keys(true),
    )
    .await
    .unwrap();
    let count = async |sql: &'static str| -> i64 {
        sqlx::query_scalar(sql).fetch_one(&pool).await.unwrap()
    };
    assert_eq!(count("SELECT COUNT(*) FROM ai_tool_calls").await, 1);
    assert_eq!(count("SELECT COUNT(*) FROM ai_diff_proposals").await, 1);
    assert_eq!(
        count("SELECT COUNT(*) FROM pragma_foreign_key_check").await,
        0
    );
    // Deletes still cascade through the renamed table.
    sqlx::query("DELETE FROM ai_sessions")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM ai_tool_calls").await, 0);
    assert_eq!(count("SELECT COUNT(*) FROM ai_diff_proposals").await, 0);
    pool.close().await;
    let _ = std::fs::remove_dir_all(dir);
}
