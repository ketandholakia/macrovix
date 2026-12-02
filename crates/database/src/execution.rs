use crate::{Store, StoreError};
use macrovix_security::{Grant, Scope};
use sqlx::{FromRow, Row, sqlite::SqliteRow};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_DB_HISTORY_RUNS: i64 = 128;
pub const MAX_DB_LOG_LINES: usize = 2_000;
pub const MAX_DB_LOG_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone)]
pub struct NewExecutionRun<'a> {
    pub execution_id: &'a str,
    pub workspace_id: &'a str,
    pub project_id: &'a str,
    pub actor: &'a str,
    pub runtime: &'a str,
    pub session_id: &'a str,
    pub generation: i64,
    pub grant_id: i64,
    pub grant_scope: &'a str,
    pub context_id: &'a str,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct ExecutionRunRecord {
    pub execution_id: String,
    pub workspace_id: String,
    pub project_id: String,
    pub actor: String,
    pub runtime: String,
    pub session_id: String,
    pub generation: i64,
    pub grant_id: i64,
    pub lifecycle: String,
    pub rpc_outcome: String,
    pub recovery_required: bool,
    pub dispatch_intent: bool,
    pub terminal_outcome: String,
    pub error_code: String,
    pub error_message: String,
    pub log_line_count: i64,
    pub log_byte_count: i64,
    pub log_truncated: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct BatchItemPersistence<'a> {
    pub item_id: &'a str,
    pub execution_id: Option<&'a str>,
    pub item_order: i64,
    pub source_path: &'a str,
    pub output_path: &'a str,
    pub collision_policy: &'a str,
    pub lifecycle: &'a str,
    pub rpc_outcome: &'a str,
    pub partial_completion: bool,
    pub recovery_required: bool,
    pub detail: &'a str,
}

pub fn redact_db_log(raw: &str) -> String {
    let mut out = raw.to_string();
    for marker in ["password=", "token=", "secret=", "Bearer ", "api_key="] {
        if let Some(idx) = out.find(marker) {
            out.truncate(idx + marker.len());
            out.push_str("[REDACTED]");
        }
    }
    if out.len() > 1024 {
        out.truncate(1021);
        out.push_str("...");
    }
    out
}

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |d| d.as_millis().max(1) as i64)
}

/// Backend-minted recovery witness token. Private fields ensure a caller-supplied
/// string or recomputed digest cannot independently clear an unresolved `UNKNOWN` run.
#[derive(Debug, Clone)]
pub struct RecoveryWitnessToken {
    execution_id: String,
    evidence_kind: String,
    evidence_digest: String,
}

impl RecoveryWitnessToken {
    #[allow(clippy::too_many_arguments)]
    pub fn from_backend_witness(
        execution_id: &str,
        evidence_kind: &str,
        worker_pid: u32,
        worker_ctime: u64,
        descendant_pid: u32,
        descendant_ctime: u64,
        quiescence_proven: bool,
        witness_digest: &str,
    ) -> Result<Self, StoreError> {
        if !quiescence_proven || worker_pid == 0 || worker_ctime == 0 {
            return Err("Termination quiescence and process identity not established.".into());
        }
        if evidence_kind.trim().is_empty()
            || witness_digest.len() != 64
            || !witness_digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("Invalid backend witness metadata.".into());
        }
        let _ = (descendant_pid, descendant_ctime);
        Ok(Self {
            execution_id: execution_id.to_string(),
            evidence_kind: evidence_kind.to_string(),
            evidence_digest: witness_digest.to_string(),
        })
    }
}

impl Store {
    pub async fn active_grant_with_id(
        &self,
        actor: &str,
        workspace_id: &str,
        scope: Scope,
        now: SystemTime,
    ) -> Result<Option<(i64, Grant)>, StoreError> {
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
        Ok(row.map(|(id, expires_at)| {
            (
                id,
                Grant {
                    actor: actor.to_string(),
                    workspace: workspace_id.to_string(),
                    scope,
                    expires_at: Self::from_unix_ms(expires_at),
                    revoked: false,
                },
            )
        }))
    }

