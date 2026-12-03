-- Proposed Corrective Forward Migration 0011 (INACTIVE / NOT REGISTERED)
-- Purpose: Restore `authorization_grants_lookup` index without modifying applied migration 0010 checksum.
CREATE INDEX IF NOT EXISTS authorization_grants_lookup
    ON authorization_grants(actor, workspace_id, scope);
