-- 0008_external_runtime_consent — Durable artifact-bound consent & external runtime persistence
-- Preserves all existing 0007 grants, execution_runs, logs, recovery resolutions, and batch tables.
-- `execute_runtime` is representable for controlled qualification only; `execute_native` remains disallowed.

-- 1. Snapshot child tables and execution_runs before altering authorization_grants / execution_runs
--    so foreign_keys=ON remains satisfied throughout the upgrade.
CREATE TABLE _tmp_recovery_0008 AS SELECT * FROM execution_recovery_resolutions;
CREATE TABLE _tmp_logs_0008 AS SELECT * FROM execution_logs;
CREATE TABLE _tmp_batch_items_0008 AS SELECT * FROM batch_items;
CREATE TABLE _tmp_runs_0008 AS SELECT * FROM execution_runs;

DROP TABLE execution_recovery_resolutions;
DROP TABLE execution_logs;
DROP TABLE batch_items;
DROP TABLE execution_runs;

-- 2. Extend authorization_grants to allow 'execute_runtime' while preserving all existing rows & indexes.
CREATE TABLE authorization_grants_0008 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN ('connect_read_only', 'workbench_write', 'execute_mock', 'execute_runtime')),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
) STRICT;

INSERT INTO authorization_grants_0008(id, actor, workspace_id, scope, expires_at, revoked_at)
    SELECT id, actor, workspace_id, scope, expires_at, revoked_at FROM authorization_grants;

DROP TABLE authorization_grants;
ALTER TABLE authorization_grants_0008 RENAME TO authorization_grants;

CREATE INDEX authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);

-- 3. Durable single-use artifact-bound runtime consents.
CREATE TABLE runtime_consents (
    consent_id TEXT PRIMARY KEY NOT NULL CHECK (length(consent_id) BETWEEN 1 AND 128),
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    project_id TEXT NOT NULL CHECK (length(project_id) BETWEEN 1 AND 64),
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id) ON DELETE RESTRICT,
    runtime TEXT NOT NULL CHECK (runtime IN ('dotnet', 'nodejs')),
    executable_sha256 TEXT NOT NULL CHECK (length(executable_sha256) = 64),
    artifact_sha256 TEXT NOT NULL CHECK (length(artifact_sha256) = 64),
    dependency_manifest_sha256 TEXT NOT NULL CHECK (length(dependency_manifest_sha256) = 64),
    artifact_path TEXT NOT NULL CHECK (length(artifact_path) > 0),
    canonical_arguments TEXT NOT NULL,
    context_id TEXT NOT NULL CHECK (length(context_id) > 0),
    issued_at INTEGER NOT NULL CHECK (issued_at > 0),
    expires_at INTEGER NOT NULL CHECK (expires_at > issued_at),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0),
    consumed_at INTEGER CHECK (consumed_at IS NULL OR consumed_at > 0),
    consumed_execution_id TEXT UNIQUE CHECK (consumed_execution_id IS NULL OR length(consumed_execution_id) BETWEEN 1 AND 128),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id) ON DELETE RESTRICT
) STRICT;

CREATE INDEX runtime_consents_lookup_idx
    ON runtime_consents(workspace_id, project_id, actor, runtime);

CREATE TRIGGER runtime_consents_single_use_immutable
BEFORE UPDATE ON runtime_consents
WHEN OLD.consumed_at IS NOT NULL OR OLD.revoked_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'runtime consent is single-use and immutable after consumption or revocation');
END;

CREATE TRIGGER runtime_consents_no_delete_consumed
BEFORE DELETE ON runtime_consents
WHEN OLD.consumed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'consumed runtime consent cannot be deleted');
END;

