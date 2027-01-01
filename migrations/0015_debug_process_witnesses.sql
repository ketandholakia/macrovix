-- 0015_debug_process_witnesses — Durable Stage F2 debug process witnesses, watchdog
-- quiescence evidence, and recovery resolutions, mirroring the F1 build discipline
-- (0012/0013) at the debug-session layer. Production dispatch remains disabled until
-- host netcoredbg.exe qualification; this migration only adds durable evidence storage.

CREATE TABLE IF NOT EXISTS debug_process_witnesses (
    witness_id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL REFERENCES external_debug_sessions(session_id) ON DELETE RESTRICT,
    containment_kind TEXT NOT NULL CHECK (containment_kind = 'windows_job_object_kill_on_close'),
    root_pid INTEGER NOT NULL CHECK (root_pid > 0),
    creation_time_100ns INTEGER NOT NULL CHECK (creation_time_100ns > 0),
    containment_instance_id TEXT NOT NULL CHECK (length(containment_instance_id) BETWEEN 1 AND 128),
    watchdog_pid INTEGER NOT NULL CHECK (watchdog_pid > 0),
    watchdog_creation_time_100ns INTEGER NOT NULL CHECK (watchdog_creation_time_100ns > 0),
    observed_at INTEGER NOT NULL CHECK (observed_at > 0),
    exited_at INTEGER,
    exit_code INTEGER,
    quiescence_proven INTEGER NOT NULL DEFAULT 0 CHECK (quiescence_proven IN (0, 1)),
    remaining_active_processes INTEGER
) STRICT;

CREATE INDEX IF NOT EXISTS idx_debug_process_witnesses_session
    ON debug_process_witnesses(session_id, witness_id);

CREATE INDEX IF NOT EXISTS idx_debug_process_witnesses_containment
    ON debug_process_witnesses(containment_instance_id);

CREATE TABLE IF NOT EXISTS debug_watchdog_quiescence (
    quiescence_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES external_debug_sessions(session_id) ON DELETE RESTRICT,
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
    observed_at INTEGER NOT NULL CHECK (observed_at > 0),
    evidence_digest TEXT NOT NULL CHECK (length(evidence_digest) = 64)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_debug_watchdog_quiescence_session
    ON debug_watchdog_quiescence(session_id, observed_at);

CREATE TRIGGER IF NOT EXISTS trg_debug_watchdog_quiescence_no_update
BEFORE UPDATE ON debug_watchdog_quiescence
FOR EACH ROW
BEGIN
    SELECT RAISE(ABORT, 'debug_watchdog_quiescence records are append-only');
END;

CREATE TRIGGER IF NOT EXISTS trg_debug_watchdog_quiescence_no_delete
BEFORE DELETE ON debug_watchdog_quiescence
FOR EACH ROW
BEGIN
    SELECT RAISE(ABORT, 'debug_watchdog_quiescence records cannot be deleted');
END;

CREATE TABLE IF NOT EXISTS debug_recovery_resolutions (
    resolution_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL UNIQUE REFERENCES external_debug_sessions(session_id) ON DELETE RESTRICT,
    workspace_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    evidence_kind TEXT NOT NULL CHECK (evidence_kind IN (
        'job_object_quiescence_witness',
        'os_kernel_process_exit_verified'
    )),
    evidence_format_version INTEGER NOT NULL DEFAULT 1 CHECK (evidence_format_version = 1),
    evidence_digest TEXT NOT NULL CHECK (length(evidence_digest) = 64),
    containment_mechanism TEXT NOT NULL,
    root_pid INTEGER,
    creation_time_100ns INTEGER,
    observed_at INTEGER NOT NULL,
    resolved_at INTEGER NOT NULL,
    FOREIGN KEY (project_id, workspace_id) REFERENCES projects(id, workspace_id)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_debug_recovery_resolutions_ws
    ON debug_recovery_resolutions(workspace_id, resolved_at DESC);

CREATE TRIGGER IF NOT EXISTS trg_debug_recovery_resolutions_prevent_update
BEFORE UPDATE ON debug_recovery_resolutions
FOR EACH ROW
BEGIN
    SELECT RAISE(ABORT, 'debug recovery resolutions are immutable');
END;

CREATE TRIGGER IF NOT EXISTS trg_debug_recovery_resolutions_prevent_delete
BEFORE DELETE ON debug_recovery_resolutions
FOR EACH ROW
BEGIN
    SELECT RAISE(ABORT, 'debug recovery resolutions cannot be deleted');
END;
