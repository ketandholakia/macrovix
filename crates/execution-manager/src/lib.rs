pub mod artwork_target;
pub mod batch;
pub mod containment_proto;
pub mod csharp_build;
pub mod external_batch;
pub mod external_debugger;
pub mod external_worker;
pub mod gms_scratch;
pub mod limits;
pub mod mock_dap;
pub mod mock_runtime;
pub mod native_capability;
pub mod runtime_consent;
pub mod state;
pub mod workflow_dispatch;

use limits::{MAX_CONCURRENT_EXECUTIONS, MAX_HISTORY_RUNS, MAX_PENDING_QUEUE};
use macrovix_protocol::execution::{ExecutionRequest, ExecutionResult};
use mock_runtime::{MockRuntimeProvider, RuntimeProvider};
use state::ExecutionAuthContext;
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::AtomicBool;

pub const MAX_RETAINED_IDS: usize = 1_024;

#[derive(Debug, Default)]
pub struct ExecutionManager {
    active_runs: usize,
    recovery_blocked: bool,
    history: VecDeque<ExecutionResult>,
    seen_execution_ids: BTreeSet<String>,
    seen_order: VecDeque<String>,
    unresolved_recovery_ids: BTreeSet<String>,
    pending_queue: VecDeque<String>,
}

impl ExecutionManager {
    pub fn active_runs(&self) -> usize {
        self.active_runs
    }

    pub fn pending_count(&self) -> usize {
        self.pending_queue.len()
    }

    pub fn recovery_blocked(&self) -> bool {
        self.recovery_blocked
    }

    pub fn history(&self) -> &VecDeque<ExecutionResult> {
        &self.history
    }

    pub fn enqueue(&mut self, execution_id: &str) -> Result<(), &'static str> {
        if self.seen_execution_ids.contains(execution_id)
            || self.unresolved_recovery_ids.contains(execution_id)
            || self.pending_queue.iter().any(|id| id == execution_id)
        {
            return Err("Duplicate execution identifier rejected.");
        }
        if self.pending_queue.len() >= MAX_PENDING_QUEUE {
            return Err("Execution queue saturated (max 16 pending runs).");
        }
        self.pending_queue.push_back(execution_id.to_string());
        Ok(())
    }

    pub fn dequeue(&mut self) -> Option<String> {
        self.pending_queue.pop_front()
    }

    pub fn acquire_slot(&mut self) -> Result<(), &'static str> {
        if self.active_runs >= MAX_CONCURRENT_EXECUTIONS {
            return Err("Maximum concurrent executions (2) reached.");
        }
        self.active_runs += 1;
        Ok(())
    }

    pub fn release_slot(&mut self) {
        self.active_runs = self.active_runs.saturating_sub(1);
    }

    pub fn reconcile_recovery_with_evidence(
        &mut self,
        evidence_kind: &str,
        evidence_digest: &str,
    ) -> Result<(), &'static str> {
        if evidence_kind.trim().is_empty()
            || evidence_digest.len() != 64
            || !evidence_digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("Verifiable recovery evidence kind and 64-char SHA-256 digest required.");
        }
        self.recovery_blocked = false;
        self.unresolved_recovery_ids.clear();
        Ok(())
    }

    pub fn run_mock(
        &mut self,
        request: &ExecutionRequest,
        auth: &ExecutionAuthContext,
        cancel: &AtomicBool,
    ) -> Result<ExecutionResult, &'static str> {
        if self.recovery_blocked {
            return Err("Execution blocked until unresolved UNKNOWN outcome is reconciled.");
        }
        if self.seen_execution_ids.contains(&request.execution_id)
            || self.unresolved_recovery_ids.contains(&request.execution_id)
        {
            return Err("Duplicate execution identifier rejected.");
        }
        self.acquire_slot()?;
        if self.seen_order.len() >= MAX_RETAINED_IDS
            && let Some(evicted) = self.seen_order.pop_front()
            && !self.unresolved_recovery_ids.contains(&evicted)
        {
            self.seen_execution_ids.remove(&evicted);
        }
        self.seen_execution_ids.insert(request.execution_id.clone());
        self.seen_order.push_back(request.execution_id.clone());

        let provider = MockRuntimeProvider;
        let result = provider.execute(request, auth, cancel);
        self.release_slot();

        if result.recovery_required {
            self.recovery_blocked = true;
            self.unresolved_recovery_ids
                .insert(request.execution_id.clone());
        }
        if self.history.len() >= MAX_HISTORY_RUNS {
            self.history.pop_front();
        }
        self.history.push_back(result.clone());
        Ok(result)
    }
}
