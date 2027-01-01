# Phase 6 — AI implementation plan (provider adapters, context, tools, diff approval)

Status: **APPROVED (2026-12-29, operator Gate 1; [ADR-017](adr/ADR-017.md) accepted in the same decision).** Phase 5 is COMPLETE ([ADR-053](adr/ADR-053.md)). Plan approval authorizes the planning artifacts; **implementation (`T6-01` onward) still requires a separate operator go**.

Authoritative scope: [prompts/phase-06.md](../prompts/phase-06.md) (`Provider adapters, context, tools, diff approval`; acceptance = permission and privacy tests) reconciled against [AI_AGENT_SPEC.md](AI_AGENT_SPEC.md), [ADR-017](adr/ADR-017.md), [SECURITY_MODEL.md](SECURITY_MODEL.md), [ARCHITECTURE.md](ARCHITECTURE.md), [UI_UX_SPEC.md](UI_UX_SPEC.md) (AI activity-bar entry, AI sidebar), [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md) (AI history via feature migration), [TEST_STRATEGY.md](TEST_STRATEGY.md) (denied-AI-tools coverage), [BACKLOG.md](BACKLOG.md) (`MVX-0022`..`MVX-0025`), and the Phase 5 closure records ([PHASE_05_EXIT_REVIEW.md](PHASE_05_EXIT_REVIEW.md)).

## 1. Objectives and hard boundaries

Deliver an optional, consent-first AI layer on top of the closed Phase 0–5 platform:

1. **Provider adapters (`crates/ai-core`)**: provider-independent adapters (mock, local endpoint, cloud OpenAI-compatible) behind a `ProviderAdapter` trait — streaming, tool calls, and structured output detection per [AI_AGENT_SPEC.md](AI_AGENT_SPEC.md). Providers are **disabled by default**; Studio remains fully functional offline.
2. **Context engine**: bounded, workspace-scoped, provenance-labeled context assembly (project files, diagnostics, Git diff, version-specific API metadata from the Phase 3 metadata store). **Outbound context is previewed and requires explicit consent before anything is sent.** Retrieved content is treated as untrusted data.
3. **Tool registry**: AI tool calls are **typed and brokered** — the backend authorizes every call against a deny-by-default allowlist mapped to existing Phase 2–5 read-only/gated commands. No AI path creates new execution authority.
4. **Diff approval**: AI-proposed patches are typed diff proposals bound to workbench revision tokens; they render in the existing Monaco diff surfaces and **apply only through the existing two-gated workbench mutation/replacement flows** (preview → consent → revision-checked commit), never through a separate write path.

Hard boundaries preserved throughout Phase 6:

- The active ACL is exactly **50** entries, main-window only ([ADR-045](adr/ADR-045.md)–[ADR-050](adr/ADR-050.md)). Any AI command increment is a separate permission-diff approval (Gate 2 below); ACL membership never substitutes for authorization.
- **No CorelDRAW activation, VBA execution, or GMS modification by any AI path.** `run macro` and native tool surfaces are refused in Phase 6 (`NQ-07` remains blocked; [ADR-044](adr/ADR-044.md)).
- **No arbitrary shell/terminal tool.** Refused in Rust and UI (AGENTS.md: no arbitrary frontend shell).
- **All provider network egress originates in Rust.** The WebView never contacts providers; CSP and the bundled-asset navigation guard are unchanged.
- **Secrets only in the OS vault** (DPAPI / Credential Manager). Keys never enter SQLite, logs, the frontend, or AI context; audit records outcomes without secrets ([SECURITY_MODEL.md](SECURITY_MODEL.md)).
- **Prompt-injection posture**: provider output is untrusted input — typed contracts only, no path/shell passthrough, bounded sizes, and no automatic execution of any tool call without approval.
- AI is optional and offline-first: disabling it must not degrade any existing workflow (ADR-017 provider independence).

## 2. Proposed architecture

```mermaid
flowchart TD
    UI[Studio AI Panel: modes, outbound-context consent, tool approvals, diff review] --> CMD[Tauri Main-Window Commands]
    CMD --> GATE[Rust Trust & Scoped Grant Gate]
    GATE --> CORE[crates/ai-core: Session, Budgets, Tool Policy, Audit]
    CORE --> CTX[Context Builder: bounded, redacted, workspace-scoped]
    CORE --> ADP[ProviderAdapter trait -> mock / local / cloud adapters]
    CORE --> TOOLS[Tool Registry -> existing brokered commands only]
    TOOLS --> EX[execution-manager / workbench / language / metadata commands]
    CORE --> DIFF[Diff Proposals -> Monaco review -> two-gated workbench mutation]
    CORE --> DB[(SQLite: ai_sessions / ai_tool_calls / ai_diff_proposals, 0017)]
    CORE --> VAULT[DPAPI / Credential Manager key vault]
    ADP -. egress disabled by default .-> NET[HTTPS from Rust only]
```

