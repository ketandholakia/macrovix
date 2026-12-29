# Phase 5 — Stage F3-R1: mixed-runtime batch dispatch and recovery live qualification

Status: **F3-R1 LIVE ACCEPTANCE PASS (31/31, 2026-12-29).** The real Studio desktop executable, built with `EXTERNAL_BATCH_ENABLED` temporarily enabled as an **uncommitted lab change** (reverted and proven restored immediately after), dispatched real mixed-runtime batches (`python` + `nodejs` workspace scripts and the prebuilt .NET synthetic worker) and completed the full [ADR-050](adr/ADR-050.md) recovery chain live. Production batch dispatch remains **disabled** (`EXTERNAL_BATCH_ENABLED = false` at HEAD); enabling it is a separate operator decision.

## 1. Scope and gap

[ADR-047](adr/ADR-047.md) hardened the batch subsystem; [ADR-049](adr/ADR-049.md) closed the execution-level recovery gap. This slice closes the batch-level gap: `resolve_external_batch_recovery` existed at the store layer (tested by `migration_0014_tests`) but had no command, no grant, and no production path — an interrupted batch blocked all new batch dispatch with no way to clear it. [ADR-050](adr/ADR-050.md) wires `batch_external_resolve_recovery` (ACL 49 → 50), whose store precondition — every linked execution recovery resolved first — is provided by F3-R0's per-execution resolution rows.

**Defect discovered and fixed during this qualification (ADR-050 decision 7):** the ADR-047 per-item binding check compared `stored_preview.artifact_path != item.entry_point`, which structurally refuses every synthetic-action batch item (`sleep`, `fail`, …) because a synthetic preview's `artifact_path` is the allowlisted worker path, never the action name. The committed ADR-047 unit tests only dispatch project-artifact items, so the gap survived; this slice's real-window harness is the first post-hardening batch test and caught it. Fixed by comparing like-for-like against the resolved allowlisted worker artifact for synthetic items (all other bindings unchanged); covered by the pure unit test `batch_synthetic_item_preview_binding_accepts_allowlisted_worker_artifact`.

## 2. Acceptance evidence

- Harness: [stage-f3-external-batch-acceptance.mjs](../apps/studio/e2e/stage-f3-external-batch-acceptance.mjs) (commit `0b7fe40`, the exact harness that produced the evidence).
- Evidence log (local): `%TEMP%\opencode\slice2-lab-run10.log` — 31 `PASS [n]` checks, harness **exit 0**, real windows, disposable state folders. (Runs 1–9 were harness bring-up: a stale preview profile id, the DTO `errorCode` casing, and the binding defect above.)
- Lab flip: `EXTERNAL_BATCH_ENABLED = true` (single constant, uncommitted) at dispatch; **restoration proven**: constant back to `false`, zero tracked-file modifications to `crates/execution-manager` after the run.

### Window A — in-session batch halt resolves through the full chain (checks 1–16)

A mixed batch (`python` hang item + `nodejs` script item, max concurrency 1) dispatched; the python item timed out → in-session UNKNOWN (`EXECUTION_TIMEOUT`), the nodejs item was skipped (`HALTED_ON_UNKNOWN`), and the batch finalized `unknown` / `halted_on_unknown = 1` / `recovery_required = 1` with `runtime = 'mixed'`. `execution_status` reported `recoveryBlocked = true` with the batch id in `unresolvedRecoveryIds`; new batch dispatch was refused. Unconfirmed resolution refused; revoked-`execute_runtime` resolution refused and re-issued; the linked item execution resolved with kind A evidence (`job_object_quiescence_witness` — the in-session timeout path finalized the python-site witness with proven quiescence); the operator-confirmed batch resolution minted the reconciled-quiescence digest (`v1|batch|…`, 64 hex) and cleared `batch_runs`/`batch_items` recovery flags while preserving the historical `unknown` lifecycle; replay was refused; a fresh mixed batch (`nodejs` + prebuilt dotnet + `python`, max concurrency 2) dispatched to completion and `recoveryBlocked = false`.

### Window B — Studio OS-crash mid-batch resolves through the full chain (checks 17–31)

A nodejs synthetic `sleep` batch item (backend pins `durationMs = timeoutMs + 2000`, so the worker was guaranteed still running) dispatched; the batch/item/execution rows were `running` with persisted dispatch intent and the durable witness row unfinalized before the crash. Studio was SIGKILLed; the contained node worker was reaped by the Job Object kill-on-close (OS liveness verified). On restart against the identical disposable state: startup reconciliation marked the batch, its item, and the execution `unknown` / `recovery_required = 1`; `execution_status` reported `recoveryBlocked = true`; unconfirmed resolution was refused; the execution resolution OS-verified the persisted identity (`os_kernel_process_exit_verified`, witness left unfinalized with a NULL exit code — no fabricated evidence); the batch resolution then minted the reconciled-quiescence evidence derived from that resolution chain; replay was refused; and a fresh batch dispatched afterwards.

## 3. Verification ledger

- `cargo fmt` — clean; `cargo fmt --all --check` clean.
- `cargo clippy -p macrovix-studio --all-targets -- -D warnings` — clean.
- Studio bin suite — **61/61 pass** (60 prior + the new `batch_synthetic_item_preview_binding_accepts_allowlisted_worker_artifact`; the suite includes the resolver test `batch_recovery_resolution_refusals_then_clearance` from Commit D).
- Full `verify.ps1` — re-attempted on this host: see §4 for the two pre-existing environmental blockers (both unrelated to this slice's diff; the first also applies to Slice F3-R0's recorded attempts).

## 4. Known environmental issues (pre-existing, unrelated to the slice diff)

1. **Load-sensitive Stage F1 real-MSBuild test** — `stage_f_csharp_build_service_lifecycle_denials_and_diagnostics` (1.5 s cold-MSBuild budgets calibrated to a quiet machine) times out under suite load; passes in isolation. Unchanged since Stage F1 (`db393af`); recorded in [PHASE_05_F3R0_EXECUTION_RECOVERY_QUALIFICATION.md](PHASE_05_F3R0_EXECUTION_RECOVERY_QUALIFICATION.md) §3.
2. **Synthetic dotnet worker pin drift** — `verify.ps1`'s dotnet build phase rebuilds `MacroVix.SyntheticWorker.dll` (mtime 2026-12-29 07:11), and the rebuilt DLL hash no longer matches the pinned `EXPECTED_DOTNET_WORKER_SHA256` used by the *synthetic-allowlisted* dotnet preview path (fail-closed refusal, working as designed). This slice's harness routes dotnet items through the **project-artifact** preview path (the same path the Stage-B-era harness and studio unit tests use), so the run is unaffected. Re-pinning the worker requires re-qualification and is a separate operator-approved change; until then the synthetic-allowlisted dotnet path fails closed on this host after any dotnet rebuild.

## 5. Remaining for F3 sign-off

- Operator decision on production batch dispatch enablement (separate from this qualification; ADR-050 authorizes the recovery command only).
- Operator formal F1 sign-off remains pending; ADR-044 remains proposed/unapproved; native gates `NQ-03b`/`NQ-07`/`NQ-08` remain open.
