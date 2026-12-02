use crate::limits::{MAX_BATCH_ITEMS, MAX_BATCH_OUTPUT_BYTES};
use crate::mock_runtime::MOCK_PROVENANCE;
use crate::state::ExecutionAuthContext;
use macrovix_protocol::execution::{BatchItemResult, BatchRunRequest, BatchRunResult};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

pub fn run_mock_batch(
    request: &BatchRunRequest,
    existing_outputs: &BTreeSet<String>,
    auth: &ExecutionAuthContext,
    cancel: &AtomicBool,
) -> Result<BatchRunResult, &'static str> {
    auth.verify_for_run(false)?;
    if request.runtime != "mock" {
        return Err("Batch execution is restricted to mock runtime until native qualification.");
    }
    if request.items.len() > MAX_BATCH_ITEMS {
        return Err("Batch exceeds maximum of 256 items.");
    }

    let mut seen_ids = BTreeSet::new();
    let mut results = Vec::with_capacity(request.items.len());
    let mut completed_count = 0u32;
    let mut failed_count = 0u32;
    let mut approx_output_bytes = 0usize;

    for item in &request.items {
        if !seen_ids.insert(item.item_id.as_str()) {
            return Err("Duplicate batch item identifier.");
        }
        if cancel.load(Ordering::Acquire) {
            results.push(BatchItemResult {
                item_id: item.item_id.clone(),
                outcome: "cancelled".to_string(),
                detail: "Cancelled before item dispatch.".to_string(),
            });
            continue;
        }
        if approx_output_bytes + item.output_path.len() + 128 > MAX_BATCH_OUTPUT_BYTES {
            results.push(BatchItemResult {
                item_id: item.item_id.clone(),
                outcome: "failed".to_string(),
                detail: "Aggregate batch output limit (1 MiB) reached.".to_string(),
            });
            failed_count += 1;
            break;
        }
        approx_output_bytes += item.output_path.len() + 128;

        if existing_outputs.contains(&item.output_path) {
            match request.collision_policy.as_str() {
                "fail" => {
                    results.push(BatchItemResult {
                        item_id: item.item_id.clone(),
                        outcome: "collisionRefused".to_string(),
                        detail: format!(
                            "Output '{}' already exists (policy: fail).",
                            item.output_path
                        ),
                    });
                    failed_count += 1;
                    continue;
                }
                "skip" => {
                    results.push(BatchItemResult {
                        item_id: item.item_id.clone(),
                        outcome: "skipped".to_string(),
                        detail: format!("Skipped existing '{}'.", item.output_path),
                    });
                    continue;
                }
                "overwriteWithApproval" => {
                    if !auth.operator_confirmed {
                        results.push(BatchItemResult {
                            item_id: item.item_id.clone(),
                            outcome: "collisionRefused".to_string(),
                            detail: "Overwrite collision requires explicit operator approval."
                                .to_string(),
                        });
                        failed_count += 1;
                        continue;
                    }
                }
                _ => return Err("Invalid collision policy."),
            }
        }

        if item.source_path.contains("unknown") {
            results.push(BatchItemResult {
                item_id: item.item_id.clone(),
                outcome: "unknown".to_string(),
                detail: "Uncertain mock outcome; batch halted without auto-retry.".to_string(),
            });
            failed_count += 1;
            break;
        }

        completed_count += 1;
        results.push(BatchItemResult {
            item_id: item.item_id.clone(),
            outcome: "completed".to_string(),
            detail: format!(
                "Mock processed '{}' -> '{}'.",
                item.source_path, item.output_path
            ),
        });
    }

    Ok(BatchRunResult {
        batch_id: request.batch_id.clone(),
        provenance: MOCK_PROVENANCE.to_string(),
        completed_count,
        failed_count,
        results,
    })
}
