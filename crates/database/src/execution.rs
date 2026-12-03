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

/// Backend-verified process termination evidence (non-STILL_ACTIVE exit codes
/// observed from retained kernel handles). Cannot be forged via a bare boolean
/// or caller-supplied digest.
#[derive(Debug, Clone)]
pub struct VerifiedProcessTermination {
    worker_pid: u32,
    worker_creation_time_100ns: u64,
    worker_exit_code: u32,
    descendant_pid: u32,
    descendant_creation_time_100ns: u64,
    descendant_exit_code: u32,
}

impl VerifiedProcessTermination {
    pub fn from_signalled_exits(
        worker_pid: u32,
        worker_creation_time_100ns: u64,
        worker_exit_code: u32,
        descendant_pid: u32,
        descendant_creation_time_100ns: u64,
        descendant_exit_code: u32,
    ) -> Result<Self, StoreError> {
        const STILL_ACTIVE: u32 = 259;
        if worker_pid == 0
            || worker_creation_time_100ns == 0
            || worker_exit_code == STILL_ACTIVE
            || descendant_pid == 0
            || descendant_creation_time_100ns == 0
            || descendant_exit_code == STILL_ACTIVE
        {
            return Err("Termination quiescence and non-active exit codes not established.".into());
        }
        Ok(Self {
            worker_pid,
            worker_creation_time_100ns,
            worker_exit_code,
            descendant_pid,
            descendant_creation_time_100ns,
            descendant_exit_code,
        })
    }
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
    pub fn from_backend_witness(
        execution_id: &str,
        evidence_kind: &str,
        termination: &VerifiedProcessTermination,
    ) -> Result<Self, StoreError> {
        if execution_id.trim().is_empty() || evidence_kind.trim().is_empty() {
            return Err("Invalid execution_id or evidence_kind.".into());
        }
        let witness_payload = format!(
            "exec={execution_id};kind={evidence_kind};wpid={};wct={};wexit={};dpid={};dct={};dexit={}",
            termination.worker_pid,
            termination.worker_creation_time_100ns,
            termination.worker_exit_code,
            termination.descendant_pid,
            termination.descendant_creation_time_100ns,
            termination.descendant_exit_code
        );
        let evidence_digest = sha256_hex_bytes(witness_payload.as_bytes());
        Ok(Self {
            execution_id: execution_id.to_string(),
            evidence_kind: evidence_kind.to_string(),
            evidence_digest,
        })
    }
}

