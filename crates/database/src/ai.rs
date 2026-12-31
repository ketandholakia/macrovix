//! AI history (migration `0017`). Metadata only: no prompt, context, file
//! content, tool argument, result or key reaches these tables.

use crate::{Store, StoreError};

/// One tool-call state change.
pub struct AiToolCallRow<'a> {
    pub session_id: &'a str,
    pub tool_call_id: &'a str,
    pub name: &'a str,
    pub status: &'a str,
    pub detail: &'a str,
}

/// One proposal state change.
pub struct AiProposalRow<'a> {
    pub session_id: &'a str,
    pub proposal_id: &'a str,
    pub target_path: &'a str,
    pub base_revision: &'a str,
    pub digest: &'a str,
    pub status: &'a str,
}

impl Store {
    pub async fn insert_ai_session(
        &self,
        session_id: &str,
        workspace_id: &str,
        mode: &str,
        provider_kind: &str,
        context_digest: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO ai_sessions(session_id, workspace_id, mode, provider_kind,
             context_digest, started_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(session_id)
        .bind(workspace_id)
        .bind(mode)
        .bind(provider_kind)
        .bind(context_digest)
        .bind(now_ms)
        .execute(self.pool_handle())
        .await?;
        Ok(())
    }

    pub async fn set_ai_consent(&self, session_id: &str, consent: &str) -> Result<(), StoreError> {
        sqlx::query("UPDATE ai_sessions SET consent = ? WHERE session_id = ? AND consent IS NULL")
            .bind(consent)
            .bind(session_id)
            .execute(self.pool_handle())
            .await?;
        Ok(())
    }

    pub async fn end_ai_session(&self, session_id: &str, now_ms: i64) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE ai_sessions SET ended_at = ? WHERE session_id = ? AND ended_at IS NULL",
        )
        .bind(now_ms)
        .bind(session_id)
        .execute(self.pool_handle())
        .await?;
        Ok(())
    }

    pub async fn append_ai_tool_call(
        &self,
        row: AiToolCallRow<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO ai_tool_calls(session_id, tool_call_id, name, status, detail, recorded_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(row.session_id)
        .bind(row.tool_call_id)
        .bind(row.name)
        .bind(row.status)
        .bind(row.detail)
        .bind(now_ms)
        .execute(self.pool_handle())
        .await?;
        Ok(())
    }

    pub async fn append_ai_proposal(
        &self,
        row: AiProposalRow<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO ai_diff_proposals(session_id, proposal_id, target_path, base_revision,
             digest, status, recorded_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(row.session_id)
        .bind(row.proposal_id)
        .bind(row.target_path)
        .bind(row.base_revision)
        .bind(row.digest)
        .bind(row.status)
        .bind(now_ms)
        .execute(self.pool_handle())
        .await?;
        Ok(())
    }
}
