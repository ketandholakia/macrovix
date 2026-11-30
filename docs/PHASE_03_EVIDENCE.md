# Phase 3 — Language tools planning evidence

**2026-11-30:** Phase 2 closed ([ADR-036](adr/ADR-036.md)); **Phase 3 planning
authorized** with review gates (incremental permission diff, dependency
approvals, derived metadata content, implementation authorization). No
Phase 3 dependencies installed; no CorelDRAW activation.

| Evidence | Actual result |
|---|---|
| Authoritative scope review | `prompts/phase-03.md` (VBA parser/LSP, metadata, inspector, Git, tests; acceptance = version-aware diagnostics and completion) reconciled against [VBA_LANGUAGE_SERVER](VBA_LANGUAGE_SERVER.md), [ARCHITECTURE](ARCHITECTURE.md), [COREL_BRIDGE_SPEC](COREL_BRIDGE_SPEC.md), [PROJECT_FORMAT](PROJECT_FORMAT.md), [SECURITY_MODEL](SECURITY_MODEL.md), [TEST_STRATEGY](TEST_STRATEGY.md), [ADR-036](adr/ADR-036.md) and the implemented Phase 2 workbench source. API browser placeholder and native macro/C# run remain qualification-gated per the Phase 2 plan. |
| Parser dependency decision | Hand-written recursive-descent lexer/parser proposed (no external parser dependency): keeps the AST serde-serializable for the cross-language fixture harness, avoids parser-generator licensing/build complexity, and satisfies the bounded-resource requirements. Exact alternative evaluations recorded in the plan; nothing installed. |
| Git dependency decision | Two options recorded: (a) invoke the installed `git` executable with fixed argument vectors and no credential handling; (b) link a library (`git2`). Option (a) preferred for supply-chain simplicity; exact versions presented at implementation review before any dependency is added. |
| Language-service boundary | In-process Tokio worker inside the existing broker (analysis is pure computation; crash isolation via `spawn_blocking` + panic-catching with the Phase 1 `restart()` restart pattern). No LSP server/JSON-RPC stack needed for the single-client IDE; an external LSP process remains an option if a future phase requires external tooling. |
| Version semantics | Disk identity = Phase 2 `mvxrev-` revision tokens (unchanged). Editor buffers carry a separate monotonic `bufferVersion` so stale analysis results cannot overwrite newer diagnostics; tested in T3-07. |
| Metadata provenance | Static API metadata derived from the Phase 0 recorded type-library extraction, compiled in as versioned data files (23.5.0.506 first), rendered with explicit provenance; unknown versions fall back to the nearest qualified baseline with a marker; no proprietary binaries redistributed; no live CorelDRAW required. |
| Planning deliverables | [PHASE_03_PLAN.md](PHASE_03_PLAN.md), [PHASE_03_CHECKLIST.md](PHASE_03_CHECKLIST.md), this log. Phase 3 marked PLANNING in the roadmap; implementation awaits authorization. |
