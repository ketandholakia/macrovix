pub mod batch;
pub mod limits;
pub mod mock_dap;
pub mod mock_runtime;
pub mod state;
pub mod workflow_dispatch;

use limits::{MAX_CONCURRENT_EXECUTIONS, MAX_HISTORY_RUNS};
use macrovix_protocol::execution::{ExecutionRequest, ExecutionResult};
use mock_runtime::{MockRuntimeProvider, RuntimeProvider};
use state::ExecutionAuthContext;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Default)]
pub struct ExecutionManager {
    active_runs: usize,
    recovery_blocked: bool,
    history: VecDeque<ExecutionResult>,
}

impl ExecutionManager {
    pub fn active_runs(&self) -> usize {
        self.active_runs
    }

    pub fn recovery_blocked(&self) -> bool {
        self.recovery_blocked
    }

    pub fn history(&self) -> &VecDeque<ExecutionResult> {
        &self.history
    }

    pub fn reconcile_recovery(&mut self, operator_confirmed: bool) -> Result<(), &'static str> {
        if !operator_confirmed {
            return Err("Operator confirmation required to clear recovery state.");
        }
        self.recovery_blocked = false;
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
        if self.active_runs >= MAX_CONCURRENT_EXECUTIONS {
            return Err("Maximum concurrent executions (2) reached.");
        }
        self.active_runs += 1;
        let provider = MockRuntimeProvider;
        let result = provider.execute(request, auth, cancel);
        self.active_runs = self.active_runs.saturating_sub(1);

        if result.recovery_required {
            self.recovery_blocked = true;
        }
        if self.history.len() >= MAX_HISTORY_RUNS {
            self.history.pop_front();
        }
        self.history.push_back(result.clone());
        Ok(result)
    }
}
