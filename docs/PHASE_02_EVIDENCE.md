# Phase 2 — Planning evidence

**2026-11-30:** Phase 1 closed ([ADR-034](adr/ADR-034.md)); Phase 2 planning only. No Phase 2 implementation, no dependency installation, no CorelDRAW activation, no VBA execution, no GMS modification.

| Evidence | Actual result |
|---|---|
| Authoritative scope review | `prompts/phase-02.md` (workbench, project files, Monaco, API browser, native macro and C# run; acceptance = end-to-end authorized run) reconciled against `PROJECT_FORMAT`, `UI_UX_SPEC`, `DATABASE_SCHEMA`, `EXECUTION_ENGINE`, `IPC_PROTOCOL`, `COREL_BRIDGE_SPEC`, `TEST_STRATEGY`, `SECURITY_MODEL` and the implemented Phase 1 source. The workbench/project/editor scope is Phase 2; the API browser placeholder, native macro and C# run remain later-phase (execution requires qualification beyond Phase 2). |
| Monaco Editor availability | `npm view monaco-editor` → latest `0.58.0` (published 2026-11-23 by `microsoft1es`, over 24 hours old — passes the `minimumReleaseAge` policy), license MIT, `next` is a dev build (not proposed). Exact pin proposed: `monaco-editor 0.58.0`. `@monaco-editor/react` deliberately not proposed (keeps loader control and reduces the dependency set). |
| Dependency policy | One new dependency proposed total (`monaco-editor 0.58.0`, exact pin, lockfile addition at implementation time after approval). Everything else reuses existing pinned tooling. |
| Security pre-checks | New Tauri commands will each require dedicated `allow-*` grants; the capability file diff is called out for operator approval. No CSP change is proposed yet; T2-06 prototypes CSP compatibility first and escalates only with evidence. Path resolution stays server-side within the trusted workspace; the frontend never passes raw filesystem paths. |
| Database change | One migration proposed (`0003_workbench.sql`: `projects`, `recent_projects`, `editor_sessions`, `workbench_layout`) with the established rollback/file-release test pattern. |
| Native boundary | Phase 2 uses the qualified read-only handshake results only; five connection states rendered distinctly; no additional live CorelDRAW activation is required or authorized during Phase 2. |
| Phase 1 regression obligation | Phase 2 suites must preserve the 141 Phase 0 checks, the Phase 1 Rust/.NET/TS suites, ten cross-process IPC tests and the three Phase 1 desktop smokes. |

**Planning deliverables:** [PHASE_02_PLAN.md](PHASE_02_PLAN.md), [PHASE_02_CHECKLIST.md](PHASE_02_CHECKLIST.md), this log. Phase 2 marked **PLANNING** in the roadmap; implementation awaits plan approval.
