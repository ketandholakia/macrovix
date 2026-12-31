# Phase 6 — AI checklist (provider adapters, context, tools, diff approval)

Status: **IN PROGRESS — T6-01..T6-04 delivered** (plan approved 2026-12-29, operator Gate 1; [ADR-017](adr/ADR-017.md) accepted). Implementation (`T6-01` onward) requires a separate operator go. Active production ACL is exactly **50** (main-window only); all four production dispatch gates remain `false`; native gates `NQ-03b`/`NQ-07`/`NQ-08` remain open ([ADR-044](adr/ADR-044.md)).

## Planning deliverables

- [x] Read `prompts/phase-06.md`, [AI_AGENT_SPEC.md](AI_AGENT_SPEC.md), [ADR-017](adr/ADR-017.md), [SECURITY_MODEL.md](SECURITY_MODEL.md), [ARCHITECTURE.md](ARCHITECTURE.md), [UI_UX_SPEC.md](UI_UX_SPEC.md), [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md), [TEST_STRATEGY.md](TEST_STRATEGY.md), and Phase 0–5 closure records.
- [x] Record formal Phase 5 closure ([ADR-053](adr/ADR-053.md), [PHASE_05_EXIT_REVIEW.md](PHASE_05_EXIT_REVIEW.md)).
- [x] Prepare dependency-ordered Phase 6 plan (`T6-01`..`T6-10`), capability tiers, tool policy matrix, threat model, and approval gates ([PHASE_06_PLAN.md](PHASE_06_PLAN.md)).
- [x] Operator approval of `PHASE_06_PLAN.md` (approved 2026-12-29, Gate 1, including acceptance of [ADR-017](adr/ADR-017.md) provider independence).

## Implementation tasks

- [x] T6-01 AI contracts + codegen (2026-12-29): `contracts/ai.schema.json` (20 typed defs — sessions/modes, provider envelopes, consent-gated context packs, brokered tool calls, revision-token-bound diff proposals; `x-protocol` 1.0), `tools/codegen/ai.mjs` (family generator; corrected the 53-bit bound-emission conditions), generated TS/Rust/C# bindings registered in `packages/protocol` (`ai` namespace), `crates/protocol` (`ai` module), and `MacroVix.Protocol`. Shared `ai.json` fixtures (44 accept/deny cases) judged identically by JSON Schema (`Test-Phase06Contracts.ps1` PASS), TypeScript (`@macrovix/protocol` **22/22**), Rust (`macrovix-protocol` **8/8**), and C# (`MacroVix.Protocol.Tests` PASS); `pnpm lint` drift checks pass for all seven generators; `cargo fmt`/`clippy -D warnings` clean; `dotnet build -warnaserror` 0 warnings. Sibling-generator latent gap recorded as [MVX-0061](BACKLOG.md).
- [x] T6-02 `crates/ai-core` provider abstraction (2026-12-29): new domain crate (`macrovix-ai-core`; deps only `macrovix-protocol` + pinned serde/serde_json) with the synchronous, cancellation-cooperative `ProviderAdapter` trait (`kind`/`provenance`/`stream` over `&AtomicBool` cancel, house `RuntimeProvider` style), bounded `AiCompletionRequest` envelope (prompt ≤ 16 KiB, session/context-pack id caps, validated at construction), `AiBudget` (stream-bytes/event/tool-call caps + wall-clock deadline, checked per emission), provider-frame detection (`parse_provider_frame`: text/toolCall/structured/usage/done/error JSON frames, byte-capped, tool names validated against the contract enum, usage counters JS-safe), and the Tier-1 offline `MockProviderAdapter` (deterministic scripted turns fed through the same detection pipeline; script exhaustion and every failure mode carry fixed deterministic codes). 8/8 in-crate tests incl. contract conformance of every emitted event via `check_ai_value`, budget exhaustion per dimension, cancel before/mid-stream, deadline, and malformed-frame reasons. Verified: `cargo fmt --all --check`, `cargo clippy --locked -p macrovix-ai-core --all-targets -- -D warnings`, `cargo test --locked -p macrovix-ai-core` (**8/8**), `cargo check --locked --workspace`; Cargo.lock gains only the new member (no new external dependencies). No egress, no ACL change.
- [x] T6-03 Secrets vault + settings (2026-12-31, [ADR-054](adr/ADR-054.md)): Credential Manager vault and `SecretValue` in `crates/security`; `AiSettings` validation and `RedactingAdapter` in `crates/ai-core`. `cargo fmt --check` and workspace clippy (`-D warnings`) clean; `macrovix-ai-core` **16/16**, `macrovix-security` **7/7**. No new external dependency, ACL change or migration. Limitations in ADR-054. Full `verify.ps1` not run for this slice.
- [x] T6-04 Context engine (2026-12-31, [ADR-055](adr/ADR-055.md)): bounded, redacted, provenance-labeled assembly (project files, editor selection, diagnostics, Git diff, API metadata) with a digest-bound consent preview in `crates/ai-core`. `cargo fmt --check` and workspace clippy (`-D warnings`) clean; `macrovix-ai-core` **23/23**. No new external dependency, ACL change or migration. Limitations in ADR-055. Full `verify.ps1` not run for this slice.
- [ ] T6-05 Tool policy registry + mock provider loop (deny-by-default allowlist, audited typed tool calls, bounded agent mode).
- [ ] T6-06 Diff proposal pipeline (revision-token-bound proposals, Monaco review, apply only via two-gated mutation flows).
- [ ] T6-07 Studio AI panel UI (AI view/sidebar, modes, consent surfaces, offline-first).
- [ ] T6-08 Tauri commands & permission-diff gate (`ai_commands.rs`, ACL increment proposal, migration `0017_ai_history.sql`) — **separate ACL/migration approval**.
- [ ] T6-09 Permission & privacy test suite + real-window acceptance (positive/failure/denied/unsupported/injection, egress-disabled and secrets-redaction proofs).
- [ ] T6-10 Full regression, `verify.ps1`, clean-checkout, exit review + closure ADR.

## Boundaries (unchanged from the plan)

- No AI path activates CorelDRAW/VBA/GMS execution; `run macro` and terminal/shell tools are refused.
- Providers disabled by default; all egress from Rust only; secrets only in the OS vault; Studio remains fully functional offline.
- ACL stays exactly **50** until a separately approved permission-diff gate; no dispatch authority is created by AI surfaces.