-- 4. Recreate execution_runs with external runtime support and restore all preserved rows.
CREATE TABLE execution_runs (
    execution_id TEXT PRIMARY KEY NOT NULL CHECK (length(execution_id) BETWEEN 1 AND 128),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    project_id TEXT NOT NULL CHECK (length(project_id) BETWEEN 1 AND 64),
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    runtime TEXT NOT NULL CHECK (runtime IN ('mock', 'dotnet', 'nodejs')),
    session_id TEXT NOT NULL CHECK (length(session_id) > 0),
    generation INTEGER NOT NULL CHECK (generation >= 1),
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id) ON DELETE RESTRICT,
    grant_scope TEXT NOT NULL CHECK (grant_scope IN ('execute_mock', 'execute_runtime')),
    context_id TEXT NOT NULL CHECK (length(context_id) > 0),
    consent_id TEXT UNIQUE REFERENCES runtime_consents(consent_id) ON DELETE RESTRICT,
    staged_artifact_sha256 TEXT CHECK (staged_artifact_sha256 IS NULL OR length(staged_artifact_sha256) = 64),
    lifecycle TEXT NOT NULL CHECK (lifecycle IN (
        'queued', 'validating', 'awaitingApproval', 'running',
        'completed', 'failed', 'cancelled', 'unknown'
    )),
    rpc_outcome TEXT NOT NULL CHECK (rpc_outcome IN ('NOT_DISPATCHED', 'SUCCEEDED', 'FAILED', 'UNKNOWN')),
    recovery_required INTEGER NOT NULL DEFAULT 0 CHECK (recovery_required IN (0, 1)),
    dispatch_intent INTEGER NOT NULL DEFAULT 0 CHECK (dispatch_intent IN (0, 1)),
    terminal_outcome TEXT NOT NULL DEFAULT '',
    error_code TEXT NOT NULL DEFAULT '',
    error_message TEXT NOT NULL DEFAULT '',
    log_line_count INTEGER NOT NULL DEFAULT 0 CHECK (log_line_count >= 0 AND log_line_count <= 2000),
    log_byte_count INTEGER NOT NULL DEFAULT 0 CHECK (log_byte_count >= 0 AND log_byte_count <= 524288),
    log_truncated INTEGER NOT NULL DEFAULT 0 CHECK (log_truncated IN (0, 1)),
    created_at INTEGER NOT NULL CHECK (created_at > 0),
    updated_at INTEGER NOT NULL CHECK (updated_at >= created_at),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id) ON DELETE RESTRICT,
    CHECK (
        (lifecycle IN ('queued', 'validating', 'awaitingApproval') AND rpc_outcome = 'NOT_DISPATCHED' AND recovery_required = 0)
        OR (lifecycle = 'running' AND dispatch_intent = 1 AND rpc_outcome = 'NOT_DISPATCHED' AND recovery_required = 0)
        OR (lifecycle = 'completed' AND dispatch_intent = 1 AND rpc_outcome = 'SUCCEEDED' AND recovery_required = 0)
        OR (lifecycle = 'failed' AND rpc_outcome IN ('NOT_DISPATCHED', 'FAILED') AND recovery_required = 0)
        OR (lifecycle = 'cancelled' AND dispatch_intent = 0 AND rpc_outcome = 'NOT_DISPATCHED' AND recovery_required = 0)
        OR (lifecycle = 'unknown' AND dispatch_intent = 1 AND rpc_outcome = 'UNKNOWN' AND recovery_required = 1)
    ),
    CHECK (
        (runtime = 'mock' AND grant_scope = 'execute_mock')
        OR (runtime IN ('dotnet', 'nodejs') AND grant_scope = 'execute_runtime' AND consent_id IS NOT NULL AND staged_artifact_sha256 IS NOT NULL)
    )
) STRICT;

INSERT INTO execution_runs(
    execution_id, workspace_id, project_id, actor, runtime, session_id,
    generation, grant_id, grant_scope, context_id, consent_id, staged_artifact_sha256,
    lifecycle, rpc_outcome, recovery_required, dispatch_intent, terminal_outcome,
    error_code, error_message, log_line_count, log_byte_count, log_truncated,
    created_at, updated_at
)
SELECT
    execution_id, workspace_id, project_id, actor, runtime, session_id,
    generation, grant_id, grant_scope, context_id, NULL, NULL,
    lifecycle, rpc_outcome, recovery_required, dispatch_intent, terminal_outcome,
    error_code, error_message, log_line_count, log_byte_count, log_truncated,
    created_at, updated_at
FROM _tmp_runs_0008;
DROP TABLE _tmp_runs_0008;

CREATE INDEX execution_runs_workspace_idx
    ON execution_runs(workspace_id, created_at DESC);

