# Phase 5 Release-Scope Decision Proposal

**Status:** Decision Required (Operator Gate)  
**Native Gates:** `NQ-03b` (`lifecycle = unknown`, `rpcOutcome = UNKNOWN`, `recoveryRequired = true`), `NQ-07`, `NQ-08` remain **BLOCKED** per [ADR-041](adr/ADR-041.md) & [ADR-042](adr/ADR-042.md).

## Option A: Keep Phase 5 Open Until Native Execution Is Qualified
- **Scope:** Phase 5 remains `IN PROGRESS` until CorelDRAW COM / GMS / VBA native execution (`NQ-03b`, `NQ-07`, `NQ-08`) is resolved.
- **Impact on Requirements & Compatibility:** Preserves 100% alignment with original PRD/SRS native CorelDRAW automation claims; avoids shipping a split release.
- **Impact on Backlog & Subsequent Phases:** Blocks Phase 6/7 release milestones indefinitely while CorelDRAW `RPC_E_SERVERFAULT` (`0x80010105`) root cause remains unresolved.

## Option B: Formally Approve Restricted External-Runtime Release (Preserve Native Gate)
- **Scope:** Release Studio with qualified external runtimes (`Node.js` Stage C, prebuilt `.NET` Stage D, `Python 3.13.16` Stage E) and optionally Stage F capabilities, while keeping `execute_native` and `gms_inspect` **disabled** and preserving `NQ-03b`/`NQ-07`/`NQ-08` as unresolved mandatory gates for full native product qualification.
- **Impact on Requirements & Compatibility:** Requires explicit product/compatibility disclosure that CorelDRAW native macro execution is not yet qualified; Companion add-in remains deferred to Phase 7.
- **Impact on Backlog & Subsequent Phases:** Unblocks external-runtime developer workflows immediately while tracking native qualification in [BACKLOG.md](BACKLOG.md).
