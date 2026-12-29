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

#[derive(Debug, Clone)]
pub struct ExternalBatchItemInit<'a> {
    pub item_id: &'a str,
    pub runtime: &'a str,
    pub item_order: i64,
    pub source_path: &'a str,
    pub output_path: &'a str,
}

#[derive(Debug, Clone)]
pub struct ExternalBatchItemUpdate<'a> {
    pub batch_id: &'a str,
    pub item_id: &'a str,
    pub execution_id: Option<&'a str>,
    pub consent_id: Option<&'a str>,
    pub lifecycle: &'a str,
    pub rpc_outcome: &'a str,
    pub partial_completion: bool,
    pub recovery_required: bool,
    pub detail: &'a str,
}

#[derive(Debug, Clone)]
pub struct BatchRunRecord {
    pub batch_id: String,
    pub workspace_id: String,
    pub project_id: String,
    pub actor: String,
    pub runtime: String,
    pub collision_policy: String,
    pub max_concurrency: i64,
    pub lifecycle: String,
    pub halted_on_unknown: bool,
    pub recovery_required: bool,
    pub item_count: i64,
    pub completed_count: i64,
    pub failed_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct BatchItemRecord {
    pub batch_id: String,
    pub item_id: String,
    pub runtime: String,
    pub execution_id: Option<String>,
    pub consent_id: Option<String>,
    pub item_order: i64,
    pub source_path: String,
    pub output_path: String,
    pub collision_policy: String,
    pub lifecycle: String,
    pub rpc_outcome: String,
    pub partial_completion: bool,
    pub recovery_required: bool,
    pub detail: String,
}

/// Backend-verified batch recovery evidence with a private construction boundary.
#[derive(Debug, Clone)]
pub struct VerifiedBatchRecoveryEvidence {
    batch_id: String,
    workspace_id: String,
    evidence_digest: String,
}

impl VerifiedBatchRecoveryEvidence {
    pub fn from_reconciled_batch(
        batch_id: String,
        workspace_id: String,
        observed_at: i64,
        quiescence_confirmed: bool,
    ) -> Result<Self, StoreError> {
        if !quiescence_confirmed
            || batch_id.trim().is_empty()
            || workspace_id.trim().is_empty()
            || observed_at <= 0
        {
            return Err("Confirmed batch item quiescence required before clearance.".into());
        }
        let canonical = format!("v1|batch|{batch_id}|{workspace_id}|1|{observed_at}");
        Ok(Self {
            batch_id,
            workspace_id,
            evidence_digest: sha256_hex_db(canonical.as_bytes()),
        })
    }

    pub fn evidence_digest(&self) -> &str {
        &self.evidence_digest
    }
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

    /// Root-only backend witness for contained execution workers that dispatch a
    /// single process tree with no individually tracked descendant identity. The
    /// Job Object kill-on-close containment guarantees the whole tree dies with
    /// the root, so the verified root exit (observed in-session from the retained
    /// job accounting, or OS-verified post-restart) is the evidence bar (ADR-049).
    /// `exit_code = None` encodes an OS-verified identity disappearance where no
    /// exit code is observable (process record no longer present).
    pub fn from_root_exit_witness(
        execution_id: &str,
        evidence_kind: &str,
        worker_pid: u32,
        worker_creation_time_100ns: u64,
        worker_exit_code: Option<u32>,
    ) -> Result<Self, StoreError> {
        const STILL_ACTIVE: u32 = 259;
        if execution_id.trim().is_empty() || evidence_kind.trim().is_empty() {
            return Err("Invalid execution_id or evidence_kind.".into());
        }
        if worker_pid == 0 || worker_creation_time_100ns == 0 {
            return Err("Root exit witness requires non-zero worker identity.".into());
        }
        if worker_exit_code == Some(STILL_ACTIVE) {
            return Err("Termination quiescence and non-active exit codes not established.".into());
        }
        let witness_payload = format!(
            "exec={execution_id};kind={evidence_kind};wpid={worker_pid};wct={worker_creation_time_100ns};wexit={};d=None",
            worker_exit_code.map_or_else(|| "none".to_string(), |c| c.to_string())
        );
        let evidence_digest = sha256_hex_bytes(witness_payload.as_bytes());
        Ok(Self {
            execution_id: execution_id.to_string(),
            evidence_kind: evidence_kind.to_string(),
            evidence_digest,
        })
    }

    pub fn execution_id(&self) -> &str {
        &self.execution_id
    }

    pub fn evidence_kind(&self) -> &str {
        &self.evidence_kind
    }

