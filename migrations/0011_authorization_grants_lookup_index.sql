-- Migration 0011: Restore authorization_grants_lookup index forward-compatibly.
CREATE INDEX IF NOT EXISTS authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);