fn sha256_hex_bytes(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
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

    pub async fn issue_runtime_consent(
        &self,
        consent: NewRuntimeConsent<'_>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO runtime_consents(
                consent_id, actor, workspace_id, project_id, grant_id, runtime,
                executable_sha256, artifact_sha256, dependency_manifest_sha256,
                artifact_path, canonical_arguments, context_id, issued_at, expires_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(consent.consent_id)
        .bind(consent.actor)
        .bind(consent.workspace_id)
        .bind(consent.project_id)
        .bind(consent.grant_id)
        .bind(consent.runtime)
        .bind(consent.executable_sha256)
        .bind(consent.artifact_sha256)
        .bind(consent.dependency_manifest_sha256)
        .bind(consent.artifact_path)
        .bind(consent.canonical_arguments)
        .bind(consent.context_id)
        .bind(consent.issued_at)
        .bind(consent.expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn revoke_runtime_consent(
        &self,
        consent_id: &str,
        revoked_at: i64,
    ) -> Result<(), StoreError> {
        let res = sqlx::query(
            "UPDATE runtime_consents SET revoked_at = ?
             WHERE consent_id = ? AND revoked_at IS NULL AND consumed_at IS NULL",
        )
        .bind(revoked_at)
        .bind(consent_id)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() != 1 {
            return Err("Consent not found or already consumed/revoked.".into());
        }
        Ok(())
    }

    /// Atomically validate live grant + unresolved recovery + single-use consent,
    /// consume the consent, and persist the durable execution dispatch intent.
    pub async fn consume_consent_and_persist_dispatch_intent(
        &self,
        req: RuntimeConsentConsumeRequest<'_>,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;

        let unresolved_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM execution_runs r
             WHERE r.workspace_id = ?
               AND r.recovery_required = 1
               AND NOT EXISTS (
                   SELECT 1 FROM execution_recovery_resolutions res
                   WHERE res.execution_id = r.execution_id
               )",
        )
        .bind(req.workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        if unresolved_count > 0 {
            return Err("Unresolved recovery gate blocks new runtime dispatch.".into());
        }

        let active_grant_id: Option<i64> = sqlx::query_scalar(
            "SELECT g.id FROM authorization_grants g
             JOIN runtime_consents c ON c.grant_id = g.id
             WHERE c.consent_id = ?
               AND g.actor = ?
               AND g.workspace_id = ?
               AND g.scope = 'execute_runtime'
               AND g.revoked_at IS NULL
               AND g.expires_at > ?",
        )
        .bind(req.consent_id)
        .bind(req.actor)
        .bind(req.workspace_id)
        .bind(req.now_epoch_ms)
        .fetch_optional(&mut *tx)
        .await?;
        let grant_id = active_grant_id.ok_or("Active execute_runtime grant not found.")?;

        let consumed = sqlx::query(
            "UPDATE runtime_consents
             SET consumed_at = ?, consumed_execution_id = ?
             WHERE consent_id = ?
               AND actor = ?
               AND workspace_id = ?
               AND project_id = ?
               AND runtime = ?
               AND executable_sha256 = ?
               AND artifact_sha256 = ?
               AND dependency_manifest_sha256 = ?
               AND artifact_path = ?
               AND canonical_arguments = ?
               AND context_id = ?
               AND revoked_at IS NULL
               AND consumed_at IS NULL
               AND expires_at > ?",
        )
        .bind(req.now_epoch_ms)
        .bind(req.execution_id)
        .bind(req.consent_id)
        .bind(req.actor)
        .bind(req.workspace_id)
        .bind(req.project_id)
        .bind(req.runtime)
        .bind(req.executable_sha256)
        .bind(req.artifact_sha256)
        .bind(req.dependency_manifest_sha256)
        .bind(req.artifact_path)
        .bind(req.canonical_arguments)
        .bind(req.context_id)
        .bind(req.now_epoch_ms)
        .execute(&mut *tx)
        .await?;

        if consumed.rows_affected() != 1 {
            return Err(
                "Runtime consent missing, expired, revoked, mismatched, or already consumed."
                    .into(),
            );
        }

        sqlx::query(
            "INSERT INTO execution_runs(
                execution_id, workspace_id, project_id, actor, runtime, session_id,
                generation, grant_id, grant_scope, context_id, consent_id, staged_artifact_sha256,
                lifecycle, rpc_outcome, recovery_required, dispatch_intent,
                created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'execute_runtime', ?, ?, ?, 'running', 'NOT_DISPATCHED', 0, 1, ?, ?)",
        )
        .bind(req.execution_id)
        .bind(req.workspace_id)
        .bind(req.project_id)
        .bind(req.actor)
        .bind(req.runtime)
        .bind(req.session_id)
        .bind(req.generation)
        .bind(grant_id)
        .bind(req.context_id)
        .bind(req.consent_id)
        .bind(req.staged_artifact_sha256)
        .bind(req.now_epoch_ms)
        .bind(req.now_epoch_ms)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct NewRuntimeConsent<'a> {
    pub consent_id: &'a str,
    pub actor: &'a str,
    pub workspace_id: &'a str,
    pub project_id: &'a str,
    pub grant_id: i64,
    pub runtime: &'a str,
    pub executable_sha256: &'a str,
    pub artifact_sha256: &'a str,
    pub dependency_manifest_sha256: &'a str,
    pub artifact_path: &'a str,
    pub canonical_arguments: &'a str,
    pub context_id: &'a str,
    pub issued_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone)]
pub struct RuntimeConsentConsumeRequest<'a> {
    pub execution_id: &'a str,
    pub consent_id: &'a str,
    pub actor: &'a str,
    pub workspace_id: &'a str,
    pub project_id: &'a str,
    pub runtime: &'a str,
    pub executable_sha256: &'a str,
    pub artifact_sha256: &'a str,
    pub dependency_manifest_sha256: &'a str,
    pub artifact_path: &'a str,
    pub canonical_arguments: &'a str,
    pub context_id: &'a str,
    pub staged_artifact_sha256: &'a str,
    pub session_id: &'a str,
    pub generation: i64,
    pub now_epoch_ms: i64,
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
