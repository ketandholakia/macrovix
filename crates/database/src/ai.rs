//! AI history (migration `0017`). Metadata only: no prompt, context, file
//! content, tool argument, result or key reaches these tables.

use crate::{Store, StoreError};

/// A new AI session. `model` is empty for the mock.
pub struct AiSessionRow<'a> {
    pub session_id: &'a str,
    pub workspace_id: &'a str,
    pub mode: &'a str,
    pub provider_kind: &'a str,
    pub model: &'a str,
    pub context_digest: &'a str,
}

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
        row: AiSessionRow<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO ai_sessions(session_id, workspace_id, mode, provider_kind, model,
             context_digest, started_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(row.session_id)
        .bind(row.workspace_id)
        .bind(row.mode)
        .bind(row.provider_kind)
        .bind(Some(row.model).filter(|model| !model.is_empty()))
        .bind(row.context_digest)
        .bind(now_ms)
        .execute(self.pool_handle())
        .await?;
        Ok(())
    }

    /// The saved AI settings document, validated by the caller.
    pub async fn ai_settings(&self, workspace_id: &str) -> Result<Option<String>, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT json FROM ai_settings WHERE workspace_id = ?")
                .bind(workspace_id)
                .fetch_optional(self.pool_handle())
                .await?,
        )
    }

    pub async fn set_ai_settings(
        &self,
        workspace_id: &str,
        json: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO ai_settings(workspace_id, json, updated_at) VALUES (?, ?, ?)
             ON CONFLICT(workspace_id) DO UPDATE SET json = excluded.json,
             updated_at = excluded.updated_at",
        )
        .bind(workspace_id)
        .bind(json)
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
