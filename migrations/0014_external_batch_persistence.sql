-- 0014_external_batch_persistence — Durable Stage F3 mixed-runtime batch linkage,
-- per-item runtime consent linkage, and startup recovery reconciliation.
-- Foreign-key ON compatible table reconstruction preserving 0001..0013 and existing batch history.

CREATE TABLE _tmp_batch_items_0014 AS SELECT * FROM batch_items;
CREATE TABLE _tmp_batch_runs_0014 AS SELECT * FROM batch_runs;

DROP TABLE batch_items;
DROP TABLE batch_runs;

CREATE TABLE batch_runs (
    batch_id TEXT PRIMARY KEY NOT NULL CHECK (length(batch_id) BETWEEN 1 AND 128),
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE RESTRICT,
    project_id TEXT NOT NULL CHECK (length(project_id) BETWEEN 1 AND 64),
    actor TEXT NOT NULL CHECK (length(actor) > 0),
    runtime TEXT NOT NULL CHECK (runtime IN ('mock', 'mixed', 'dotnet', 'nodejs', 'python')),
    collision_policy TEXT NOT NULL CHECK (collision_policy IN ('fail', 'skip', 'stop', 'overwriteWithApproval')),
    max_concurrency INTEGER NOT NULL DEFAULT 1 CHECK (max_concurrency BETWEEN 1 AND 2),
    lifecycle TEXT NOT NULL DEFAULT 'completed' CHECK (lifecycle IN ('running', 'completed', 'failed', 'cancelled', 'unknown')),
    halted_on_unknown INTEGER NOT NULL DEFAULT 0 CHECK (halted_on_unknown IN (0, 1)),
    recovery_required INTEGER NOT NULL DEFAULT 0 CHECK (recovery_required IN (0, 1)),
    item_count INTEGER NOT NULL CHECK (item_count >= 0 AND item_count <= 256),
    completed_count INTEGER NOT NULL DEFAULT 0 CHECK (completed_count >= 0),
    failed_count INTEGER NOT NULL DEFAULT 0 CHECK (failed_count >= 0),
    created_at INTEGER NOT NULL CHECK (created_at > 0),
    updated_at INTEGER NOT NULL CHECK (updated_at >= created_at),
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id) ON DELETE RESTRICT
) STRICT;

INSERT INTO batch_runs(
    batch_id, workspace_id, project_id, actor, runtime,
    collision_policy, max_concurrency, lifecycle, halted_on_unknown, recovery_required,
    item_count, completed_count, failed_count, created_at, updated_at
)
SELECT
    batch_id, workspace_id, project_id, actor, runtime,
    collision_policy, 1, 'completed', 0, 0,
    item_count, completed_count, failed_count, created_at, created_at
FROM _tmp_batch_runs_0014;

CREATE TABLE batch_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    batch_id TEXT NOT NULL REFERENCES batch_runs(batch_id) ON DELETE CASCADE,
    item_id TEXT NOT NULL CHECK (length(item_id) BETWEEN 1 AND 128),
    runtime TEXT NOT NULL DEFAULT 'mock' CHECK (runtime IN ('mock', 'dotnet', 'nodejs', 'python')),
    execution_id TEXT REFERENCES execution_runs(execution_id) ON DELETE RESTRICT,
    consent_id TEXT REFERENCES runtime_consents(consent_id) ON DELETE RESTRICT,
    item_order INTEGER NOT NULL CHECK (item_order >= 0 AND item_order < 256),
    source_path TEXT NOT NULL,
    output_path TEXT NOT NULL,
    collision_policy TEXT NOT NULL CHECK (collision_policy IN ('fail', 'skip', 'stop', 'overwriteWithApproval')),
    lifecycle TEXT NOT NULL CHECK (lifecycle IN ('queued', 'running', 'completed', 'failed', 'cancelled', 'skipped', 'collisionRefused', 'unknown')),
    rpc_outcome TEXT NOT NULL CHECK (rpc_outcome IN ('NOT_DISPATCHED', 'SUCCEEDED', 'FAILED', 'UNKNOWN')),
    partial_completion INTEGER NOT NULL DEFAULT 0 CHECK (partial_completion IN (0, 1)),
    recovery_required INTEGER NOT NULL DEFAULT 0 CHECK (recovery_required IN (0, 1)),
    detail TEXT NOT NULL DEFAULT '',
    UNIQUE(batch_id, item_id),
    UNIQUE(batch_id, item_order)
) STRICT;

INSERT INTO batch_items(
    id, batch_id, item_id, runtime, execution_id, consent_id, item_order, source_path, output_path,
    collision_policy, lifecycle, rpc_outcome, partial_completion, recovery_required, detail
)
SELECT
    i.id,
    i.batch_id,
    i.item_id,
    COALESCE((SELECT r.runtime FROM _tmp_batch_runs_0014 r WHERE r.batch_id = i.batch_id), 'mock'),
    i.execution_id,
    NULL,
    i.item_order,
    i.source_path,
    i.output_path,
    i.collision_policy,
    i.lifecycle,
    i.rpc_outcome,
    i.partial_completion,
    i.recovery_required,
    i.detail
FROM _tmp_batch_items_0014 i;

DROP TABLE _tmp_batch_items_0014;
DROP TABLE _tmp_batch_runs_0014;

CREATE INDEX IF NOT EXISTS batch_runs_workspace_idx
    ON batch_runs(workspace_id, created_at DESC);

CREATE INDEX IF NOT EXISTS batch_items_execution_idx
    ON batch_items(execution_id);

CREATE TRIGGER IF NOT EXISTS batch_runs_protect_unresolved_recovery
BEFORE DELETE ON batch_runs
WHEN OLD.recovery_required = 1
BEGIN
    SELECT RAISE(ABORT, 'unresolved batch recovery cannot be deleted');
END;
