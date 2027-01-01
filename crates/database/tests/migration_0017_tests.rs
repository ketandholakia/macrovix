use macrovix_database::{
    Store,
    ai::{AiSessionRow, AiToolCallRow},
    sqlx,
};
use std::path::PathBuf;

fn temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("macrovix_db_0017_{label}_{nanos}"));
    std::fs::create_dir_all(&dir).expect("create temp db dir");
    dir
}

fn session<'a>(id: &'a str, provider: &'a str, digest: &'a str) -> AiSessionRow<'a> {
    AiSessionRow {
        session_id: id,
        workspace_id: "ws",
        mode: "ask",
        provider_kind: provider,
        model: "",
        context_digest: digest,
    }
}

#[tokio::test]
async fn a_database_at_0016_upgrades_and_keeps_its_rows() {
    let dir = temp_dir("upgrade");
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let old = dir.join("migrations");
    std::fs::create_dir_all(&old).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().as_ref() < "0017" {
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
    sqlx::query("INSERT INTO workspaces(id, canonical_path) VALUES ('ws', 'D:\\ws')")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let store = Store::open(&database).await.unwrap();
    assert!(store.workspace_known("ws").await.unwrap());
    let digest = "a".repeat(64);
    store
        .insert_ai_session(session("s1", "mock", &digest), 1)
        .await
        .unwrap();
    let row = |status| AiToolCallRow {
        session_id: "s1",
        tool_call_id: "t1",
        name: "readSearch",
        status,
        detail: "",
    };
    store.append_ai_tool_call(row("approved"), 2).await.unwrap();
    // Constraints refuse unknown values, providers and sessions.
    assert!(store.append_ai_tool_call(row("done"), 3).await.is_err());
    assert!(
        store
            .insert_ai_session(session("s2", "cloud", &digest), 1)
            .await
            .is_err()
    );
    assert!(
        store
            .append_ai_tool_call(
                AiToolCallRow {
                    session_id: "missing",
                    ..row("approved")
                },
                4
            )
            .await
            .is_err()
    );
    store.close().await;
    let _ = std::fs::remove_dir_all(dir);
}
