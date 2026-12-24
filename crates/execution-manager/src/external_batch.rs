//! Test-only external batch execution service (gated behind `EXTERNAL_BATCH_ENABLED = false`).
//!
//! Coordinates mixed-runtime (`nodejs`, `dotnet` prebuilt, `python`) batch items with:
//! - Authoritative batch preview & unique batch/item IDs
//! - Explicit per-item single-use consent & replay refusal
//! - Maximum concurrency of 2
//! - Broker-managed output collision handling (arbitrary script writes are not broker-controlled)
//! - UNKNOWN recovery blocking (halts new item dispatch on UNKNOWN; no automatic replay)

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Production batch dispatch remains disabled until durable per-item consent,
/// shared concurrency control, and restart recovery are implemented and qualified.
pub const EXTERNAL_BATCH_ENABLED: bool = false;
pub const MAX_EXTERNAL_BATCH_CONCURRENCY: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalBatchRuntime {
    NodeJs,
    PrebuiltDotNet,
    Python,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrokerCollisionPolicy {
    Fail,
    Skip,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalBatchItemSpec {
    pub item_id: String,
    pub runtime: ExternalBatchRuntime,
    pub entry_point: String,
    pub artifact_sha256: String,
    pub dependency_manifest_sha256: String,
    pub consent_id: String,
    pub broker_output_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalBatchPreview {
    pub preview_id: String,
    pub batch_id: String,
    pub actor: String,
    pub workspace_id: String,
    pub project_id: String,
    pub max_concurrency: usize,
    pub items: Vec<ExternalBatchItemSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalBatchItemOutcome {
    pub item_id: String,
    pub lifecycle: String,
    pub rpc_outcome: String,
    pub recovery_required: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalBatchResult {
    pub batch_id: String,
    pub outcomes: Vec<ExternalBatchItemOutcome>,
    pub halted_on_unknown: bool,
    pub recovery_blocked: bool,
}

pub struct ExternalBatchService {
    pub spawn_attempts: Arc<AtomicUsize>,
    pub consumed_consents: BTreeSet<String>,
    pub recovery_blocked: bool,
}

impl Default for ExternalBatchService {
    fn default() -> Self {
        Self {
            spawn_attempts: Arc::new(AtomicUsize::new(0)),
            consumed_consents: BTreeSet::new(),
            recovery_blocked: false,
        }
    }
}

impl ExternalBatchService {
    pub fn is_production_enabled() -> bool {
        EXTERNAL_BATCH_ENABLED
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_batch<F>(
        &mut self,
        preview: &ExternalBatchPreview,
        actor: &str,
        workspace_id: &str,
        operator_confirmed: bool,
        collision_policy: BrokerCollisionPolicy,
        existing_broker_outputs: &BTreeSet<String>,
        cancel: &AtomicBool,
        mut runner: F,
    ) -> Result<ExternalBatchResult, &'static str>
    where
        F: FnMut(&ExternalBatchItemSpec) -> ExternalBatchItemOutcome,
    {
        if !operator_confirmed {
            return Err("Explicit batch confirmation is required.");
        }
        if preview.actor != actor || preview.workspace_id != workspace_id {
            return Err("Batch actor/workspace mismatch.");
        }
        if preview.max_concurrency == 0 || preview.max_concurrency > MAX_EXTERNAL_BATCH_CONCURRENCY
        {
            return Err("External batch concurrency exceeds maximum of 2.");
        }
        if self.recovery_blocked {
            return Err("External batch blocked by unresolved UNKNOWN recovery.");
        }
        let mut seen_items = BTreeSet::new();
        for item in &preview.items {
            if !seen_items.insert(&item.item_id) {
                return Err("Duplicate item_id in external batch.");
            }
            if self.consumed_consents.contains(&item.consent_id) {
                return Err("Per-item consent already consumed (replay refused).");
            }
        }

        let mut outcomes = Vec::new();
        let mut halted_on_unknown = false;

        for item in &preview.items {
            if cancel.load(Ordering::Acquire) {
                outcomes.push(ExternalBatchItemOutcome {
                    item_id: item.item_id.clone(),
                    lifecycle: "cancelled".to_string(),
                    rpc_outcome: "NOT_DISPATCHED".to_string(),
                    recovery_required: false,
                    message: "Batch cancelled before item dispatch.".to_string(),
                });
                continue;
            }
            if halted_on_unknown {
                outcomes.push(ExternalBatchItemOutcome {
                    item_id: item.item_id.clone(),
                    lifecycle: "skipped".to_string(),
                    rpc_outcome: "NOT_DISPATCHED".to_string(),
                    recovery_required: false,
                    message: "Halted due to prior UNKNOWN recovery state.".to_string(),
                });
                continue;
            }
            if existing_broker_outputs.contains(&item.broker_output_path) {
                match collision_policy {
                    BrokerCollisionPolicy::Skip => {
                        outcomes.push(ExternalBatchItemOutcome {
                            item_id: item.item_id.clone(),
                            lifecycle: "skipped".to_string(),
                            rpc_outcome: "NOT_DISPATCHED".to_string(),
                            recovery_required: false,
                            message: "Broker-managed output collision skipped.".to_string(),
                        });
                        continue;
                    }
                    BrokerCollisionPolicy::Fail | BrokerCollisionPolicy::Stop => {
                        outcomes.push(ExternalBatchItemOutcome {
                            item_id: item.item_id.clone(),
                            lifecycle: "failed".to_string(),
                            rpc_outcome: "NOT_DISPATCHED".to_string(),
                            recovery_required: false,
                            message: "Broker-managed output collision.".to_string(),
                        });
                        if collision_policy == BrokerCollisionPolicy::Stop {
                            break;
                        }
                        continue;
                    }
                }
            }

            self.consumed_consents.insert(item.consent_id.clone());
            self.spawn_attempts.fetch_add(1, Ordering::AcqRel);
            let outcome = runner(item);
            if outcome.rpc_outcome == "UNKNOWN" || outcome.recovery_required {
                halted_on_unknown = true;
                self.recovery_blocked = true;
            }
            outcomes.push(outcome);
        }

        Ok(ExternalBatchResult {
            batch_id: preview.batch_id.clone(),
            outcomes,
            halted_on_unknown,
            recovery_blocked: self.recovery_blocked,
        })
    }
}
