use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LifecycleState {
    Queued,
    Validating,
    AwaitingApproval,
    Running,
    Completed,
    Failed,
    Cancelled,
    Unknown,
}

impl LifecycleState {
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Validating => "validating",
            Self::AwaitingApproval => "awaitingApproval",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Unknown
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RpcOutcome {
    #[serde(rename = "NOT_DISPATCHED")]
    NotDispatched,
    #[serde(rename = "SUCCEEDED")]
    Succeeded,
    #[serde(rename = "FAILED")]
    Failed,
    #[serde(rename = "UNKNOWN")]
    Unknown,
}

impl RpcOutcome {
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::NotDispatched => "NOT_DISPATCHED",
            Self::Succeeded => "SUCCEEDED",
            Self::Failed => "FAILED",
            Self::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionAuthContext {
    pub workspace_id: String,
    pub workspace_trusted: bool,
    pub actor: String,
    pub execution_grant_active: bool,
    pub grant_expired: bool,
    pub grant_revoked: bool,
    pub session_id: String,
    pub session_current: bool,
    pub operator_confirmed: bool,
}

impl ExecutionAuthContext {
    pub fn verify_for_run(&self, is_native_or_mutation: bool) -> Result<(), &'static str> {
        if self.workspace_id.trim().is_empty() {
            return Err("Workspace is not registered.");
        }
        if self.actor.trim().is_empty() {
            return Err("Missing actor identity.");
        }
        if !self.session_current {
            return Err("Stale execution session.");
        }
        if is_native_or_mutation && !self.workspace_trusted {
            return Err("Restricted workspaces cannot execute macros or mutations.");
        }
        if self.grant_revoked {
            return Err("Execution grant has been revoked.");
        }
        if self.grant_expired {
            return Err("Execution grant has expired.");
        }
        if !self.execution_grant_active {
            return Err("Execution grant is required.");
        }
        if is_native_or_mutation && !self.operator_confirmed {
            return Err("Explicit operator confirmation is required.");
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionStateMachine {
    pub execution_id: String,
    pub session_id: String,
    pub generation: u64,
    pub state: LifecycleState,
    pub rpc_outcome: RpcOutcome,
    pub dispatched: bool,
    pub recovery_required: bool,
}

impl ExecutionStateMachine {
    pub fn new(execution_id: String, session_id: String, generation: u64) -> Self {
        Self {
            execution_id,
            session_id,
            generation,
            state: LifecycleState::Queued,
            rpc_outcome: RpcOutcome::NotDispatched,
            dispatched: false,
            recovery_required: false,
        }
    }

    pub fn transition(
        &mut self,
        next: LifecycleState,
        callback_generation: u64,
    ) -> Result<(), &'static str> {
        if callback_generation != self.generation {
            return Err("Stale callback generation rejected.");
        }
        if self.state.is_terminal() {
            return Err("Cannot transition from a terminal execution state.");
        }
        let legal = matches!(
            (self.state, next),
            (LifecycleState::Queued, LifecycleState::Validating)
                | (LifecycleState::Queued, LifecycleState::Cancelled)
                | (LifecycleState::Validating, LifecycleState::AwaitingApproval)
                | (LifecycleState::Validating, LifecycleState::Running)
                | (LifecycleState::Validating, LifecycleState::Failed)
                | (LifecycleState::Validating, LifecycleState::Cancelled)
                | (LifecycleState::AwaitingApproval, LifecycleState::Running)
                | (LifecycleState::AwaitingApproval, LifecycleState::Cancelled)
                | (LifecycleState::AwaitingApproval, LifecycleState::Failed)
                | (LifecycleState::Running, LifecycleState::Completed)
                | (LifecycleState::Running, LifecycleState::Failed)
                | (LifecycleState::Running, LifecycleState::Cancelled)
                | (LifecycleState::Running, LifecycleState::Unknown)
        );
        if !legal {
            return Err("Illegal execution lifecycle transition.");
        }
        if next == LifecycleState::Running {
            self.dispatched = true;
        }
        self.state = next;
        match next {
            LifecycleState::Completed => self.rpc_outcome = RpcOutcome::Succeeded,
            LifecycleState::Failed => {
                self.rpc_outcome = if self.dispatched {
                    RpcOutcome::Failed
                } else {
                    RpcOutcome::NotDispatched
                };
            }
            LifecycleState::Cancelled => {
                if self.dispatched {
                    // Interruption after dispatch does NOT prove the mutation did not occur.
                    self.rpc_outcome = RpcOutcome::Unknown;
                    self.state = LifecycleState::Unknown;
                    self.recovery_required = true;
                } else {
                    self.rpc_outcome = RpcOutcome::NotDispatched;
                }
            }
            LifecycleState::Unknown => {
                self.rpc_outcome = RpcOutcome::Unknown;
                self.recovery_required = true;
            }
            _ => {}
        }
        Ok(())
    }
}