- **Reuse of existing infrastructure**: `crates/security` (trust, expiring/revocable grants), `crates/database` (migration discipline), `crates/workbench` (containment, revision tokens, read-only Git/language surfaces), `crates/execution-manager` (gated dispatch), the Phase 3 metadata store (provenance-labeled API lookup), and the Phase 2 Monaco diff/conflict surfaces.
- **Cancellation semantics** follow Phase 5: in-flight provider streams can be cancelled cleanly (no native side effects); a tool call that has been *dispatched* to a mutating command follows that command's own `UNKNOWN` discipline — the AI layer never retries mutations.

## 3. Capability tiers

| Tier | Capabilities | Evidence / Gate |
|---|---|---|
| **1. Offline / mock (default)** | Mock provider with deterministic streaming/tool-call/structured-output fixtures; context builder; tool policy; diff proposal/review/apply flow; full unit + contract + real-window harness coverage | Implemented and tested without any network or external runtime |
| **2. Local endpoint** | OpenAI-compatible adapter against an operator-configured loopback endpoint (e.g., local model server); same policy/budget/consent machinery | Operator enablement + key/endpoint config; privacy tests prove egress only to the configured endpoint |
| **3. Cloud adapters** | Same adapter surface for cloud endpoints | Implemented and policy-qualified, but **network egress disabled by default**; activation is a separate operator decision with vault-stored credentials; live-cloud qualification is on-demand, never fabricated |
| **4. Requires native qualification** | `run macro` tool, native COM inspection surfaces, AI-assisted debugging write actions | Refused in Phase 6 (`NQ-07`/`NQ-08` open, [ADR-044](adr/ADR-044.md)); MVX-0040 unchanged |
| **5. Unsupported (refused)** | Arbitrary terminal/shell tool, AI auto-execution without approval, direct file writes outside the two-gated mutation flow, unredacted context export, AI code in the WebView process, telemetry | Explicitly refused in Rust and UI; negative tests required |

## 4. Tool policy matrix

| Tool (per [AI_AGENT_SPEC.md](AI_AGENT_SPEC.md)) | Phase 6 disposition | Backend authority |
|---|---|---|
| read / search | Allowed, read-only | Existing workbench/language index read commands |
| API lookup | Allowed, read-only | Phase 3 metadata store queries (provenance-labeled; never invents members) |
| inspect selection | Allowed, read-only | Static inspector / metadata descriptors |
| propose patch | Allowed, typed diff proposal | Typed diff contracts; apply only via two-gated mutation flow |
| validate / build / test | Allowed via existing gates | F1 controlled-build commands under `CSHARP_WORKSPACE_BUILD_ENABLED` and existing consent — no bypass |
| run macro | **Refused (Phase 6)** | Native execution requires `NQ-07` qualification ([ADR-044](adr/ADR-044.md)) |
| terminal / shell | **Refused** | No arbitrary shell (AGENTS.md) |

Every allowed call is deny-by-default, per-call audited (`ai_tool_calls`), size- and rate-bounded, and re-evaluated against trust/grant/expiry at dispatch — identical discipline to Phase 5 commands.

## 5. Threat model & privacy controls

- **Prompt injection**: provider/model output and tool results are untrusted data; only typed, schema-validated structures cross the trust boundary; no instruction-following channel can invoke commands directly.
- **Context exfiltration**: outbound context is assembled, redacted (secrets/paths redaction rules from Phase 5 log discipline), previewed in the UI, and consented per send; sensitive-file sends require explicit approval; the preview shows exactly what leaves the machine.
- **Secrets**: DPAPI/Credential Manager vault; keys redacted in every log/audit surface; tests assert key material never appears in DB rows, logs, or AI context.
- **Destructive artwork/actions**: diff approval + existing target-confirmation/backup flows ([SECURITY_MODEL.md](SECURITY_MODEL.md)); AI proposals carry the same revision-token binding as manual edits.
- **Supply chain**: any new HTTP/JSON dependency is pinned, reported (dependency-install report precedent), and added only after operator approval.
- **Audit**: sessions, tool calls, and diff applications are recorded without secrets; audit is append-only and bounded.

## 6. Architecture impact, dependencies, migrations, and ACL

