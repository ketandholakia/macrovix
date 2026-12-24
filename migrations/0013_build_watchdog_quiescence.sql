-- Stage F1-R5: Durable Job Object watchdog quiescence evidence.
-- Preserves migration 0012_build_recovery_resolutions.sql unchanged.

ALTER TABLE build_process_witnesses ADD COLUMN containment_instance_id TEXT;
ALTER TABLE build_process_witnesses ADD COLUMN watchdog_pid INTEGER;
ALTER TABLE build_process_witnesses ADD COLUMN watchdog_creation_time_100ns INTEGER;

CREATE INDEX IF NOT EXISTS idx_build_process_witnesses_containment
    ON build_process_witnesses(containment_instance_id);

CREATE TABLE IF NOT EXISTS build_watchdog_quiescence (
    quiescence_id TEXT PRIMARY KEY,
    build_id TEXT NOT NULL REFERENCES build_runs(build_id),
    step TEXT NOT NULL CHECK (step IN ('restore', 'compile')),
    containment_instance_id TEXT NOT NULL UNIQUE,
    owner_pid INTEGER NOT NULL CHECK (owner_pid > 0),
    owner_creation_time_100ns INTEGER NOT NULL CHECK (owner_creation_time_100ns > 0),
    watchdog_pid INTEGER NOT NULL CHECK (watchdog_pid > 0),
    watchdog_creation_time_100ns INTEGER NOT NULL CHECK (watchdog_creation_time_100ns > 0),
    worker_pid INTEGER NOT NULL CHECK (worker_pid >= 0),
    worker_creation_time_100ns INTEGER NOT NULL CHECK (worker_creation_time_100ns >= 0),
    active_processes INTEGER NOT NULL CHECK (active_processes = 0),
    quiescence_proven INTEGER NOT NULL CHECK (quiescence_proven = 1),
    evidence_source TEXT NOT NULL CHECK (evidence_source IN ('live_job_object', 'watchdog_job_object')),
    evidence_format_version INTEGER NOT NULL DEFAULT 1 CHECK (evidence_format_version = 1),
    observed_at INTEGER NOT NULL,
    evidence_digest TEXT NOT NULL CHECK (length(evidence_digest) = 64)
);

CREATE INDEX IF NOT EXISTS idx_build_watchdog_quiescence_build
    ON build_watchdog_quiescence(build_id, step);

CREATE TRIGGER IF NOT EXISTS trg_build_watchdog_quiescence_no_update
BEFORE UPDATE ON build_watchdog_quiescence
BEGIN
    SELECT RAISE(ABORT, 'build_watchdog_quiescence records are append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_build_watchdog_quiescence_no_delete
BEFORE DELETE ON build_watchdog_quiescence
BEGIN
    SELECT RAISE(ABORT, 'build_watchdog_quiescence records cannot be deleted');
END;
