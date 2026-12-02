# Phase 5 — T5-08 Native CorelDRAW Qualification Plan (PROPOSED, INACTIVE)

Status: **PROPOSED — NO CORELDRAW ACTIVATION, VBA EXECUTION, OR GMS MODIFICATION AUTHORIZED.**

Baseline preserved: **CorelDRAW 2021.5 x64, build `23.5.0.506` (Extended)**. Production native capabilities remain `installationDiscovery`, `readOnlyAttach`, `applicationMetadata`, `documentEnumeration`. Static API metadata (`728` types / `5,212` members) never authorizes execution.

## Proposed qualification batches (each requires separate operator authorization)

| Gate | Target Capability | Disposable Fixture & Allowed Ops | Identity, Timeout & Recovery | Acceptance Criteria |
|---|---|---|---|---|
| **NQ-01** | `ArtworkTarget` hierarchy & `MVX-0043` multipage ownership | Disposable 2-page CDR; read-only page/layer/master enumeration | Verify PID/HWND/start-time + unique `Layer.Page` & master exclusion; no `SERVERCALL_RETRYLATER` mutation retry | Unique ownership proven across reorder/delete/closure; stale handle refused (`NOT_DISPATCHED`) |
| **NQ-02** | `MVX-0035` VBE project identity & `MVX-0036` callable discovery | Isolated lab GMS; read-only VBIDE + GMS path/digest match | Exact VBIDE-to-GMS path proof required before component inspection; 5s timeout | Mismatch/protected/ambiguous cases fail closed; discovery grants zero execution rights |
| **NQ-03** | `MVX-0037` GMS round-trip & `MVX-0038` scratch GMS management | Disposable copy of lab GMS; save/reopen/compare | Verify original GMS hash unchanged; no `GlobalMacros` writes; `UNKNOWN` stops sequence | Component kinds, encoding, `.frm`/`.frx` pairs match; lossy cases documented |
| **NQ-04** | `MVX-0045` Production native execution authorization | Disposable 1-page CDR + source-verified lab callable | Live Rust `execute_native` grant + explicit operator consent + `ArtworkTarget`; no replay on `UNKNOWN` | Authorized run succeeds; revoked/expired/mismatched/stale target refused (`NOT_DISPATCHED`) |
