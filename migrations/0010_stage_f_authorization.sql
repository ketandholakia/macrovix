-- Migration 0010: Stage F Authorization Scopes & Build/Debug Persistence
-- Foreign-key ON compatible table reconstruction (no PRAGMA foreign_keys = OFF needed).

-- 1. Reconstruct authorization_grants + dependent runtime_consents in dependency order
CREATE TABLE authorization_grants_0010 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    scope TEXT NOT NULL CHECK (scope IN (
        'connect_read_only',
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

CREATE TABLE runtime_consents_0010 (
    consent_id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    grant_id INTEGER NOT NULL REFERENCES authorization_grants_0010(id),
    runtime TEXT NOT NULL CHECK (runtime IN ('dotnet', 'nodejs', 'python')),
    executable_sha256 TEXT NOT NULL,
    artifact_sha256 TEXT NOT NULL,
    dependency_manifest_sha256 TEXT NOT NULL,
    artifact_path TEXT NOT NULL,
    canonical_arguments TEXT NOT NULL,
    context_id TEXT NOT NULL,
    issued_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    revoked_at INTEGER CHECK (revoked_at IS NULL OR revoked_at > 0),
    consumed_at INTEGER,
    consumed_execution_id TEXT,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id)
);

INSERT INTO runtime_consents_0010
SELECT
    consent_id, actor, workspace_id, project_id, grant_id, runtime,
    executable_sha256, artifact_sha256, dependency_manifest_sha256,
    artifact_path, canonical_arguments, context_id, issued_at, expires_at,
    revoked_at, consumed_at, consumed_execution_id
FROM runtime_consents;

DROP TABLE runtime_consents;
DROP TABLE authorization_grants;

ALTER TABLE authorization_grants_0010 RENAME TO authorization_grants;
ALTER TABLE runtime_consents_0010 RENAME TO runtime_consents;

CREATE INDEX IF NOT EXISTS authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);

CREATE INDEX IF NOT EXISTS idx_runtime_consents_scope
    ON runtime_consents(workspace_id, project_id, runtime, expires_at);

CREATE TRIGGER IF NOT EXISTS trg_runtime_consents_prevent_delete_consumed
BEFORE DELETE ON runtime_consents
FOR EACH ROW
WHEN OLD.consumed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'consumed runtime consents are immutable');
END;

CREATE TRIGGER IF NOT EXISTS trg_runtime_consents_prevent_reconsume
BEFORE UPDATE ON runtime_consents
FOR EACH ROW
WHEN OLD.consumed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'consumed runtime consents cannot be modified');
END;

-- 2. Single-use build_consents table (separate from runtime_consents)
CREATE TABLE IF NOT EXISTS build_consents (
    consent_id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id),
    assembly_name TEXT NOT NULL,
    target_framework TEXT NOT NULL CHECK (target_framework = 'net10.0'),
    source_revision TEXT NOT NULL,
    csproj_sha256 TEXT NOT NULL,
    dotnet_sha256 TEXT NOT NULL,
    issued_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    consumed_at INTEGER,
    consumed_build_id TEXT,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id)
);

CREATE TRIGGER IF NOT EXISTS trg_build_consents_prevent_delete_consumed
BEFORE DELETE ON build_consents
FOR EACH ROW
WHEN OLD.consumed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'consumed build consents are immutable');
END;

CREATE TRIGGER IF NOT EXISTS trg_build_consents_prevent_reconsume
BEFORE UPDATE ON build_consents
FOR EACH ROW
WHEN OLD.consumed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'consumed build consents cannot be modified');
END;

-- 3. Durable build_runs table
CREATE TABLE IF NOT EXISTS build_runs (
    build_id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    grant_id INTEGER NOT NULL REFERENCES authorization_grants(id),
    consent_id TEXT NOT NULL REFERENCES build_consents(consent_id),
    assembly_name TEXT NOT NULL,
    target_framework TEXT NOT NULL CHECK (target_framework = 'net10.0'),
    source_revision TEXT NOT NULL,
    csproj_sha256 TEXT NOT NULL,
    lifecycle TEXT NOT NULL CHECK (lifecycle IN ('queued', 'running', 'completed', 'failed', 'cancelled', 'unknown')),
    dll_sha256 TEXT,
    runtimeconfig_sha256 TEXT,
    deps_sha256 TEXT,
    recovery_required INTEGER NOT NULL DEFAULT 0,
    error_message TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id)
);

CREATE INDEX IF NOT EXISTS idx_build_runs_project
    ON build_runs(workspace_id, project_id, created_at DESC);

CREATE TRIGGER IF NOT EXISTS trg_build_runs_prevent_delete_recovery
BEFORE DELETE ON build_runs
FOR EACH ROW
WHEN OLD.recovery_required = 1
BEGIN
    SELECT RAISE(ABORT, 'unresolved build recovery cannot be deleted');
END;

-- 4. Durable external_debug_sessions table (inactive until Stage F2)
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
