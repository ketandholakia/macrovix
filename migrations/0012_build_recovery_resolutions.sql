-- Migration 0012: Stage F1-R Durable Build Process Witnesses & Recovery Resolutions
-- Preserves all historical build_runs and build_consents rows; append-only recovery evidence.

ALTER TABLE build_runs ADD COLUMN staging_dir_name TEXT;

CREATE TABLE IF NOT EXISTS build_process_witnesses (
    witness_id INTEGER PRIMARY KEY AUTOINCREMENT,
    build_id TEXT NOT NULL REFERENCES build_runs(build_id),
    step TEXT NOT NULL CHECK (step IN ('restore', 'compile')),
    root_pid INTEGER NOT NULL CHECK (root_pid > 0),
    creation_time_100ns INTEGER NOT NULL CHECK (creation_time_100ns > 0),
    containment_kind TEXT NOT NULL CHECK (containment_kind = 'windows_job_object_kill_on_close'),
    observed_at INTEGER NOT NULL,
    exited_at INTEGER,
    exit_code INTEGER,
    quiescence_proven INTEGER NOT NULL DEFAULT 0 CHECK (quiescence_proven IN (0, 1)),
    remaining_active_processes INTEGER
);

CREATE INDEX IF NOT EXISTS idx_build_process_witnesses_build
    ON build_process_witnesses(build_id, witness_id);

CREATE TABLE IF NOT EXISTS build_recovery_resolutions (
    resolution_id TEXT PRIMARY KEY,
    build_id TEXT NOT NULL UNIQUE REFERENCES build_runs(build_id),
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    execution_identity TEXT NOT NULL,
    actor TEXT NOT NULL,
    evidence_kind TEXT NOT NULL CHECK (evidence_kind IN (
        'job_object_quiescence_witness',
        'os_kernel_process_exit_verified',
        'pre_spawn_no_worker_dispatched'
    )),
    evidence_format_version INTEGER NOT NULL DEFAULT 1 CHECK (evidence_format_version = 1),
    evidence_digest TEXT NOT NULL CHECK (length(evidence_digest) = 64),
    containment_mechanism TEXT NOT NULL,
    root_pid INTEGER,
    creation_time_100ns INTEGER,
    remaining_active_processes INTEGER NOT NULL CHECK (remaining_active_processes = 0),
    quiescence_proven INTEGER NOT NULL CHECK (quiescence_proven = 1),
    observed_at INTEGER NOT NULL,
    resolved_at INTEGER NOT NULL,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id)
);

CREATE INDEX IF NOT EXISTS idx_build_recovery_resolutions_ws
    ON build_recovery_resolutions(workspace_id, project_id, resolved_at DESC);

CREATE TRIGGER IF NOT EXISTS trg_build_recovery_resolutions_prevent_update
BEFORE UPDATE ON build_recovery_resolutions
FOR EACH ROW
BEGIN
    SELECT RAISE(ABORT, 'build recovery resolutions are immutable');
END;

CREATE TRIGGER IF NOT EXISTS trg_build_recovery_resolutions_prevent_delete
BEFORE DELETE ON build_recovery_resolutions
FOR EACH ROW
BEGIN
    SELECT RAISE(ABORT, 'build recovery resolutions cannot be deleted');
END;