    pub fn evidence_digest(&self) -> &str {
        &self.evidence_digest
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

        let interrupted_builds = sqlx::query(
            "UPDATE build_runs
             SET lifecycle = 'unknown', recovery_required = 1,
                 error_message = 'C# build was running when application terminated.',
                 updated_at = ?
             WHERE lifecycle = 'running'",
        )
        .bind(updated_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let queued_builds = sqlx::query(
            "UPDATE build_runs
             SET lifecycle = 'cancelled', recovery_required = 0,
                 error_message = 'C# build had not been dispatched before restart.',
                 updated_at = ?
             WHERE lifecycle = 'queued'",
        )
        .bind(updated_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let interrupted_debug_sessions = sqlx::query(
            "UPDATE external_debug_sessions
             SET lifecycle = 'unknown', recovery_required = 1, updated_at = ?
             WHERE lifecycle IN ('starting', 'running', 'paused')",
        )
        .bind(updated_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let interrupted_batches = sqlx::query(
            "UPDATE batch_runs
             SET lifecycle = 'unknown', halted_on_unknown = 1, recovery_required = 1, updated_at = ?
             WHERE lifecycle = 'running'",
        )
        .bind(updated_at)
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let interrupted_batch_running_items = sqlx::query(
            "UPDATE batch_items
             SET lifecycle = 'unknown', rpc_outcome = 'UNKNOWN', recovery_required = 1,
                 detail = 'Batch item was running when application terminated.'
             WHERE lifecycle = 'running'",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let interrupted_batch_queued_items = sqlx::query(
            "UPDATE batch_items
             SET lifecycle = 'cancelled', rpc_outcome = 'NOT_DISPATCHED', recovery_required = 0,
                 detail = 'Batch item had not been dispatched before restart.'
             WHERE lifecycle = 'queued'",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        tx.commit().await?;
        Ok(interrupted_running
            + pre_dispatch
            + interrupted_builds
            + queued_builds
            + interrupted_debug_sessions
            + interrupted_batches
            + interrupted_batch_running_items
            + interrupted_batch_queued_items)
    }

    pub async fn get_external_debug_session(
        &self,
        session_id: &str,
    ) -> Result<Option<ExternalDebugSessionRecord>, StoreError> {
        let row = sqlx::query_as::<_, ExternalDebugSessionRecord>(
            "SELECT session_id, actor, workspace_id, project_id, grant_id, adapter,
                    adapter_sha256, artifact_path, artifact_sha256, source_revision,
                    generation, lifecycle, recovery_required, created_at, updated_at
             FROM external_debug_sessions
             WHERE session_id = ?",
        )
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn unresolved_debug_recovery_sessions(
        &self,
        workspace_id: &str,
    ) -> Result<Vec<ExternalDebugSessionRecord>, StoreError> {
        let rows = sqlx::query_as::<_, ExternalDebugSessionRecord>(
            "SELECT session_id, actor, workspace_id, project_id, grant_id, adapter,
                    adapter_sha256, artifact_path, artifact_sha256, source_revision,
                    generation, lifecycle, recovery_required, created_at, updated_at
             FROM external_debug_sessions
             WHERE workspace_id = ?
               AND recovery_required = 1
             ORDER BY created_at DESC",
        )
        .bind(workspace_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_external_debug_session_state(
        &self,
        session_id: &str,
        workspace_id: &str,
        actor: &str,
        lifecycle: &str,
        generation: i64,
        recovery_required: bool,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let res = sqlx::query(
            "UPDATE external_debug_sessions
             SET lifecycle = ?, generation = ?, recovery_required = ?, updated_at = ?
             WHERE session_id = ? AND workspace_id = ? AND actor = ?",
        )
        .bind(lifecycle)
        .bind(generation)
        .bind(i64::from(recovery_required))
        .bind(updated_at)
        .bind(session_id)
        .bind(workspace_id)
        .bind(actor)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() != 1 {
            return Err("external debug session not found or ownership mismatch".into());
        }
        Ok(())
    }

    pub async fn resolve_external_debug_recovery(
        &self,
        evidence: &VerifiedDebugRecoveryEvidence,
        actor: &str,
        resolved_at: i64,
    ) -> Result<(), StoreError> {
        if actor.trim().is_empty() {
            return Err("valid resolving actor required".into());
        }
        if evidence.evidence_kind != "job_object_quiescence_witness"
            && evidence.evidence_kind != "os_kernel_process_exit_verified"
        {
            return Err("unsupported debug recovery evidence kind".into());
        }
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query_as::<_, ExternalDebugSessionRecord>(
            "SELECT session_id, actor, workspace_id, project_id, grant_id, adapter,
                    adapter_sha256, artifact_path, artifact_sha256, source_revision,
                    generation, lifecycle, recovery_required, created_at, updated_at
             FROM external_debug_sessions
             WHERE session_id = ?",
        )
        .bind(&evidence.session_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or("external debug session not found")?;

        if row.workspace_id != evidence.workspace_id
            || row.project_id != evidence.project_id
            || row.actor != actor
        {
            return Err("external debug recovery actor/workspace/project mismatch".into());
        }

        let existing: Option<String> = sqlx::query_scalar(
            "SELECT resolution_id FROM debug_recovery_resolutions WHERE session_id = ?",
        )
        .bind(&evidence.session_id)
        .fetch_optional(&mut *tx)
        .await?;
        if existing.is_some() {
            return Err("external debug recovery already resolved".into());
        }

        if !row.recovery_required {
            return Err("external debug session does not require recovery".into());
        }

        let witness_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM debug_process_witnesses WHERE session_id = ?")
                .bind(&evidence.session_id)
                .fetch_one(&mut *tx)
                .await?;

        if evidence.evidence_kind == "os_kernel_process_exit_verified" {
            if witness_count > 0 {
                return Err(
                    "cannot resolve with os_kernel_process_exit_verified when process witnesses exist"
                        .into(),
                );
            }
        } else if witness_count > 0 {
            let unverified_witnesses: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)
                 FROM debug_process_witnesses w
                 WHERE w.session_id = ?
                   AND NOT EXISTS (
                       SELECT 1 FROM debug_watchdog_quiescence q
                       WHERE q.session_id = w.session_id
                         AND q.containment_instance_id = w.containment_instance_id
                         AND q.quiescence_proven = 1
                         AND q.active_processes = 0
                   )",
            )
            .bind(&evidence.session_id)
            .fetch_one(&mut *tx)
            .await?;
            if unverified_witnesses > 0 {
                return Err(
                    "all dispatched debug containment instances require verified Job Object quiescence before recovery clearance"
                        .into(),
                );
            }
        }

        sqlx::query(
            "INSERT INTO debug_recovery_resolutions(
                resolution_id, session_id, workspace_id, project_id, actor,
                evidence_kind, evidence_format_version, evidence_digest,
                containment_mechanism, root_pid, creation_time_100ns, observed_at, resolved_at
             ) VALUES (?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&evidence.resolution_id)
        .bind(&evidence.session_id)
        .bind(&evidence.workspace_id)
        .bind(&evidence.project_id)
        .bind(actor)
        .bind(&evidence.evidence_kind)
        .bind(&evidence.evidence_digest)
        .bind(&evidence.containment_mechanism)
        .bind(evidence.root_pid.map(i64::from))
        .bind(evidence.creation_time_100ns.map(|t| t as i64))
        .bind(evidence.observed_at)
        .bind(resolved_at)
        .execute(&mut *tx)
        .await?;

        // Preserve historical lifecycle ('unknown' or 'terminated') while clearing recovery_required.
        let res = sqlx::query(
            "UPDATE external_debug_sessions
             SET recovery_required = 0, updated_at = ?
             WHERE session_id = ? AND workspace_id = ? AND actor = ?",
        )
        .bind(resolved_at)
        .bind(&evidence.session_id)
        .bind(&evidence.workspace_id)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() != 1 {
            return Err("failed to clear external debug recovery flag".into());
        }
        tx.commit().await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_debug_process_witness(
        &self,
        session_id: &str,
        root_pid: u32,
        creation_time_100ns: u64,
        containment_instance_id: &str,
        watchdog_pid: u32,
        watchdog_creation_time_100ns: u64,
        observed_at: i64,
    ) -> Result<i64, StoreError> {
        if root_pid == 0 || creation_time_100ns == 0 {
            return Err(
                "debug process witness requires non-zero root_pid and creation_time_100ns".into(),
            );
        }
        if containment_instance_id.trim().is_empty()
            || watchdog_pid == 0
            || watchdog_creation_time_100ns == 0
        {
            return Err(
                "debug process witness requires watchdog binding (containment_instance_id, watchdog_pid, watchdog_creation_time_100ns)"
                    .into(),
            );
        }
        let id = sqlx::query(
            "INSERT INTO debug_process_witnesses(
                session_id, root_pid, creation_time_100ns, containment_kind,
                containment_instance_id, watchdog_pid, watchdog_creation_time_100ns, observed_at
             ) VALUES (?, ?, ?, 'windows_job_object_kill_on_close', ?, ?, ?, ?)",
        )
        .bind(session_id)
        .bind(i64::from(root_pid))
        .bind(creation_time_100ns as i64)
        .bind(containment_instance_id)
        .bind(i64::from(watchdog_pid))
        .bind(watchdog_creation_time_100ns as i64)
        .bind(observed_at)
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        Ok(id)
    }

    pub async fn finalize_debug_process_witness(
        &self,
        witness_id: i64,
        exited_at: i64,
        exit_code: Option<i64>,
        quiescence_proven: bool,
        remaining_active_processes: Option<u32>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE debug_process_witnesses
             SET exited_at = ?, exit_code = ?, quiescence_proven = ?, remaining_active_processes = ?
             WHERE witness_id = ?",
        )
        .bind(exited_at)
        .bind(exit_code)
        .bind(i64::from(quiescence_proven))
        .bind(remaining_active_processes.map(i64::from))
        .bind(witness_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_debug_process_witnesses(
        &self,
        session_id: &str,
    ) -> Result<Vec<DebugProcessWitnessRecord>, StoreError> {
        let rows = sqlx::query_as::<_, DebugProcessWitnessRecord>(
            "SELECT witness_id, session_id, root_pid, creation_time_100ns,
                    containment_kind, containment_instance_id, watchdog_pid,
                    watchdog_creation_time_100ns, observed_at, exited_at, exit_code,
                    quiescence_proven, remaining_active_processes
             FROM debug_process_witnesses
             WHERE session_id = ?
             ORDER BY witness_id ASC",
        )
        .bind(session_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_live_debug_job_object_quiescence(
        &self,
        session_id: &str,
        containment_instance_id: &str,
        owner_pid: u32,
        owner_creation_time_100ns: u64,
        watchdog_pid: u32,
        watchdog_creation_time_100ns: u64,
        worker_pid: u32,
        worker_creation_time_100ns: u64,
        observed_at: i64,
    ) -> Result<(), StoreError> {
        if session_id.trim().is_empty()
            || containment_instance_id.trim().is_empty()
            || owner_pid == 0
            || owner_creation_time_100ns == 0
            || watchdog_pid == 0
            || watchdog_creation_time_100ns == 0
        {
            return Err("invalid live debug job object quiescence parameters".into());
        }
        let evidence_source = "live_job_object";
        let canonical = format!(
            "v1|{session_id}|debug|{containment_instance_id}|{owner_pid}|{owner_creation_time_100ns}|{watchdog_pid}|{watchdog_creation_time_100ns}|{worker_pid}|{worker_creation_time_100ns}|0|1|{evidence_source}|{observed_at}"
        );
        let digest = sha256_hex_db(canonical.as_bytes());
        let quiescence_id = format!("q_{containment_instance_id}_{observed_at}");
        sqlx::query(
            "INSERT OR IGNORE INTO debug_watchdog_quiescence(
                quiescence_id, session_id, containment_instance_id,
                owner_pid, owner_creation_time_100ns,
                watchdog_pid, watchdog_creation_time_100ns,
                worker_pid, worker_creation_time_100ns,
                active_processes, quiescence_proven,
                evidence_source, evidence_format_version, observed_at, evidence_digest
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, 1, ?, 1, ?, ?)",
        )
        .bind(&quiescence_id)
        .bind(session_id)
        .bind(containment_instance_id)
        .bind(i64::from(owner_pid))
        .bind(owner_creation_time_100ns as i64)
        .bind(i64::from(watchdog_pid))
        .bind(watchdog_creation_time_100ns as i64)
        .bind(i64::from(worker_pid))
        .bind(worker_creation_time_100ns as i64)
        .bind(evidence_source)
        .bind(observed_at)
        .bind(&digest)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_debug_watchdog_quiescence(
        &self,
        session_id: &str,
    ) -> Result<Vec<DebugWatchdogQuiescenceRecord>, StoreError> {
        let rows = sqlx::query_as::<_, DebugWatchdogQuiescenceRecord>(
            "SELECT quiescence_id, session_id, containment_instance_id,
                    owner_pid, owner_creation_time_100ns,
                    watchdog_pid, watchdog_creation_time_100ns,
                    worker_pid, worker_creation_time_100ns,
                    active_processes, quiescence_proven,
                    evidence_source, evidence_format_version, observed_at, evidence_digest
             FROM debug_watchdog_quiescence
             WHERE session_id = ?
             ORDER BY observed_at ASC, quiescence_id ASC",
        )
        .bind(session_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn get_debug_recovery_resolution(
        &self,
        session_id: &str,
    ) -> Result<Option<DebugRecoveryResolutionRecord>, StoreError> {
        let row = sqlx::query_as::<_, DebugRecoveryResolutionRecord>(
            "SELECT resolution_id, session_id, workspace_id, project_id, actor,
                    evidence_kind, evidence_format_version, evidence_digest,
                    containment_mechanism, root_pid, creation_time_100ns,
                    observed_at, resolved_at
             FROM debug_recovery_resolutions
             WHERE session_id = ?",
        )
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn unresolved_build_recovery_runs(
        &self,
        workspace_id: &str,
    ) -> Result<Vec<BuildRunRecord>, StoreError> {
        let rows = sqlx::query_as::<_, BuildRunRecord>(
            "SELECT build_id, actor, workspace_id, project_id, grant_id, consent_id,
                    assembly_name, target_framework, source_revision, csproj_sha256,
                    staging_dir_name, lifecycle, dll_sha256, runtimeconfig_sha256, deps_sha256,
                    recovery_required, error_message, created_at, updated_at
             FROM build_runs
             WHERE workspace_id = ?
               AND (
                   recovery_required = 1
                   OR (
                       lifecycle = 'unknown'
                       AND NOT EXISTS (
                           SELECT 1 FROM build_recovery_resolutions r
                           WHERE r.build_id = build_runs.build_id
                       )
                   )
               )
             ORDER BY created_at DESC",
        )
        .bind(workspace_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn get_build_run(
        &self,
        build_id: &str,
    ) -> Result<Option<BuildRunRecord>, StoreError> {
        let row = sqlx::query_as::<_, BuildRunRecord>(
            "SELECT build_id, actor, workspace_id, project_id, grant_id, consent_id,
                    assembly_name, target_framework, source_revision, csproj_sha256,
                    staging_dir_name, lifecycle, dll_sha256, runtimeconfig_sha256, deps_sha256,
                    recovery_required, error_message, created_at, updated_at
             FROM build_runs
             WHERE build_id = ?",
        )
        .bind(build_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn list_build_runs(
        &self,
        workspace_id: &str,
        actor: &str,
        limit: i64,
    ) -> Result<Vec<BuildRunRecord>, StoreError> {
        let capped = limit.clamp(1, MAX_DB_HISTORY_RUNS);
        let rows = sqlx::query_as::<_, BuildRunRecord>(
            "SELECT build_id, actor, workspace_id, project_id, grant_id, consent_id,
                    assembly_name, target_framework, source_revision, csproj_sha256,
                    staging_dir_name, lifecycle, dll_sha256, runtimeconfig_sha256, deps_sha256,
                    recovery_required, error_message, created_at, updated_at
             FROM build_runs
             WHERE workspace_id = ? AND actor = ?
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?",
        )
        .bind(workspace_id)
        .bind(actor)
        .bind(capped)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn record_build_process_witness(
        &self,
        build_id: &str,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
        observed_at: i64,
    ) -> Result<i64, StoreError> {
        self.record_build_process_witness_with_containment(
            build_id,
            step,
            root_pid,
            creation_time_100ns,
            None,
            None,
            None,
            observed_at,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_build_process_witness_with_containment(
        &self,
        build_id: &str,
        step: &str,
        root_pid: u32,
        creation_time_100ns: u64,
        containment_instance_id: Option<&str>,
        watchdog_pid: Option<u32>,
        watchdog_creation_time_100ns: Option<u64>,
        observed_at: i64,
    ) -> Result<i64, StoreError> {
        if root_pid == 0 || creation_time_100ns == 0 {
            return Err(
                "build process witness requires non-zero root_pid and creation_time_100ns".into(),
            );
        }
        let id = sqlx::query(
            "INSERT INTO build_process_witnesses(
                build_id, step, root_pid, creation_time_100ns, containment_kind,
                containment_instance_id, watchdog_pid, watchdog_creation_time_100ns, observed_at
             ) VALUES (?, ?, ?, ?, 'windows_job_object_kill_on_close', ?, ?, ?, ?)",
        )
        .bind(build_id)
        .bind(step)
        .bind(i64::from(root_pid))
        .bind(creation_time_100ns as i64)
        .bind(containment_instance_id)
        .bind(watchdog_pid.map(i64::from))
        .bind(watchdog_creation_time_100ns.map(|t| t as i64))
        .bind(observed_at)
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        Ok(id)
    }

    pub async fn finalize_build_process_witness(
        &self,
        witness_id: i64,
        exited_at: i64,
        exit_code: u32,
        quiescence_proven: bool,
        remaining_active_processes: u32,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE build_process_witnesses
             SET exited_at = ?, exit_code = ?, quiescence_proven = ?, remaining_active_processes = ?
             WHERE witness_id = ?",
        )
        .bind(exited_at)
        .bind(i64::from(exit_code))
        .bind(i64::from(quiescence_proven))
        .bind(i64::from(remaining_active_processes))
        .bind(witness_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_build_process_witnesses(
        &self,
        build_id: &str,
    ) -> Result<Vec<BuildProcessWitnessRecord>, StoreError> {
        let rows = sqlx::query_as::<_, BuildProcessWitnessRecord>(
            "SELECT witness_id, build_id, step, root_pid, creation_time_100ns,
                    containment_kind, containment_instance_id, watchdog_pid,
                    watchdog_creation_time_100ns, observed_at, exited_at, exit_code,
                    quiescence_proven, remaining_active_processes
             FROM build_process_witnesses
             WHERE build_id = ?
             ORDER BY witness_id ASC",
        )
        .bind(build_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_live_job_object_quiescence(
        &self,
        build_id: &str,
        step: &str,
        containment_instance_id: &str,
        owner_pid: u32,
        owner_creation_time_100ns: u64,
        watchdog_pid: u32,
        watchdog_creation_time_100ns: u64,
        worker_pid: u32,
        worker_creation_time_100ns: u64,
        observed_at: i64,
    ) -> Result<(), StoreError> {
        if build_id.trim().is_empty()
            || containment_instance_id.trim().is_empty()
            || owner_pid == 0
            || owner_creation_time_100ns == 0
            || watchdog_pid == 0
            || watchdog_creation_time_100ns == 0
        {
            return Err("invalid live job object quiescence parameters".into());
        }
        let evidence_source = "live_job_object";
        let canonical = format!(
            "v1|{build_id}|{step}|{containment_instance_id}|{owner_pid}|{owner_creation_time_100ns}|{watchdog_pid}|{watchdog_creation_time_100ns}|{worker_pid}|{worker_creation_time_100ns}|0|1|{evidence_source}|{observed_at}"
        );
        let digest = sha256_hex_db(canonical.as_bytes());
        let quiescence_id = format!("q_{containment_instance_id}_{observed_at}");
        sqlx::query(
            "INSERT OR IGNORE INTO build_watchdog_quiescence(
                quiescence_id, build_id, step, containment_instance_id,
                owner_pid, owner_creation_time_100ns,
                watchdog_pid, watchdog_creation_time_100ns,
                worker_pid, worker_creation_time_100ns,
                active_processes, quiescence_proven,
                evidence_source, evidence_format_version, observed_at, evidence_digest
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, 1, ?, 1, ?, ?)",
        )
        .bind(&quiescence_id)
        .bind(build_id)
        .bind(step)
        .bind(containment_instance_id)
        .bind(i64::from(owner_pid))
        .bind(owner_creation_time_100ns as i64)
        .bind(i64::from(watchdog_pid))
        .bind(watchdog_creation_time_100ns as i64)
        .bind(i64::from(worker_pid))
        .bind(worker_creation_time_100ns as i64)
        .bind(evidence_source)
        .bind(observed_at)
        .bind(&digest)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_build_watchdog_quiescence(
        &self,
        build_id: &str,
    ) -> Result<Vec<BuildWatchdogQuiescenceRecord>, StoreError> {
        let rows = sqlx::query_as::<_, BuildWatchdogQuiescenceRecord>(
            "SELECT quiescence_id, build_id, step, containment_instance_id,
                    owner_pid, owner_creation_time_100ns,
                    watchdog_pid, watchdog_creation_time_100ns,
                    worker_pid, worker_creation_time_100ns,
                    active_processes, quiescence_proven,
                    evidence_source, evidence_format_version, observed_at, evidence_digest
             FROM build_watchdog_quiescence
             WHERE build_id = ?
             ORDER BY observed_at ASC, quiescence_id ASC",
        )
        .bind(build_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn get_build_recovery_resolution(
        &self,
        build_id: &str,
    ) -> Result<Option<BuildRecoveryResolutionRecord>, StoreError> {
        let row = sqlx::query_as::<_, BuildRecoveryResolutionRecord>(
            "SELECT resolution_id, build_id, workspace_id, project_id, execution_identity,
                    actor, evidence_kind, evidence_format_version, evidence_digest,
                    containment_mechanism, root_pid, creation_time_100ns,
                    remaining_active_processes, quiescence_proven, observed_at, resolved_at
             FROM build_recovery_resolutions
             WHERE build_id = ?",
        )
        .bind(build_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    /// Atomically validate and record a backend-verified build recovery resolution.
    /// Preserves the historical build lifecycle (`unknown` / `cancelled`) while clearing
    /// `recovery_required` only after inserting an immutable `build_recovery_resolutions` row.
    pub async fn record_build_recovery_resolution(
        &self,
        evidence: &VerifiedBuildRecoveryEvidence,
        actor: &str,
        resolved_at: i64,
    ) -> Result<(), StoreError> {
        if actor.trim().is_empty() {
            return Err("valid resolving actor required".into());
        }
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query_as::<_, BuildRunRecord>(
            "SELECT build_id, actor, workspace_id, project_id, grant_id, consent_id,
                    assembly_name, target_framework, source_revision, csproj_sha256,
                    staging_dir_name, lifecycle, dll_sha256, runtimeconfig_sha256, deps_sha256,
                    recovery_required, error_message, created_at, updated_at
             FROM build_runs
             WHERE build_id = ?",
        )
        .bind(&evidence.build_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or("build_id not found for recovery resolution")?;

        if row.workspace_id != evidence.workspace_id || row.project_id != evidence.project_id {
            return Err("build recovery workspace/project mismatch".into());
        }
        if row.actor != actor {
            return Err("build recovery actor mismatch".into());
        }
        if !row.recovery_required && row.lifecycle != "unknown" {
            return Err("build does not require recovery".into());
        }

        let existing: Option<String> = sqlx::query_scalar(
            "SELECT resolution_id FROM build_recovery_resolutions WHERE build_id = ?",
        )
        .bind(&evidence.build_id)
        .fetch_optional(&mut *tx)
        .await?;
        if existing.is_some() {
            return Err("build recovery already resolved".into());
        }

        let witness_count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM build_process_witnesses WHERE build_id = ?")
                .bind(&evidence.build_id)
                .fetch_one(&mut *tx)
                .await?;

        if evidence.evidence_kind == "pre_spawn_no_worker_dispatched" {
            if witness_count > 0 {
                return Err(
                    "cannot resolve with pre_spawn_no_worker_dispatched when worker witnesses exist"
                        .into(),
                );
            }
        } else if witness_count > 0 {
            let unverified_witnesses: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)
                 FROM build_process_witnesses w
                 WHERE w.build_id = ?
                   AND NOT EXISTS (
                       SELECT 1 FROM build_watchdog_quiescence q
                       WHERE q.build_id = w.build_id
                         AND q.containment_instance_id = w.containment_instance_id
                         AND q.quiescence_proven = 1
                         AND q.active_processes = 0
                   )",
            )
            .bind(&evidence.build_id)
            .fetch_one(&mut *tx)
            .await?;
            if unverified_witnesses > 0 {
                return Err(
                    "all dispatched build containment instances require verified watchdog quiescence before recovery clearance"
                        .into(),
                );
            }
        }

        sqlx::query(
            "INSERT INTO build_recovery_resolutions(
                resolution_id, build_id, workspace_id, project_id, execution_identity,
                actor, evidence_kind, evidence_format_version, evidence_digest,
                containment_mechanism, root_pid, creation_time_100ns,
                remaining_active_processes, quiescence_proven, observed_at, resolved_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, 1, ?, ?)",
        )
        .bind(&evidence.resolution_id)
        .bind(&evidence.build_id)
        .bind(&evidence.workspace_id)
        .bind(&evidence.project_id)
        .bind(&evidence.execution_identity)
        .bind(actor)
        .bind(&evidence.evidence_kind)
        .bind(evidence.evidence_format_version)
        .bind(&evidence.evidence_digest)
        .bind(&evidence.containment_mechanism)
        .bind(evidence.root_pid.map(i64::from))
        .bind(evidence.creation_time_100ns.map(|t| t as i64))
        .bind(evidence.observed_at)
        .bind(resolved_at)
        .execute(&mut *tx)
        .await?;

        let updated = sqlx::query(
            "UPDATE build_runs
             SET recovery_required = 0, updated_at = ?
             WHERE build_id = ? AND workspace_id = ? AND project_id = ? AND actor = ?",
        )
        .bind(resolved_at)
        .bind(&evidence.build_id)
        .bind(&evidence.workspace_id)
        .bind(&evidence.project_id)
        .bind(actor)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated != 1 {
            return Err("failed to update build_runs recovery_required flag".into());
        }

        tx.commit().await?;
        Ok(())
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

    /// Operator-gated recovery resolution for interrupted execution runs
    /// (ADR-049). Mirrors the debug/build resolver discipline: append-only
    /// resolution, durable witness accounting, and a digest cross-check that
    /// re-derives the token from the last durable witness row. Execution
    /// workers have no watchdog companion (their Job Object containment is
    /// kill-on-close and short-lived), so the crash-window evidence bar is the
    /// OS-verified process exit of the persisted `(root_pid,
    /// creation_time_100ns)` identity — the documented deviation from
    /// ADR-047's watchdog-quiescence requirement.
    pub async fn resolve_execution_recovery(
        &self,
        workspace_id: &str,
        actor: &str,
        token: &RecoveryWitnessToken,
        resolved_at: i64,
    ) -> Result<(), StoreError> {
        if actor.trim().is_empty() {
            return Err("valid resolving actor required".into());
        }
        if token.evidence_kind != "job_object_quiescence_witness"
            && token.evidence_kind != "os_kernel_process_exit_verified"
        {
            return Err("unsupported execution recovery evidence kind".into());
        }
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query_as::<_, ExecutionRunRecord>(
            "SELECT r.execution_id, r.workspace_id, r.project_id, r.actor, r.runtime,
                    r.session_id, r.generation, r.grant_id, r.lifecycle, r.rpc_outcome,
                    r.recovery_required, r.dispatch_intent, r.terminal_outcome,
                    r.error_code, r.error_message, r.log_line_count, r.log_byte_count,
                    r.log_truncated, r.created_at, r.updated_at
             FROM execution_runs r
             WHERE r.execution_id = ?",
        )
        .bind(&token.execution_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or("execution run not found")?;
        if row.workspace_id != workspace_id {
            return Err("execution recovery workspace mismatch".into());
        }
        if row.actor != actor {
            return Err("execution recovery actor mismatch".into());
        }
        let existing: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM execution_recovery_resolutions WHERE execution_id = ?",
        )
        .bind(&token.execution_id)
        .fetch_optional(&mut *tx)
        .await?;
        if existing.is_some() {
            return Err("execution recovery already resolved".into());
        }
        if !row.recovery_required {
            return Err("execution run does not require recovery".into());
        }
        if row.lifecycle != "unknown" {
            return Err(
                "interrupted execution must be reconciled to UNKNOWN before recovery".into(),
            );
        }

        let witness_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM execution_process_witnesses WHERE execution_id = ?",
        )
        .bind(&token.execution_id)
        .fetch_one(&mut *tx)
        .await?;
        if witness_count == 0 {
            return Err(
                "cannot resolve recovery without a durable execution process witness".into(),
            );
        }
        let unproven_witnesses: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)
             FROM execution_process_witnesses w
             WHERE w.execution_id = ?
               AND NOT (w.exited_at IS NOT NULL
                        AND w.quiescence_proven = 1
                        AND w.remaining_active_processes = 0
                        AND w.exit_code IS NOT NULL
                        AND w.exit_code != 259)",
        )
        .bind(&token.execution_id)
        .fetch_one(&mut *tx)
        .await?;
        let last = sqlx::query_as::<_, ExecutionProcessWitnessRecord>(
            "SELECT witness_id, execution_id, containment_kind, root_pid,
                    creation_time_100ns, observed_at, exited_at, exit_code,
                    quiescence_proven, remaining_active_processes
             FROM execution_process_witnesses
             WHERE execution_id = ?
             ORDER BY witness_id DESC
             LIMIT 1",
        )
        .bind(&token.execution_id)
        .fetch_one(&mut *tx)
        .await?;

        // The digest is re-derived from the last durable witness row so the
        // resolution is bound to the persisted containment identity.
        let expected = if token.evidence_kind == "job_object_quiescence_witness" {
            if unproven_witnesses > 0 {
                return Err(
                    "all dispatched execution workers require verified Job Object quiescence before recovery clearance"
                        .into(),
                );
            }
            let code = last
                .exit_code
                .and_then(|c| u32::try_from(c).ok())
                .ok_or("execution witness exit code is out of range")?;
            RecoveryWitnessToken::from_root_exit_witness(
                &token.execution_id,
                &token.evidence_kind,
                last.root_pid,
                last.creation_time_100ns,
                Some(code),
            )?
        } else if unproven_witnesses == 0 {
            return Err(
                "witnessed execution recovery requires the quiescence evidence kind".into(),
            );
        } else {
            RecoveryWitnessToken::from_root_exit_witness(
                &token.execution_id,
                &token.evidence_kind,
                last.root_pid,
                last.creation_time_100ns,
                None,
            )?
        };
        if expected.evidence_digest != token.evidence_digest {
            return Err("recovery evidence digest does not match the durable witness".into());
        }

        sqlx::query(
            "INSERT INTO execution_recovery_resolutions(
                execution_id, workspace_id, actor, evidence_kind, evidence_digest, resolved_at
             ) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&token.execution_id)
        .bind(workspace_id)
        .bind(actor)
        .bind(&token.evidence_kind)
        .bind(&token.evidence_digest)
        .bind(resolved_at)
        .execute(&mut *tx)
        .await?;

        // The run row itself is terminal-immutable (execution_runs_immutable_terminal);
        // the append-only resolution row is the recovery record, and every gate reads
        // `unresolved_recovery_runs`, which clears via `NOT EXISTS` on resolutions.
        tx.commit().await?;
        Ok(())
    }

    pub async fn get_execution_run(
        &self,
        execution_id: &str,
        workspace_id: &str,
    ) -> Result<Option<ExecutionRunRecord>, StoreError> {
        let row = sqlx::query_as::<_, ExecutionRunRecord>(
            "SELECT r.execution_id, r.workspace_id, r.project_id, r.actor, r.runtime,
                    r.session_id, r.generation, r.grant_id, r.lifecycle, r.rpc_outcome,
                    r.recovery_required, r.dispatch_intent, r.terminal_outcome,
                    r.error_code, r.error_message, r.log_line_count, r.log_byte_count,
                    r.log_truncated, r.created_at, r.updated_at
             FROM execution_runs r
             WHERE r.execution_id = ? AND r.workspace_id = ?",
        )
        .bind(execution_id)
        .bind(workspace_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn get_execution_recovery_resolution(
        &self,
        execution_id: &str,
    ) -> Result<Option<ExecutionRecoveryResolutionRecord>, StoreError> {
        let row = sqlx::query_as::<_, ExecutionRecoveryResolutionRecord>(
            "SELECT id, execution_id, workspace_id, actor, evidence_kind,
                    evidence_digest, resolved_at
             FROM execution_recovery_resolutions
             WHERE execution_id = ?",
        )
        .bind(execution_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn record_execution_process_witness(
        &self,
        execution_id: &str,
        root_pid: u32,
        creation_time_100ns: u64,
        observed_at: i64,
    ) -> Result<i64, StoreError> {
        if root_pid == 0 || creation_time_100ns == 0 {
            return Err(
                "execution process witness requires non-zero root_pid and creation_time_100ns"
                    .into(),
            );
        }
        let id = sqlx::query(
            "INSERT INTO execution_process_witnesses(
                execution_id, root_pid, creation_time_100ns, containment_kind, observed_at
             ) VALUES (?, ?, ?, 'windows_job_object_kill_on_close', ?)",
        )
        .bind(execution_id)
        .bind(i64::from(root_pid))
        .bind(creation_time_100ns as i64)
        .bind(observed_at)
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        Ok(id)
    }

    pub async fn finalize_execution_process_witness(
        &self,
        witness_id: i64,
        exited_at: i64,
        exit_code: Option<i64>,
        quiescence_proven: bool,
        remaining_active_processes: Option<u32>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE execution_process_witnesses
             SET exited_at = ?, exit_code = ?, quiescence_proven = ?, remaining_active_processes = ?
             WHERE witness_id = ?",
        )
        .bind(exited_at)
        .bind(exit_code)
        .bind(i64::from(quiescence_proven))
        .bind(remaining_active_processes.map(i64::from))
        .bind(witness_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_execution_process_witnesses(
        &self,
        execution_id: &str,
    ) -> Result<Vec<ExecutionProcessWitnessRecord>, StoreError> {
        let rows = sqlx::query_as::<_, ExecutionProcessWitnessRecord>(
            "SELECT witness_id, execution_id, containment_kind, root_pid, creation_time_100ns,
                    observed_at, exited_at, exit_code, quiescence_proven, remaining_active_processes
             FROM execution_process_witnesses
             WHERE execution_id = ?
             ORDER BY witness_id ASC",
        )
        .bind(execution_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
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
                collision_policy, max_concurrency, lifecycle, halted_on_unknown, recovery_required,
                item_count, completed_count, failed_count, created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, 1, 'completed', 0, 0, ?, ?, ?, ?, ?)",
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
        .bind(created_at)
        .execute(&mut *tx)
        .await?;

        for item in items {
            sqlx::query(
                "INSERT INTO batch_items(
                    batch_id, item_id, runtime, execution_id, consent_id, item_order, source_path, output_path,
                    collision_policy, lifecycle, rpc_outcome, partial_completion,
                    recovery_required, detail
                 ) VALUES (?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(batch_id)
            .bind(item.item_id)
            .bind(runtime)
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

    #[allow(clippy::too_many_arguments)]
    pub async fn create_external_batch_run(
        &self,
        batch_id: &str,
        workspace_id: &str,
        project_id: &str,
        actor: &str,
        runtime: &str,
        collision_policy: &str,
        max_concurrency: i64,
        created_at: i64,
        items: &[ExternalBatchItemInit<'_>],
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;

        let unresolved_exec: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM execution_runs r
             WHERE r.workspace_id = ?
               AND r.recovery_required = 1
               AND NOT EXISTS (
                   SELECT 1 FROM execution_recovery_resolutions res
                   WHERE res.execution_id = r.execution_id
               )",
        )
        .bind(workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        if unresolved_exec > 0 {
            return Err("Unresolved execution recovery blocks new batch dispatch.".into());
        }

        let unresolved_batches: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM batch_runs
             WHERE workspace_id = ? AND recovery_required = 1",
        )
        .bind(workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        if unresolved_batches > 0 {
            return Err("Unresolved batch recovery blocks new batch dispatch.".into());
        }

        sqlx::query(
            "INSERT INTO batch_runs(
                batch_id, workspace_id, project_id, actor, runtime,
                collision_policy, max_concurrency, lifecycle, halted_on_unknown, recovery_required,
                item_count, completed_count, failed_count, created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, 'running', 0, 0, ?, 0, 0, ?, ?)",
        )
        .bind(batch_id)
        .bind(workspace_id)
        .bind(project_id)
        .bind(actor)
        .bind(runtime)
        .bind(collision_policy)
        .bind(max_concurrency)
        .bind(items.len() as i64)
        .bind(created_at)
        .bind(created_at)
        .execute(&mut *tx)
        .await?;

        for item in items {
            sqlx::query(
                "INSERT INTO batch_items(
                    batch_id, item_id, runtime, execution_id, consent_id, item_order,
                    source_path, output_path, collision_policy, lifecycle, rpc_outcome,
                    partial_completion, recovery_required, detail
                 ) VALUES (?, ?, ?, NULL, NULL, ?, ?, ?, ?, 'queued', 'NOT_DISPATCHED', 0, 0, '')",
            )
            .bind(batch_id)
            .bind(item.item_id)
            .bind(item.runtime)
            .bind(item.item_order)
            .bind(item.source_path)
            .bind(item.output_path)
            .bind(collision_policy)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    pub async fn mark_external_batch_item_running(
        &self,
        batch_id: &str,
        item_id: &str,
    ) -> Result<(), StoreError> {
        let res = sqlx::query(
            "UPDATE batch_items
             SET lifecycle = 'running'
             WHERE batch_id = ? AND item_id = ? AND lifecycle = 'queued'",
        )
        .bind(batch_id)
        .bind(item_id)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() != 1 {
            return Err("Batch item missing or no longer queued.".into());
        }
        Ok(())
    }

    pub async fn update_external_batch_item(
        &self,
        update: ExternalBatchItemUpdate<'_>,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;
        let resolved_exec_id: Option<&str> = match update.execution_id {
            Some(exec_id) => {
                let exists: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM execution_runs WHERE execution_id = ?",
                )
                .bind(exec_id)
                .fetch_one(&mut *tx)
                .await?;
                if exists == 1 { Some(exec_id) } else { None }
            }
            None => None,
        };
        let resolved_consent_id: Option<&str> = match update.consent_id {
            Some(cid) => {
                let exists: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM runtime_consents WHERE consent_id = ?",
                )
                .bind(cid)
                .fetch_one(&mut *tx)
                .await?;
                if exists == 1 { Some(cid) } else { None }
            }
            None => None,
        };

        let res = sqlx::query(
            "UPDATE batch_items
             SET execution_id = ?, consent_id = ?, lifecycle = ?, rpc_outcome = ?,
                 partial_completion = ?, recovery_required = ?, detail = ?
             WHERE batch_id = ? AND item_id = ?",
        )
        .bind(resolved_exec_id)
        .bind(resolved_consent_id)
        .bind(update.lifecycle)
        .bind(update.rpc_outcome)
        .bind(i64::from(update.partial_completion))
        .bind(i64::from(update.recovery_required))
        .bind(update.detail)
        .bind(update.batch_id)
        .bind(update.item_id)
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() != 1 {
            return Err("Failed to update external batch item.".into());
        }
        tx.commit().await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn finalize_external_batch_run(
        &self,
        batch_id: &str,
        workspace_id: &str,
        actor: &str,
        lifecycle: &str,
        halted_on_unknown: bool,
        recovery_required: bool,
        completed_count: i64,
        failed_count: i64,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let res = sqlx::query(
            "UPDATE batch_runs
             SET lifecycle = ?, halted_on_unknown = ?, recovery_required = ?,
                 completed_count = ?, failed_count = ?, updated_at = ?
             WHERE batch_id = ? AND workspace_id = ? AND actor = ?",
        )
        .bind(lifecycle)
        .bind(i64::from(halted_on_unknown))
        .bind(i64::from(recovery_required))
        .bind(completed_count)
        .bind(failed_count)
        .bind(updated_at)
        .bind(batch_id)
        .bind(workspace_id)
        .bind(actor)
        .execute(&self.pool)
        .await?;
        if res.rows_affected() != 1 {
            return Err("Failed to finalize external batch run.".into());
        }
        Ok(())
    }

    pub async fn get_batch_run(
        &self,
        batch_id: &str,
        workspace_id: &str,
        actor: &str,
    ) -> Result<Option<BatchRunRecord>, StoreError> {
        let row = sqlx::query_as::<_, BatchRunRecord>(
            "SELECT batch_id, workspace_id, project_id, actor, runtime, collision_policy,
                    max_concurrency, lifecycle, halted_on_unknown, recovery_required,
                    item_count, completed_count, failed_count, created_at, updated_at
             FROM batch_runs
             WHERE batch_id = ? AND workspace_id = ? AND actor = ?",
        )
        .bind(batch_id)
        .bind(workspace_id)
        .bind(actor)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn list_batch_items(
        &self,
        batch_id: &str,
    ) -> Result<Vec<BatchItemRecord>, StoreError> {
        let rows = sqlx::query_as::<_, BatchItemRecord>(
            "SELECT batch_id, item_id, runtime, execution_id, consent_id, item_order,
                    source_path, output_path, collision_policy, lifecycle, rpc_outcome,
                    partial_completion, recovery_required, detail
             FROM batch_items
             WHERE batch_id = ?
             ORDER BY item_order ASC",
        )
        .bind(batch_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn unresolved_batch_recovery_runs(
        &self,
        workspace_id: &str,
    ) -> Result<Vec<BatchRunRecord>, StoreError> {
        let rows = sqlx::query_as::<_, BatchRunRecord>(
            "SELECT batch_id, workspace_id, project_id, actor, runtime, collision_policy,
                    max_concurrency, lifecycle, halted_on_unknown, recovery_required,
                    item_count, completed_count, failed_count, created_at, updated_at
             FROM batch_runs
             WHERE workspace_id = ? AND recovery_required = 1
             ORDER BY created_at DESC",
        )
        .bind(workspace_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn resolve_external_batch_recovery(
        &self,
        batch_id: &str,
        workspace_id: &str,
        actor: &str,
        evidence: &VerifiedBatchRecoveryEvidence,
        resolved_at: i64,
    ) -> Result<(), StoreError> {
        if evidence.batch_id != batch_id
            || evidence.workspace_id != workspace_id
            || evidence.evidence_digest.len() != 64
        {
            return Err("Batch recovery evidence does not match batch identity.".into());
        }
        let mut tx = self.pool.begin().await?;
        let active_items: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM batch_items
             WHERE batch_id = ? AND lifecycle IN ('queued', 'running')",
        )
        .bind(batch_id)
        .fetch_one(&mut *tx)
        .await?;
        if active_items > 0 {
            return Err(
                "Cannot resolve batch recovery while items remain queued or running.".into(),
            );
        }

        let unresolved_linked_execs: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM batch_items bi
             JOIN execution_runs er ON er.execution_id = bi.execution_id
             WHERE bi.batch_id = ?
               AND er.recovery_required = 1
               AND NOT EXISTS (
                   SELECT 1 FROM execution_recovery_resolutions res
                   WHERE res.execution_id = er.execution_id
               )",
        )
        .bind(batch_id)
        .fetch_one(&mut *tx)
        .await?;
        if unresolved_linked_execs > 0 {
            return Err(
                "All linked execution recovery gates in the batch must be resolved before batch clearance."
                    .into(),
            );
        }

        sqlx::query(
            "UPDATE batch_items
             SET recovery_required = 0
             WHERE batch_id = ? AND recovery_required = 1",
        )
        .bind(batch_id)
        .execute(&mut *tx)
        .await?;

        let updated = sqlx::query(
            "UPDATE batch_runs
             SET recovery_required = 0, updated_at = ?
             WHERE batch_id = ? AND workspace_id = ? AND actor = ? AND recovery_required = 1",
        )
        .bind(resolved_at)
        .bind(batch_id)
        .bind(workspace_id)
        .bind(actor)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated != 1 {
            return Err("External batch run not found or not awaiting recovery.".into());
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

#[derive(Debug, Clone)]
pub struct ExternalDebugSessionRecord {
    pub session_id: String,
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub grant_id: i64,
    pub adapter: String,
    pub adapter_sha256: String,
    pub artifact_path: String,
    pub artifact_sha256: String,
    pub source_revision: String,
    pub generation: i64,
    pub lifecycle: String,
    pub recovery_required: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct DebugProcessWitnessRecord {
    pub witness_id: i64,
    pub session_id: String,
    pub containment_kind: String,
    pub root_pid: u32,
    pub creation_time_100ns: u64,
    pub containment_instance_id: String,
    pub watchdog_pid: u32,
    pub watchdog_creation_time_100ns: u64,
    pub observed_at: i64,
    pub exited_at: Option<i64>,
    pub exit_code: Option<i64>,
    pub quiescence_proven: bool,
    pub remaining_active_processes: Option<i64>,
}

/// Durable Stage F execution worker witness: persisted by the pre-resume witness
/// hook before the contained worker ever runs, finalized on in-session termination
/// paths, and consumed as recovery evidence (ADR-049). No watchdog companion —
/// crash-window resolution verifies the persisted identity via OS kernel exit.
#[derive(Debug, Clone)]
pub struct ExecutionProcessWitnessRecord {
    pub witness_id: i64,
    pub execution_id: String,
    pub containment_kind: String,
    pub root_pid: u32,
    pub creation_time_100ns: u64,
    pub observed_at: i64,
    pub exited_at: Option<i64>,
    pub exit_code: Option<i64>,
    pub quiescence_proven: bool,
    pub remaining_active_processes: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct ExecutionRecoveryResolutionRecord {
    pub id: i64,
    pub execution_id: String,
    pub workspace_id: String,
    pub actor: String,
    pub evidence_kind: String,
    pub evidence_digest: String,
    pub resolved_at: i64,
}

#[derive(Debug, Clone)]
pub struct DebugWatchdogQuiescenceRecord {
    pub quiescence_id: String,
    pub session_id: String,
    pub containment_instance_id: String,
    pub owner_pid: u32,
    pub owner_creation_time_100ns: u64,
    pub watchdog_pid: u32,
    pub watchdog_creation_time_100ns: u64,
    pub worker_pid: u32,
    pub worker_creation_time_100ns: u64,
    pub active_processes: u32,
    pub quiescence_proven: bool,
    pub evidence_source: String,
    pub evidence_format_version: i64,
    pub observed_at: i64,
    pub evidence_digest: String,
}

#[derive(Debug, Clone)]
pub struct DebugRecoveryResolutionRecord {
    pub resolution_id: String,
    pub session_id: String,
    pub workspace_id: String,
    pub project_id: String,
    pub actor: String,
    pub evidence_kind: String,
    pub evidence_format_version: i64,
    pub evidence_digest: String,
    pub containment_mechanism: String,
    pub root_pid: Option<i64>,
    pub creation_time_100ns: Option<i64>,
    pub observed_at: i64,
    pub resolved_at: i64,
}

/// Backend-verified external debug recovery evidence with a private construction boundary.
#[derive(Debug, Clone)]
pub struct VerifiedDebugRecoveryEvidence {
    resolution_id: String,
    session_id: String,
    workspace_id: String,
    project_id: String,
    evidence_kind: String,
    evidence_digest: String,
    containment_mechanism: String,
    root_pid: Option<u32>,
    creation_time_100ns: Option<u64>,
    observed_at: i64,
}

impl VerifiedDebugRecoveryEvidence {
    #[allow(clippy::too_many_arguments)]
    fn debug_canonical(
        resolution_id: String,
        session_id: String,
        workspace_id: String,
        project_id: String,
        evidence_kind: &'static str,
        containment_mechanism: String,
        root_pid: Option<u32>,
        creation_time_100ns: Option<u64>,
        observed_at: i64,
        detail: &str,
    ) -> Result<Self, StoreError> {
        if resolution_id.trim().is_empty()
            || session_id.trim().is_empty()
            || workspace_id.trim().is_empty()
            || project_id.trim().is_empty()
            || containment_mechanism.trim().is_empty()
            || observed_at <= 0
        {
            return Err("invalid debug recovery evidence metadata".into());
        }
        let canonical = format!(
            "v=1\nresolution_id={resolution_id}\nsession_id={session_id}\nworkspace_id={workspace_id}\nproject_id={project_id}\nevidence_kind={evidence_kind}\ncontainment_mechanism={containment_mechanism}\nroot_pid={}\ncreation_time_100ns={}\nobserved_at={observed_at}\ndetail={detail}\n",
            root_pid.unwrap_or(0),
            creation_time_100ns.unwrap_or(0),
        );
        Ok(Self {
            resolution_id,
            session_id,
            workspace_id,
            project_id,
            evidence_kind: evidence_kind.to_string(),
            evidence_digest: sha256_hex_db(canonical.as_bytes()),
            containment_mechanism,
            root_pid,
            creation_time_100ns,
            observed_at,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_job_object_quiescence(
        resolution_id: String,
        session_id: String,
        workspace_id: String,
        project_id: String,
        remaining_active_processes: u32,
        quiescence_proven: bool,
        observed_at: i64,
    ) -> Result<Self, StoreError> {
        if !quiescence_proven
            || remaining_active_processes != 0
            || session_id.trim().is_empty()
            || workspace_id.trim().is_empty()
            || project_id.trim().is_empty()
            || observed_at <= 0
        {
            return Err("Job Object quiescence not proven for debug session recovery.".into());
        }
        Self::debug_canonical(
            resolution_id,
            session_id,
            workspace_id,
            project_id,
            "job_object_quiescence_witness",
            "windows_job_object_kill_on_close".to_string(),
            None,
            None,
            observed_at,
            "remaining_active_processes=0;quiescence_proven=true",
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_watchdog_quiescence(
        resolution_id: String,
        session_id: String,
        workspace_id: String,
        project_id: String,
        root_pid: u32,
        creation_time_100ns: u64,
        quiescence_records: &[DebugWatchdogQuiescenceRecord],
        observed_at: i64,
    ) -> Result<Self, StoreError> {
        if quiescence_records.is_empty()
            || root_pid == 0
            || creation_time_100ns == 0
            || quiescence_records.iter().any(|r| {
                r.session_id != session_id
                    || !r.quiescence_proven
                    || r.active_processes != 0
                    || (r.evidence_source != "live_job_object"
                        && r.evidence_source != "watchdog_job_object")
                    || r.evidence_digest.len() != 64
            })
        {
            return Err("verified watchdog quiescence evidence required".into());
        }
        let summary = quiescence_records
            .iter()
            .map(|r| format!("{}:{}", r.containment_instance_id, r.evidence_digest))
            .collect::<Vec<_>>()
            .join(";");
        Self::debug_canonical(
            resolution_id,
            session_id,
            workspace_id,
            project_id,
            "job_object_quiescence_witness",
            "windows_job_object_watchdog".to_string(),
            Some(root_pid),
            Some(creation_time_100ns),
            observed_at,
            &summary,
        )
    }

    pub fn from_confirmed_exit_or_absence(
        resolution_id: String,
        session_id: String,
        workspace_id: String,
        project_id: String,
        observed_at: i64,
        exit_confirmed: bool,
    ) -> Result<Self, StoreError> {
        if !exit_confirmed
            || session_id.trim().is_empty()
            || workspace_id.trim().is_empty()
            || project_id.trim().is_empty()
            || observed_at <= 0
        {
            return Err("Confirmed debug process exit or absence required.".into());
        }
        Self::debug_canonical(
            resolution_id,
            session_id,
            workspace_id,
            project_id,
            "os_kernel_process_exit_verified",
            "windows_job_object_kill_on_close".to_string(),
            None,
            None,
            observed_at,
            "exit_confirmed=true",
        )
    }

    pub fn evidence_digest(&self) -> &str {
        &self.evidence_digest
    }
}

#[derive(Debug, Clone)]
pub struct BuildRunRecord {
    pub build_id: String,
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub grant_id: i64,
    pub consent_id: String,
    pub assembly_name: String,
    pub target_framework: String,
    pub source_revision: String,
    pub csproj_sha256: String,
    pub staging_dir_name: Option<String>,
    pub lifecycle: String,
    pub dll_sha256: Option<String>,
    pub runtimeconfig_sha256: Option<String>,
    pub deps_sha256: Option<String>,
    pub recovery_required: bool,
    pub error_message: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct BuildProcessWitnessRecord {
    pub witness_id: i64,
    pub build_id: String,
    pub step: String,
    pub root_pid: u32,
    pub creation_time_100ns: u64,
    pub containment_kind: String,
    pub containment_instance_id: Option<String>,
    pub watchdog_pid: Option<u32>,
    pub watchdog_creation_time_100ns: Option<u64>,
    pub observed_at: i64,
    pub exited_at: Option<i64>,
    pub exit_code: Option<i64>,
    pub quiescence_proven: bool,
    pub remaining_active_processes: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct BuildWatchdogQuiescenceRecord {
    pub quiescence_id: String,
    pub build_id: String,
    pub step: String,
    pub containment_instance_id: String,
    pub owner_pid: u32,
    pub owner_creation_time_100ns: u64,
    pub watchdog_pid: u32,
    pub watchdog_creation_time_100ns: u64,
    pub worker_pid: u32,
    pub worker_creation_time_100ns: u64,
    pub active_processes: u32,
    pub quiescence_proven: bool,
    pub evidence_source: String,
    pub evidence_format_version: i64,
    pub observed_at: i64,
    pub evidence_digest: String,
}

#[derive(Debug, Clone)]
pub struct BuildRecoveryResolutionRecord {
    pub resolution_id: String,
    pub build_id: String,
    pub workspace_id: String,
    pub project_id: String,
    pub execution_identity: String,
    pub actor: String,
    pub evidence_kind: String,
    pub evidence_format_version: i64,
    pub evidence_digest: String,
    pub containment_mechanism: String,
    pub root_pid: Option<i64>,
    pub creation_time_100ns: Option<i64>,
    pub remaining_active_processes: i64,
    pub quiescence_proven: bool,
    pub observed_at: i64,
    pub resolved_at: i64,
}

/// Backend-verified build recovery evidence with a private construction boundary.
/// Unverified or frontend-supplied digests cannot construct this type.
#[derive(Debug, Clone)]
pub struct VerifiedBuildRecoveryEvidence {
    resolution_id: String,
    build_id: String,
    workspace_id: String,
    project_id: String,
    execution_identity: String,
    evidence_kind: String,
    evidence_format_version: i64,
    evidence_digest: String,
    containment_mechanism: String,
    root_pid: Option<u32>,
    creation_time_100ns: Option<u64>,
    observed_at: i64,
}

fn sha256_hex_db(data: &[u8]) -> String {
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
    h.iter().map(|v| format!("{v:08X}")).collect()
}

impl VerifiedBuildRecoveryEvidence {
    #[allow(clippy::too_many_arguments)]
    fn build_canonical(
        resolution_id: String,
        build_id: String,
        workspace_id: String,
        project_id: String,
        execution_identity: String,
        evidence_kind: &'static str,
        containment_mechanism: String,
        root_pid: Option<u32>,
        creation_time_100ns: Option<u64>,
        observed_at: i64,
        detail: &str,
    ) -> Result<Self, StoreError> {
        if resolution_id.trim().is_empty()
            || build_id.trim().is_empty()
            || workspace_id.trim().is_empty()
            || project_id.trim().is_empty()
            || execution_identity.trim().is_empty()
            || containment_mechanism.trim().is_empty()
            || observed_at <= 0
        {
            return Err("invalid recovery evidence metadata".into());
        }
        let canonical = format!(
            "v=1\nresolution_id={resolution_id}\nbuild_id={build_id}\nworkspace_id={workspace_id}\nproject_id={project_id}\nexecution_identity={execution_identity}\nevidence_kind={evidence_kind}\ncontainment_mechanism={containment_mechanism}\nroot_pid={}\ncreation_time_100ns={}\nobserved_at={observed_at}\ndetail={detail}\n",
            root_pid.unwrap_or(0),
            creation_time_100ns.unwrap_or(0),
        );
        let evidence_digest = sha256_hex_db(canonical.as_bytes());
        Ok(Self {
            resolution_id,
            build_id,
            workspace_id,
            project_id,
            execution_identity,
            evidence_kind: evidence_kind.to_string(),
            evidence_format_version: 1,
            evidence_digest,
            containment_mechanism,
            root_pid,
            creation_time_100ns,
            observed_at,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_job_object_witness(
        resolution_id: String,
        build_id: String,
        workspace_id: String,
        project_id: String,
        execution_identity: String,
        root_pid: u32,
        creation_time_100ns: u64,
        remaining_active_processes: u32,
        quiescence_proven: bool,
        observed_at: i64,
    ) -> Result<Self, StoreError> {
        if !quiescence_proven
            || remaining_active_processes != 0
            || root_pid == 0
            || creation_time_100ns == 0
        {
            return Err("Job Object witness has not proven quiescence".into());
        }
        Self::build_canonical(
            resolution_id,
            build_id,
            workspace_id,
            project_id,
            execution_identity,
            "job_object_quiescence_witness",
            "windows_job_object_kill_on_close".to_string(),
            Some(root_pid),
            Some(creation_time_100ns),
            observed_at,
            "remaining_active_processes=0;quiescence_proven=true",
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_watchdog_quiescence(
        resolution_id: String,
        build_id: String,
        workspace_id: String,
        project_id: String,
        execution_identity: String,
        root_pid: u32,
        creation_time_100ns: u64,
        quiescence_records: &[BuildWatchdogQuiescenceRecord],
        observed_at: i64,
    ) -> Result<Self, StoreError> {
        if quiescence_records.is_empty()
            || root_pid == 0
            || creation_time_100ns == 0
            || quiescence_records.iter().any(|r| {
                r.build_id != build_id
                    || !r.quiescence_proven
                    || r.active_processes != 0
                    || (r.evidence_source != "live_job_object"
                        && r.evidence_source != "watchdog_job_object")
                    || r.evidence_digest.len() != 64
            })
        {
            return Err("verified watchdog quiescence evidence required".into());
        }
        let summary = quiescence_records
            .iter()
            .map(|r| {
                format!(
                    "{}:{}:{}",
                    r.step, r.containment_instance_id, r.evidence_digest
                )
            })
            .collect::<Vec<_>>()
            .join(";");
        Self::build_canonical(
            resolution_id,
            build_id,
            workspace_id,
            project_id,
            execution_identity,
            "job_object_quiescence_witness",
            "windows_job_object_watchdog".to_string(),
            Some(root_pid),
            Some(creation_time_100ns),
            observed_at,
            &summary,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_pre_spawn_absence(
        resolution_id: String,
        build_id: String,
        workspace_id: String,
        project_id: String,
        execution_identity: String,
        observed_at: i64,
        staging_absent_confirmed: bool,
    ) -> Result<Self, StoreError> {
        if !staging_absent_confirmed {
            return Err("pre-spawn recovery requires confirmed absence of staging directory and worker dispatch".into());
        }
        Self::build_canonical(
            resolution_id,
            build_id,
            workspace_id,
            project_id,
            execution_identity,
            "pre_spawn_no_worker_dispatched",
            "windows_job_object_kill_on_close".to_string(),
            None,
            None,
            observed_at,
            "witnesses=0;staging_absent=true",
        )
    }

    pub fn resolution_id(&self) -> &str {
        &self.resolution_id
    }

    pub fn build_id(&self) -> &str {
        &self.build_id
    }

    pub fn evidence_kind(&self) -> &str {
        &self.evidence_kind
    }

    pub fn evidence_digest(&self) -> &str {
        &self.evidence_digest
    }
}

impl<'r> FromRow<'r, SqliteRow> for ExternalDebugSessionRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            session_id: row.try_get("session_id")?,
            actor: row.try_get("actor")?,
            workspace_id: row.try_get("workspace_id")?,
            project_id: row.try_get("project_id")?,
            grant_id: row.try_get("grant_id")?,
            adapter: row.try_get("adapter")?,
            adapter_sha256: row.try_get("adapter_sha256")?,
            artifact_path: row.try_get("artifact_path")?,
            artifact_sha256: row.try_get("artifact_sha256")?,
            source_revision: row.try_get("source_revision")?,
            generation: row.try_get("generation")?,
            lifecycle: row.try_get("lifecycle")?,
            recovery_required: row.try_get::<i64, _>("recovery_required")? != 0,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for DebugProcessWitnessRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            witness_id: row.try_get("witness_id")?,
            session_id: row.try_get("session_id")?,
            containment_kind: row.try_get("containment_kind")?,
            root_pid: row.try_get::<i64, _>("root_pid")? as u32,
            creation_time_100ns: row.try_get::<i64, _>("creation_time_100ns")? as u64,
            containment_instance_id: row.try_get("containment_instance_id")?,
            watchdog_pid: row.try_get::<i64, _>("watchdog_pid")? as u32,
            watchdog_creation_time_100ns: row.try_get::<i64, _>("watchdog_creation_time_100ns")?
                as u64,
            observed_at: row.try_get("observed_at")?,
            exited_at: row.try_get("exited_at")?,
            exit_code: row.try_get("exit_code")?,
            quiescence_proven: row.try_get::<i64, _>("quiescence_proven")? != 0,
            remaining_active_processes: row.try_get("remaining_active_processes")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for ExecutionProcessWitnessRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            witness_id: row.try_get("witness_id")?,
            execution_id: row.try_get("execution_id")?,
            containment_kind: row.try_get("containment_kind")?,
            root_pid: row.try_get::<i64, _>("root_pid")? as u32,
            creation_time_100ns: row.try_get::<i64, _>("creation_time_100ns")? as u64,
            observed_at: row.try_get("observed_at")?,
            exited_at: row.try_get("exited_at")?,
            exit_code: row.try_get("exit_code")?,
            quiescence_proven: row.try_get::<i64, _>("quiescence_proven")? != 0,
            remaining_active_processes: row.try_get("remaining_active_processes")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for ExecutionRecoveryResolutionRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            id: row.try_get("id")?,
            execution_id: row.try_get("execution_id")?,
            workspace_id: row.try_get("workspace_id")?,
            actor: row.try_get("actor")?,
            evidence_kind: row.try_get("evidence_kind")?,
            evidence_digest: row.try_get("evidence_digest")?,
            resolved_at: row.try_get("resolved_at")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for DebugWatchdogQuiescenceRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            quiescence_id: row.try_get("quiescence_id")?,
            session_id: row.try_get("session_id")?,
            containment_instance_id: row.try_get("containment_instance_id")?,
            owner_pid: row.try_get::<i64, _>("owner_pid")? as u32,
            owner_creation_time_100ns: row.try_get::<i64, _>("owner_creation_time_100ns")? as u64,
            watchdog_pid: row.try_get::<i64, _>("watchdog_pid")? as u32,
            watchdog_creation_time_100ns: row.try_get::<i64, _>("watchdog_creation_time_100ns")?
                as u64,
            worker_pid: row.try_get::<i64, _>("worker_pid")? as u32,
            worker_creation_time_100ns: row.try_get::<i64, _>("worker_creation_time_100ns")? as u64,
            active_processes: row.try_get::<i64, _>("active_processes")? as u32,
            quiescence_proven: row.try_get::<i64, _>("quiescence_proven")? != 0,
            evidence_source: row.try_get("evidence_source")?,
            evidence_format_version: row.try_get("evidence_format_version")?,
            observed_at: row.try_get("observed_at")?,
            evidence_digest: row.try_get("evidence_digest")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for DebugRecoveryResolutionRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            resolution_id: row.try_get("resolution_id")?,
            session_id: row.try_get("session_id")?,
            workspace_id: row.try_get("workspace_id")?,
            project_id: row.try_get("project_id")?,
            actor: row.try_get("actor")?,
            evidence_kind: row.try_get("evidence_kind")?,
            evidence_format_version: row.try_get("evidence_format_version")?,
            evidence_digest: row.try_get("evidence_digest")?,
            containment_mechanism: row.try_get("containment_mechanism")?,
            root_pid: row.try_get("root_pid")?,
            creation_time_100ns: row.try_get("creation_time_100ns")?,
            observed_at: row.try_get("observed_at")?,
            resolved_at: row.try_get("resolved_at")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for BuildRunRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            build_id: row.try_get("build_id")?,
            actor: row.try_get("actor")?,
            workspace_id: row.try_get("workspace_id")?,
            project_id: row.try_get("project_id")?,
            grant_id: row.try_get("grant_id")?,
            consent_id: row.try_get("consent_id")?,
            assembly_name: row.try_get("assembly_name")?,
            target_framework: row.try_get("target_framework")?,
            source_revision: row.try_get("source_revision")?,
            csproj_sha256: row.try_get("csproj_sha256")?,
            staging_dir_name: row.try_get("staging_dir_name")?,
            lifecycle: row.try_get("lifecycle")?,
            dll_sha256: row.try_get("dll_sha256")?,
            runtimeconfig_sha256: row.try_get("runtimeconfig_sha256")?,
            deps_sha256: row.try_get("deps_sha256")?,
            recovery_required: row.try_get::<i64, _>("recovery_required")? != 0,
            error_message: row.try_get("error_message")?,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for BuildProcessWitnessRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            witness_id: row.try_get("witness_id")?,
            build_id: row.try_get("build_id")?,
            step: row.try_get("step")?,
            root_pid: row.try_get::<i64, _>("root_pid")? as u32,
            creation_time_100ns: row.try_get::<i64, _>("creation_time_100ns")? as u64,
            containment_kind: row.try_get("containment_kind")?,
            containment_instance_id: row.try_get("containment_instance_id")?,
            watchdog_pid: row
                .try_get::<Option<i64>, _>("watchdog_pid")?
                .map(|v| v as u32),
            watchdog_creation_time_100ns: row
                .try_get::<Option<i64>, _>("watchdog_creation_time_100ns")?
                .map(|v| v as u64),
            observed_at: row.try_get("observed_at")?,
            exited_at: row.try_get("exited_at")?,
            exit_code: row.try_get("exit_code")?,
            quiescence_proven: row.try_get::<i64, _>("quiescence_proven")? != 0,
            remaining_active_processes: row.try_get("remaining_active_processes")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for BuildWatchdogQuiescenceRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            quiescence_id: row.try_get("quiescence_id")?,
            build_id: row.try_get("build_id")?,
            step: row.try_get("step")?,
            containment_instance_id: row.try_get("containment_instance_id")?,
            owner_pid: row.try_get::<i64, _>("owner_pid")? as u32,
            owner_creation_time_100ns: row.try_get::<i64, _>("owner_creation_time_100ns")? as u64,
            watchdog_pid: row.try_get::<i64, _>("watchdog_pid")? as u32,
            watchdog_creation_time_100ns: row.try_get::<i64, _>("watchdog_creation_time_100ns")?
                as u64,
            worker_pid: row.try_get::<i64, _>("worker_pid")? as u32,
            worker_creation_time_100ns: row.try_get::<i64, _>("worker_creation_time_100ns")? as u64,
            active_processes: row.try_get::<i64, _>("active_processes")? as u32,
            quiescence_proven: row.try_get::<i64, _>("quiescence_proven")? != 0,
            evidence_source: row.try_get("evidence_source")?,
            evidence_format_version: row.try_get("evidence_format_version")?,
            observed_at: row.try_get("observed_at")?,
            evidence_digest: row.try_get("evidence_digest")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for BuildRecoveryResolutionRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            resolution_id: row.try_get("resolution_id")?,
            build_id: row.try_get("build_id")?,
            workspace_id: row.try_get("workspace_id")?,
            project_id: row.try_get("project_id")?,
            execution_identity: row.try_get("execution_identity")?,
            actor: row.try_get("actor")?,
            evidence_kind: row.try_get("evidence_kind")?,
            evidence_format_version: row.try_get("evidence_format_version")?,
            evidence_digest: row.try_get("evidence_digest")?,
            containment_mechanism: row.try_get("containment_mechanism")?,
            root_pid: row.try_get("root_pid")?,
            creation_time_100ns: row.try_get("creation_time_100ns")?,
            remaining_active_processes: row.try_get("remaining_active_processes")?,
            quiescence_proven: row.try_get::<i64, _>("quiescence_proven")? != 0,
            observed_at: row.try_get("observed_at")?,
            resolved_at: row.try_get("resolved_at")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for BatchRunRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            batch_id: row.try_get("batch_id")?,
            workspace_id: row.try_get("workspace_id")?,
            project_id: row.try_get("project_id")?,
            actor: row.try_get("actor")?,
            runtime: row.try_get("runtime")?,
            collision_policy: row.try_get("collision_policy")?,
            max_concurrency: row.try_get("max_concurrency")?,
            lifecycle: row.try_get("lifecycle")?,
            halted_on_unknown: row.try_get::<i64, _>("halted_on_unknown")? != 0,
            recovery_required: row.try_get::<i64, _>("recovery_required")? != 0,
            item_count: row.try_get("item_count")?,
            completed_count: row.try_get("completed_count")?,
            failed_count: row.try_get("failed_count")?,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}

impl<'r> FromRow<'r, SqliteRow> for BatchItemRecord {
    fn from_row(row: &'r SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            batch_id: row.try_get("batch_id")?,
            item_id: row.try_get("item_id")?,
            runtime: row.try_get("runtime")?,
            execution_id: row.try_get("execution_id")?,
            consent_id: row.try_get("consent_id")?,
            item_order: row.try_get("item_order")?,
            source_path: row.try_get("source_path")?,
            output_path: row.try_get("output_path")?,
            collision_policy: row.try_get("collision_policy")?,
            lifecycle: row.try_get("lifecycle")?,
            rpc_outcome: row.try_get("rpc_outcome")?,
            partial_completion: row.try_get::<i64, _>("partial_completion")? != 0,
            recovery_required: row.try_get::<i64, _>("recovery_required")? != 0,
            detail: row.try_get("detail")?,
        })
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
