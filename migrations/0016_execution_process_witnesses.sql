-- 0016_execution_process_witnesses - Durable Stage F execution worker witnesses,
-- mirroring the F1/F2 discipline (0012/0013/0015) at the external execution layer.
-- One row per dispatched contained worker (nodejs, python, prebuilt dotnet, allowlisted
-- dotnet), persisted by the pre-resume witness hook before the worker ever runs and
-- finalized on every in-session termination path. Interrupted executions (UNKNOWN
-- outcomes, Studio crash mid-run) are resolved against this durable identity record:
-- a finalized row with proven quiescence provides job-object evidence, and an
-- unfinalized row (crash window) is resolved by OS-verified process exit of the
-- persisted (root_pid, creation_time_100ns) identity plus explicit operator
-- confirmation (ADR-049). Production execution runtimes remain independently gated;
-- this migration only adds durable evidence storage.

CREATE TABLE IF NOT EXISTS execution_process_witnesses (
    witness_id INTEGER PRIMARY KEY AUTOINCREMENT,
    execution_id TEXT NOT NULL REFERENCES execution_runs(execution_id) ON DELETE RESTRICT,
    containment_kind TEXT NOT NULL CHECK (containment_kind = 'windows_job_object_kill_on_close'),
    root_pid INTEGER NOT NULL CHECK (root_pid > 0),
    creation_time_100ns INTEGER NOT NULL CHECK (creation_time_100ns > 0),
    observed_at INTEGER NOT NULL CHECK (observed_at > 0),
    exited_at INTEGER,
    exit_code INTEGER,
    quiescence_proven INTEGER NOT NULL DEFAULT 0 CHECK (quiescence_proven IN (0, 1)),
    remaining_active_processes INTEGER
) STRICT;

CREATE INDEX IF NOT EXISTS idx_execution_process_witnesses_execution
    ON execution_process_witnesses(execution_id, witness_id);