    pub async fn create_execution_run(&self, run: &NewExecutionRun<'_>) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO execution_runs(
                execution_id, workspace_id, project_id, actor, runtime,
                session_id, generation, grant_id, grant_scope, context_id,
                lifecycle, rpc_outcome, recovery_required, dispatch_intent,
                created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'queued', 'NOT_DISPATCHED', 0, 0, ?, ?)",
        )
        .bind(run.execution_id)
        .bind(run.workspace_id)
        .bind(run.project_id)
        .bind(run.actor)
        .bind(run.runtime)
        .bind(run.session_id)
        .bind(run.generation)
        .bind(run.grant_id)
        .bind(run.grant_scope)
        .bind(run.context_id)
        .bind(run.created_at)
        .bind(run.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn record_dispatch_intent(
        &self,
        execution_id: &str,
        generation: i64,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let res = sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'running', dispatch_intent = 1, updated_at = ?
             WHERE execution_id = ? AND generation = ?",
        )
        .bind(updated_at)
        .bind(execution_id)
        .bind(generation)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() == 0 {
            return Err("execution_id or generation mismatch recording dispatch intent".into());
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn finalize_execution_run_with_logs(
        &self,
        execution_id: &str,
        workspace_id: &str,
        actor: &str,
        generation: i64,
        lifecycle: &str,
        rpc_outcome: &str,
        recovery_required: bool,
        terminal_outcome: &str,
        error_code: &str,
        error_message: &str,
        raw_logs: &[String],
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;

        let mut clean_logs = Vec::new();
        let mut byte_count = 0usize;
        let mut truncated = false;
        for line in raw_logs {
            if clean_logs.len() >= MAX_DB_LOG_LINES {
                truncated = true;
                break;
            }
            let clean = redact_db_log(line);
            if byte_count + clean.len() > MAX_DB_LOG_BYTES {
                truncated = true;
                break;
            }
            byte_count += clean.len();
            clean_logs.push(clean);
        }

        let res = sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = ?, rpc_outcome = ?, recovery_required = ?,
                 terminal_outcome = ?, error_code = ?, error_message = ?,
                 log_line_count = ?, log_byte_count = ?, log_truncated = ?,
                 updated_at = ?
             WHERE execution_id = ? AND workspace_id = ? AND actor = ? AND generation = ?",
        )
        .bind(lifecycle)
        .bind(rpc_outcome)
        .bind(i64::from(recovery_required))
        .bind(terminal_outcome)
        .bind(error_code)
        .bind(error_message)
        .bind(clean_logs.len() as i64)
        .bind(byte_count as i64)
        .bind(i64::from(truncated))
        .bind(updated_at)
        .bind(execution_id)
        .bind(workspace_id)
        .bind(actor)
        .bind(generation)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            return Err(
                "execution finalization rejected (ownership or generation mismatch)".into(),
            );
        }

        for (idx, text) in clean_logs.iter().enumerate() {
            sqlx::query(
                "INSERT INTO execution_logs(execution_id, workspace_id, actor, sequence, text)
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(execution_id)
            .bind(workspace_id)
            .bind(actor)
            .bind((idx + 1) as i64)
            .bind(text)
            .execute(&mut *tx)
            .await?;
        }

        // Bounded history retention: evict oldest ordinary resolved runs beyond 128;
        // NEVER evict unresolved recovery records.
        sqlx::query(
            "DELETE FROM execution_runs
             WHERE workspace_id = ?
               AND recovery_required = 0
               AND lifecycle IN ('completed', 'failed', 'cancelled')
               AND execution_id NOT IN (
                   SELECT execution_id FROM execution_runs
                   WHERE workspace_id = ?
                     AND recovery_required = 0
                     AND lifecycle IN ('completed', 'failed', 'cancelled')
                   ORDER BY created_at DESC, rowid DESC
                   LIMIT ?
               )",
        )
        .bind(workspace_id)
        .bind(workspace_id)
        .bind(MAX_DB_HISTORY_RUNS)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    pub async fn reconcile_interrupted_runs_on_startup(
        &self,
        updated_at: i64,
    ) -> Result<u64, StoreError> {
        let mut tx = self.pool.begin().await?;
        let interrupted_running = sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
                 terminal_outcome = 'INTERRUPTED_UNKNOWN',
                 error_code = 'EXEC_RESTART_INTERRUPTED',
                 error_message = 'Execution was running when application terminated.',
                 updated_at = ?
             WHERE lifecycle = 'running' AND dispatch_intent = 1",
        )
        .bind(updated_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let pre_dispatch = sqlx::query(
            "UPDATE execution_runs
             SET lifecycle = 'cancelled', rpc_outcome = 'NOT_DISPATCHED', recovery_required = 0,
                 terminal_outcome = 'CANCELLED_ON_RESTART',
                 error_code = 'EXEC_RESTART_PRE_DISPATCH',
                 error_message = 'Execution had not been dispatched before restart.',
                 updated_at = ?
             WHERE lifecycle IN ('queued', 'validating', 'awaitingApproval') AND dispatch_intent = 0",
        )
        .bind(updated_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        tx.commit().await?;
        Ok(interrupted_running + pre_dispatch)
    }

    pub async fn unresolved_recovery_runs(
        &self,
        workspace_id: &str,
    ) -> Result<Vec<ExecutionRunRecord>, StoreError> {
        let rows = sqlx::query_as::<_, ExecutionRunRecord>(
            "SELECT r.execution_id, r.workspace_id, r.project_id, r.actor, r.runtime,
                    r.session_id, r.generation, r.grant_id, r.lifecycle, r.rpc_outcome,
                    r.recovery_required, r.dispatch_intent, r.terminal_outcome,
                    r.error_code, r.error_message, r.log_line_count, r.log_byte_count,
                    r.log_truncated, r.created_at, r.updated_at
             FROM execution_runs r
             WHERE r.workspace_id = ?
               AND r.recovery_required = 1
               AND NOT EXISTS (
                   SELECT 1 FROM execution_recovery_resolutions res
                   WHERE res.execution_id = r.execution_id
               )
             ORDER BY r.created_at DESC",
        )
        .bind(workspace_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn record_recovery_resolution(
        &self,
        execution_id: &str,
        workspace_id: &str,
        actor: &str,
        evidence_kind: &str,
        evidence_digest: &str,
        resolved_at: i64,
    ) -> Result<(), StoreError> {
        if evidence_kind.trim().is_empty() || evidence_digest.len() != 64 {
            return Err("valid recovery evidence_kind and 64-char SHA-256 digest required".into());
        }
        sqlx::query(
            "INSERT INTO execution_recovery_resolutions(
                execution_id, workspace_id, actor, evidence_kind, evidence_digest, resolved_at
             ) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(execution_id)
        .bind(workspace_id)
        .bind(actor)
        .bind(evidence_kind)
        .bind(evidence_digest)
        .bind(resolved_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn record_verified_recovery_resolution(
        &self,
        workspace_id: &str,
        actor: &str,
        token: &RecoveryWitnessToken,
        resolved_at: i64,
    ) -> Result<(), StoreError> {
        self.record_recovery_resolution(
            &token.execution_id,
            workspace_id,
            actor,
            &token.evidence_kind,
            &token.evidence_digest,
            resolved_at,
        )
        .await
    }

    pub async fn list_execution_runs(
        &self,
        workspace_id: &str,
        actor: &str,
        limit: i64,
    ) -> Result<Vec<ExecutionRunRecord>, StoreError> {
        let rows = sqlx::query_as::<_, ExecutionRunRecord>(
            "SELECT execution_id, workspace_id, project_id, actor, runtime,
                    session_id, generation, grant_id, lifecycle, rpc_outcome,
                    recovery_required, dispatch_intent, terminal_outcome,
                    error_code, error_message, log_line_count, log_byte_count,
                    log_truncated, created_at, updated_at
             FROM execution_runs
             WHERE workspace_id = ? AND actor = ?
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?",
        )
        .bind(workspace_id)
        .bind(actor)
        .bind(limit.clamp(1, MAX_DB_HISTORY_RUNS))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn list_execution_logs(
        &self,
        execution_id: &str,
        workspace_id: &str,
        actor: &str,
    ) -> Result<Vec<(i64, String)>, StoreError> {
        let rows = sqlx::query_as::<_, (i64, String)>(
            "SELECT sequence, text FROM execution_logs
             WHERE execution_id = ? AND workspace_id = ? AND actor = ?
             ORDER BY sequence ASC",
        )
        .bind(execution_id)
        .bind(workspace_id)
        .bind(actor)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn persist_batch_run(
        &self,
        batch_id: &str,
        workspace_id: &str,
        project_id: &str,
        actor: &str,
        runtime: &str,
        collision_policy: &str,
        completed_count: i64,
        failed_count: i64,
        created_at: i64,
        items: &[BatchItemPersistence<'_>],
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO batch_runs(
                batch_id, workspace_id, project_id, actor, runtime,
                collision_policy, item_count, completed_count, failed_count, created_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(batch_id)
        .bind(workspace_id)
        .bind(project_id)
        .bind(actor)
        .bind(runtime)
        .bind(collision_policy)
        .bind(items.len() as i64)
        .bind(completed_count)
        .bind(failed_count)
        .bind(created_at)
        .execute(&mut *tx)
        .await?;

        for item in items {
            sqlx::query(
                "INSERT INTO batch_items(
                    batch_id, item_id, execution_id, item_order, source_path, output_path,
                    collision_policy, lifecycle, rpc_outcome, partial_completion,
                    recovery_required, detail
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(batch_id)
            .bind(item.item_id)
            .bind(item.execution_id)
            .bind(item.item_order)
            .bind(item.source_path)
            .bind(item.output_path)
            .bind(item.collision_policy)
            .bind(item.lifecycle)
            .bind(item.rpc_outcome)
            .bind(i64::from(item.partial_completion))
            .bind(i64::from(item.recovery_required))
            .bind(item.detail)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

impl<'r> FromRow<'r, SqliteRow> for ExecutionRunRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            execution_id: row.try_get("execution_id")?,
            workspace_id: row.try_get("workspace_id")?,
            project_id: row.try_get("project_id")?,
            actor: row.try_get("actor")?,
            runtime: row.try_get("runtime")?,
            session_id: row.try_get("session_id")?,
            generation: row.try_get("generation")?,
            grant_id: row.try_get("grant_id")?,
            lifecycle: row.try_get("lifecycle")?,
            rpc_outcome: row.try_get("rpc_outcome")?,
            recovery_required: row.try_get::<i64, _>("recovery_required")? != 0,
            dispatch_intent: row.try_get::<i64, _>("dispatch_intent")? != 0,
            terminal_outcome: row.try_get("terminal_outcome")?,
            error_code: row.try_get("error_code")?,
            error_message: row.try_get("error_message")?,
            log_line_count: row.try_get("log_line_count")?,
            log_byte_count: row.try_get("log_byte_count")?,
            log_truncated: row.try_get::<i64, _>("log_truncated")? != 0,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}
