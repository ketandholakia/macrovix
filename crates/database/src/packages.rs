//! Installed packages (migration `0019`). Rows hold facts about packages; their
//! files stay on disk. Rules about what may be installed belong to the caller.

use crate::{Store, StoreError};
use sqlx::{Row, Sqlite, Transaction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageVersionRow {
    pub package_id: String,
    pub kind: String,
    pub enabled: bool,
    pub version: String,
    pub sha256: String,
    pub publisher_key: String,
    pub manifest: String,
    pub granted_permissions: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageEventRow {
    pub version: String,
    pub action: String,
    pub publisher_key: String,
}

/// An event copies the version it is about, so that it outlives the row.
async fn record(
    transaction: &mut Transaction<'_, Sqlite>,
    id: &str,
    version: &str,
    action: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    let done = sqlx::query(
        "INSERT INTO package_events(package_id, version, sha256, publisher_key, action,
         granted_permissions, recorded_at)
         SELECT package_id, version, sha256, publisher_key, ?, granted_permissions, ?
         FROM package_versions WHERE package_id = ? AND version = ?",
    )
    .bind(action)
    .bind(now_ms)
    .bind(id)
    .bind(version)
    .execute(&mut **transaction)
    .await?;
    if done.rows_affected() != 1 {
        return Err("no such package version".into());
    }
    Ok(())
}

impl Store {
    /// Every kept version, active and previous, ordered by package id.
    pub async fn package_versions(&self) -> Result<Vec<PackageVersionRow>, StoreError> {
        let rows = sqlx::query(
            "SELECT p.id, p.kind, p.enabled, v.version, v.sha256, v.publisher_key, v.manifest,
             v.granted_permissions, v.active
             FROM packages p JOIN package_versions v ON v.package_id = p.id
             ORDER BY p.id, v.active DESC",
        )
        .fetch_all(self.pool_handle())
        .await?;
        rows.iter()
            .map(|row| {
                Ok(PackageVersionRow {
                    package_id: row.try_get(0)?,
                    kind: row.try_get(1)?,
                    enabled: row.try_get(2)?,
                    version: row.try_get(3)?,
                    sha256: row.try_get(4)?,
                    publisher_key: row.try_get(5)?,
                    manifest: row.try_get(6)?,
                    granted_permissions: row.try_get(7)?,
                    active: row.try_get(8)?,
                })
            })
            .collect()
    }

    /// Makes `row` the active version and keeps the one it replaces, in one
    /// transaction. Older versions are dropped. `actions` are the events.
    pub async fn activate_new_package_version(
        &self,
        row: &PackageVersionRow,
        actions: &[&str],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let mut transaction = self.pool_handle().begin().await?;
        sqlx::query("INSERT INTO packages(id, kind) VALUES (?, ?) ON CONFLICT(id) DO NOTHING")
            .bind(&row.package_id)
            .bind(&row.kind)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM package_versions WHERE package_id = ? AND active = 0")
            .bind(&row.package_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("UPDATE package_versions SET active = 0 WHERE package_id = ?")
            .bind(&row.package_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "INSERT INTO package_versions(package_id, version, sha256, publisher_key, manifest,
             granted_permissions, active, installed_at) VALUES (?, ?, ?, ?, ?, ?, 1, ?)",
        )
        .bind(&row.package_id)
        .bind(&row.version)
        .bind(&row.sha256)
        .bind(&row.publisher_key)
        .bind(&row.manifest)
        .bind(&row.granted_permissions)
        .bind(now_ms)
        .execute(&mut *transaction)
        .await?;
        for action in actions {
            record(
                &mut transaction,
                &row.package_id,
                &row.version,
                action,
                now_ms,
            )
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Moves the active flag to a version that is already kept.
    pub async fn roll_back_package(
        &self,
        id: &str,
        version: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let mut transaction = self.pool_handle().begin().await?;
        sqlx::query("UPDATE package_versions SET active = 0 WHERE package_id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("UPDATE package_versions SET active = 1 WHERE package_id = ? AND version = ?")
            .bind(id)
            .bind(version)
            .execute(&mut *transaction)
            .await?;
        record(&mut transaction, id, version, "rolledBack", now_ms).await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn remove_package(
        &self,
        id: &str,
        active_version: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let mut transaction = self.pool_handle().begin().await?;
        record(&mut transaction, id, active_version, "removed", now_ms).await?;
        sqlx::query("DELETE FROM packages WHERE id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// The audit trail of one package, oldest first.
    pub async fn package_events(&self, id: &str) -> Result<Vec<PackageEventRow>, StoreError> {
        let rows = sqlx::query(
            "SELECT version, action, publisher_key FROM package_events
             WHERE package_id = ? ORDER BY event_id",
        )
        .bind(id)
        .fetch_all(self.pool_handle())
        .await?;
        rows.iter()
            .map(|row| {
                Ok(PackageEventRow {
                    version: row.try_get(0)?,
                    action: row.try_get(1)?,
                    publisher_key: row.try_get(2)?,
                })
            })
            .collect()
    }
}
