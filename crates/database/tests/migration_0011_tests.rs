//! Production qualification for registered `0011_authorization_grants_lookup_index.sql`.

use macrovix_database::Store;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("macrovix_0011_{name}_{nanos}.sqlite"))
}

#[test]
fn fresh_0011_has_authorization_grants_lookup_index_and_clean_integrity() {
    let db_path = temp_db_path("fresh");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let store = Store::open(&db_path).await.unwrap();
        let idx: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name = 'authorization_grants_lookup'",
        )
        .fetch_all(store.pool_handle())
        .await
        .unwrap();
        assert_eq!(idx.len(), 1);

        let fk_violations: Vec<(String, i64, String, i64)> =
            sqlx::query_as("PRAGMA foreign_key_check")
                .fetch_all(store.pool_handle())
                .await
                .unwrap();
        assert!(fk_violations.is_empty());

        let (integrity,): (String,) = sqlx::query_as("PRAGMA integrity_check")
            .fetch_one(store.pool_handle())
            .await
            .unwrap();
        assert_eq!(integrity, "ok");

        store.close().await;
    });
    let _ = std::fs::remove_file(&db_path);
}