- **New crate**: `crates/ai-core` (domain logic: session, budgets, tool policy, context builder, diff proposals; adapters and transport behind traits). Domain code does not depend on UI or infrastructure implementations.
- **Dependencies**: pinned HTTP/JSON client (e.g., `reqwest` + rustls or a minimal alternative) — subject to a dependency report and operator approval before installation; no unrelated upgrades.
- **Database**: proposed migration `0017_ai_history.sql` (`ai_sessions`, `ai_tool_calls`, `ai_diff_proposals`) — requires the migration approval gate; no existing table semantics change.
- **Commands & ACL**: new AI commands (session start/stop, context preview/approve, tool invoke, diff propose/review/apply) — exact-increment permission-diff proposal, separate approval (Gate 2). Current ACL stays exactly **50** until then.
- **Frontend**: AI activity-bar view + sidebar per [UI_UX_SPEC.md](UI_UX_SPEC.md); no remote assets; no CSP changes.

## 7. Sequenced task breakdown

| ID | Task | Dependencies | Scope & Expected Modules | Approval Gate |
|---|---|---|---|---|
| **T6-01** | AI contracts + codegen | None | `contracts/ai.schema.json` (sessions, modes, context packs, tool calls, diff proposals), `tools/codegen/ai.mjs`, TS/Rust/C# fixtures + drift checks | Plan approval |
| **T6-02** | `crates/ai-core` provider abstraction | T6-01 | `ProviderAdapter` trait, bounded envelopes, streaming/tool-call/structured-output detection, timeout/cancel, budget limits, deterministic errors | Plan approval |
| **T6-03** | Secrets vault + settings | T6-02 | DPAPI/Credential Manager key storage, settings validation, redaction enforcement, keys-never-leave-Rust tests | Plan approval |
| **T6-04** | Context engine | T6-02 | Bounded workspace-scoped assembly (files, diagnostics, Git diff, API metadata), redaction, provenance, outbound-context preview contract | Plan approval |
| **T6-05** | Tool policy registry + mock provider loop | T6-02, T6-04 | Deny-by-default allowlist, typed tool-call audit, bounded agent-mode loop (per-call approval), mock provider fixtures | Plan approval |
| **T6-06** | Diff proposal pipeline | T6-05 | Typed proposals bound to revision tokens, Monaco review, apply only via two-gated mutation flows | Plan approval |
| **T6-07** | Studio AI panel UI | T6-03..T6-06 | AI view/sidebar, modes, consent surfaces, tool/diff approvals, offline-first behavior | Plan approval |
| **T6-08** | Tauri commands & permission-diff gate | T6-07 | `ai_commands.rs`, exact-increment ACL proposal, migration `0017` activation | **Separate ACL/migration approval** |
| **T6-09** | Permission & privacy test suite + real-window acceptance | T6-08 | Positive / failure / denied / unsupported / injection cases; egress-disabled and secrets-redaction proofs; `stage-ai-acceptance.mjs` over CDP | Plan approval |
| **T6-10** | Full regression, `verify.ps1`, clean-checkout, exit review + closure ADR | T6-09 | `scripts/verify.ps1`, `scripts/clean-checkout-verify.ps1`, `PHASE_06_EXIT_REVIEW.md`, closure ADR | Interactive run / exit review |

**Critical path**: `T6-01` → `T6-02` → `T6-04` / `T6-05` → `T6-06` → `T6-07` → `T6-08` → `T6-09` → `T6-10`.

**Out of scope (recorded, not removed)**: extension-contributed AI tools ([EXTENSION_SDK.md](EXTENSION_SDK.md), Phase 7); native `run macro`/debug write surfaces (gates open); debug-mode AI surfaces beyond read-only pass-through of already-qualified F2 data; A2-prep/A3 deferrals (MVX-0059/0060, on demand); live-cloud qualification without operator-provisioned credentials.

## 8. Verification strategy & explicit approval gates

- **Automated**: cross-language TS/Rust/C# fixture drift checks; `ai-core` unit tests (budgets, policy, redaction, cancellation); contract tests; permission/privacy suite (positive, failure, denied, unsupported, prompt-injection, egress-disabled, secrets-redaction); real-window Playwright acceptance; preserved Phase 0–5 regressions.
- **Interactive**: `scripts/verify.ps1` and clean-checkout verification at the final commit.
- **Approval Gates**:
  1. **Gate 1 — SATISFIED (2026-12-29)**: Plan approved; [ADR-017](adr/ADR-017.md) provider independence accepted in the same decision.
  2. **Gate 2**: Separate ACL increment + migration `0017` approval (before `T6-08`).
  3. **Gate 3**: Any new dependency installation (HTTP client) after dependency report review.
  4. **Gate 4**: Per-provider egress activation (local/cloud) is a separate operator decision with vault-stored credentials; live-cloud evidence is never fabricated.
