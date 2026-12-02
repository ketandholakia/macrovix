# Phase 4 — T4-10 Production Permission Review Package (PROPOSED, INACTIVE)

Status: **PROPOSED — NOT REGISTERED, NOT GRANTED, NOT ACTIVE.** Active production ACL remains **exactly 29** in `apps/studio/src-tauri/capabilities/main.json`.

## 1. Proposed exact command and permission increment (29 → 33)

| Command identifier | Permission identifier | Classification | Window scope | Filesystem / Native reachability |
|---|---|---|---|---|
| `form_validate` | `allow-form-validate` | Read-only pure validation | `main` only | Zero filesystem access; zero COM/native access |
| `form_resolve_events` | `allow-form-resolve-events` | Read-only static symbol lookup | `main` only | Reads in-memory `WorkspaceIndex` only; zero filesystem, zero VBA execution, zero COM |
| `workflow_validate` | `allow-workflow-validate` | Read-only pure graph validation | `main` only | Zero filesystem access; zero COM/native access |
| `workflow_simulate` | `allow-workflow-simulate` | Bounded offline mock simulation | `main` only | Mock `SimulationContext` only; zero filesystem, zero shell, zero VBA, zero COM |

## 2. Typed request and response contracts

Defined in `contracts/visual.schema.json` and generated into `packages/protocol/src/visual.generated.ts`, `crates/protocol/src/visual_generated.rs`, and `native/src/MacroVix.Protocol/Visual.Generated.cs`:

- `FormValidateRequest` → `FormValidateResult`
- `FormResolveEventsRequest` → `FormResolveEventsResult`
- `WorkflowValidateRequest` → `WorkflowValidateResult`
- `WorkflowSimulateRequest` → `WorkflowSimulateResult`

## 3. Authorization, resource limits, and concurrency

- **Workspace authorization**: Every call must validate `projectId` against registered `Studio.workbench_services` and enforce `authorize_workbench(&studio, false)` (read-only trust check; unknown project IDs refused).
- **Resource limits**: 1 MiB content cap, 256 controls/nodes, 512 edges, depth ≤ 8, loop `maxIterations` `1..=1000`, interpreter `maxSteps` `1..=10000`, 500-entry trace cap.
- **Cancellation & concurrency**: `workflow_simulate` executes inside `tokio::task::spawn_blocking` with cooperative `AtomicBool` cancellation and bounded step count; `script` nodes return `unsupported` without execution.

## 4. Literal capability diff (proposed only — NOT applied)

```diff
--- a/apps/studio/src-tauri/capabilities/main.json
+++ b/apps/studio/src-tauri/capabilities/main.json
@@ -31,6 +31,10 @@
     "allow-git-status",
     "allow-git-diff",
     "allow-git-stage",
-    "allow-git-commit"
+    "allow-git-commit",
+    "allow-form-validate",
+    "allow-form-resolve-events",
+    "allow-workflow-validate",
+    "allow-workflow-simulate"
   ]
 }
```

## 5. Planned negative security tests for T4-10

1. Exact 33-entry ACL parity test in `apps/studio/src-tauri/src/main.rs`.
2. Non-`main` window capability denial.
3. Unknown `projectId` and path-traversal `relativePath` rejection before parsing.
4. Oversized (> 1 MiB) and cyclic/deeply-nested payload rejection.
5. `script` node offline simulation refusal (`SimulationStatus::Unsupported`).