CREATE TRIGGER execution_runs_immutable_terminal
BEFORE UPDATE ON execution_runs
WHEN OLD.lifecycle IN ('completed', 'failed', 'cancelled', 'unknown')
BEGIN
    SELECT RAISE(ABORT, 'terminal execution state is immutable');
END;

CREATE TRIGGER execution_runs_no_stale_generation
BEFORE UPDATE ON execution_runs
WHEN NEW.generation < OLD.generation
BEGIN
    SELECT RAISE(ABORT, 'stale execution generation rejected');
END;

CREATE TRIGGER execution_runs_protect_unresolved_recovery
BEFORE DELETE ON execution_runs
WHEN OLD.recovery_required = 1
  AND NOT EXISTS (
      SELECT 1 FROM execution_recovery_resolutions r
      WHERE r.execution_id = OLD.execution_id
  )
BEGIN
    SELECT RAISE(ABORT, 'unresolved recovery record cannot be deleted');
END;

CREATE TABLE execution_recovery_resolutions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    execution_id TEXT NOT NULL UNIQUE REFERENCES execution_runs(execution_id) ON DELETE RESTRICT,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    evidence_kind TEXT NOT NULL CHECK (length(evidence_kind) > 0),
    evidence_digest TEXT NOT NULL CHECK (length(evidence_digest) = 64),
    resolved_at INTEGER NOT NULL CHECK (resolved_at > 0)
) STRICT;

INSERT INTO execution_recovery_resolutions(id, execution_id, workspace_id, actor, evidence_kind, evidence_digest, resolved_at)
    SELECT id, execution_id, workspace_id, actor, evidence_kind, evidence_digest, resolved_at FROM _tmp_recovery_0008;
DROP TABLE _tmp_recovery_0008;

CREATE TABLE execution_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    execution_id TEXT NOT NULL REFERENCES execution_runs(execution_id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    sequence INTEGER NOT NULL CHECK (sequence BETWEEN 1 AND 2000),
    text TEXT NOT NULL CHECK (length(text) <= 1024),
    UNIQUE(execution_id, sequence)
) STRICT;

INSERT INTO execution_logs(id, execution_id, workspace_id, actor, sequence, text)
    SELECT id, execution_id, workspace_id, actor, sequence, text FROM _tmp_logs_0008;
DROP TABLE _tmp_logs_0008;

CREATE TABLE batch_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    batch_id TEXT NOT NULL REFERENCES batch_runs(batch_id) ON DELETE CASCADE,
    item_id TEXT NOT NULL CHECK (length(item_id) BETWEEN 1 AND 128),
    execution_id TEXT REFERENCES execution_runs(execution_id) ON DELETE RESTRICT,
    item_order INTEGER NOT NULL CHECK (item_order >= 0 AND item_order < 256),
    source_path TEXT NOT NULL,
    output_path TEXT NOT NULL,
    collision_policy TEXT NOT NULL CHECK (collision_policy IN ('fail', 'skip', 'overwriteWithApproval')),
    lifecycle TEXT NOT NULL CHECK (lifecycle IN ('completed', 'failed', 'cancelled', 'skipped', 'collisionRefused', 'unknown')),
    rpc_outcome TEXT NOT NULL CHECK (rpc_outcome IN ('NOT_DISPATCHED', 'SUCCEEDED', 'FAILED', 'UNKNOWN')),
    partial_completion INTEGER NOT NULL DEFAULT 0 CHECK (partial_completion IN (0, 1)),
    recovery_required INTEGER NOT NULL DEFAULT 0 CHECK (recovery_required IN (0, 1)),
    detail TEXT NOT NULL DEFAULT '',
    UNIQUE(batch_id, item_id),
    UNIQUE(batch_id, item_order)
) STRICT;

INSERT INTO batch_items(
    id, batch_id, item_id, execution_id, item_order, source_path, output_path,
    collision_policy, lifecycle, rpc_outcome, partial_completion, recovery_required, detail
)
SELECT
    id, batch_id, item_id, execution_id, item_order, source_path, output_path,
    collision_policy, lifecycle, rpc_outcome, partial_completion, recovery_required, detail
FROM _tmp_batch_items_0008;
DROP TABLE _tmp_batch_items_0008;
