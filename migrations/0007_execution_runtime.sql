-- 0007_execution_runtime — Stage A mock execution, durable logs, recovery & batch persistence
-- Mock-only scope (`execute_mock`); `execute_runtime` and `execute_native` remain unactivated.

CREATE TABLE authorization_grants_exec (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN ('connect_read_only', 'workbench_write', 'execute_mock')),
    expires_at INTEGER NOT NULL CHECK (expires_at > 0),
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0)
) STRICT;

INSERT INTO authorization_grants_exec(id, actor, workspace_id, scope, expires_at, revoked_at)
    SELECT id, actor, workspace_id, scope, expires_at, revoked_at FROM authorization_grants;

DROP TABLE authorization_grants;

ALTER TABLE authorization_grants_exec RENAME TO authorization_grants;

CREATE INDEX authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);

-- Enforce project-to-workspace ownership at the foreign-key level.
CREATE UNIQUE INDEX projects_id_workspace_idx
    ON projects(id, workspace_id);

CREATE TABLE execution_runs (
    execution_id TEXT PRIMARY KEY NOT NULL CHECK (length(execution_id) BETWEEN 1 AND 128),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    project_id TEXT NOT NULL CHECK (length(project_id) BETWEEN 1 AND 64),
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    runtime TEXT NOT NULL CHECK (runtime IN ('mock')),
    session_id TEXT NOT NULL CHECK (length(session_id) > 0),
    generation INTEGER NOT NULL CHECK (generation >= 1),
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id) ON DELETE RESTRICT,
    grant_scope TEXT NOT NULL CHECK (grant_scope IN ('execute_mock')),
    context_id TEXT NOT NULL CHECK (length(context_id) > 0),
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
    )
) STRICT;

CREATE INDEX execution_runs_workspace_idx
    ON execution_runs(workspace_id, created_at DESC);

CREATE TABLE execution_recovery_resolutions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    execution_id TEXT NOT NULL UNIQUE REFERENCES execution_runs(execution_id) ON DELETE RESTRICT,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    evidence_kind TEXT NOT NULL CHECK (length(evidence_kind) > 0),
    evidence_digest TEXT NOT NULL CHECK (length(evidence_digest) = 64),
    resolved_at INTEGER NOT NULL CHECK (resolved_at > 0)
) STRICT;

-- Terminal-state immutability and stale generation protection.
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

-- Unresolved recovery records cannot be deleted by eviction or workspace cleanup.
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

CREATE TABLE execution_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    execution_id TEXT NOT NULL REFERENCES execution_runs(execution_id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    sequence INTEGER NOT NULL CHECK (sequence BETWEEN 1 AND 2000),
    text TEXT NOT NULL CHECK (length(text) <= 1024),
    UNIQUE(execution_id, sequence)
) STRICT;

CREATE TABLE batch_runs (
    batch_id TEXT PRIMARY KEY NOT NULL CHECK (length(batch_id) BETWEEN 1 AND 128),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    project_id TEXT NOT NULL CHECK (length(project_id) BETWEEN 1 AND 64),
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    runtime TEXT NOT NULL CHECK (runtime IN ('mock')),
    collision_policy TEXT NOT NULL CHECK (collision_policy IN ('fail', 'skip', 'overwriteWithApproval')),
    item_count INTEGER NOT NULL CHECK (item_count >= 0 AND item_count <= 256),
    completed_count INTEGER NOT NULL DEFAULT 0 CHECK (completed_count >= 0),
    failed_count INTEGER NOT NULL DEFAULT 0 CHECK (failed_count >= 0),
    created_at INTEGER NOT NULL CHECK (created_at > 0),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id) ON DELETE RESTRICT
) STRICT;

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
