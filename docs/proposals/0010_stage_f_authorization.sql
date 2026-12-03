-- Proposed Migration 0010 (INACTIVE / NOT REGISTERED)
-- Stage F Authorization Scopes: build_workspace, debug_external
-- Note: External batch reuses execute_runtime + per-item runtime_consents + batch_runs/batch_items.

PRAGMA foreign_keys = OFF;

-- 1. Extend authorization_grants scope CHECK constraint to include build_workspace and debug_external
CREATE TABLE authorization_grants_0010 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN (
        'workbench_read',
        'workbench_write',
        'execute_mock',
        'execute_runtime',
        'build_workspace',
        'debug_external'
    )),
    expires_at INTEGER NOT NULL,
    revoked_at INTEGER
);

INSERT INTO authorization_grants_0010 (id, actor, workspace_id, scope, expires_at, revoked_at)
SELECT id, actor, workspace_id, scope, expires_at, revoked_at FROM authorization_grants;

DROP TABLE authorization_grants;
ALTER TABLE authorization_grants_0010 RENAME TO authorization_grants;

-- 2. Durable build_runs table (separate from execution_runs)
CREATE TABLE IF NOT EXISTS build_runs (
    build_id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id),
    assembly_name TEXT NOT NULL,
    target_framework TEXT NOT NULL CHECK (target_framework = 'net10.0'),
    source_revision TEXT NOT NULL,
    csproj_sha256 TEXT NOT NULL,
    lifecycle TEXT NOT NULL CHECK (lifecycle IN ('queued', 'running', 'completed', 'failed', 'cancelled', 'unknown')),
    dll_sha256 TEXT,
    runtimeconfig_sha256 TEXT,
    deps_sha256 TEXT,
    recovery_required INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id)
);

PRAGMA foreign_keys = ON;

-- 3. Durable external_debug_sessions table
CREATE TABLE IF NOT EXISTS external_debug_sessions (
    session_id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id),
    adapter TEXT NOT NULL CHECK (adapter IN ('netcoredbg', 'debugpy')),
    adapter_sha256 TEXT NOT NULL,
    artifact_path TEXT NOT NULL,
    artifact_sha256 TEXT NOT NULL,
    source_revision TEXT NOT NULL,
    generation INTEGER NOT NULL DEFAULT 1,
    lifecycle TEXT NOT NULL CHECK (lifecycle IN ('starting', 'paused', 'running', 'terminated', 'unknown')),
    recovery_required INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id)
);

PRAGMA foreign_keys = ON;
