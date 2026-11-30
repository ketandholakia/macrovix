# MacroVix — Architecture

Status: proposed baseline v0.1; native capabilities require qualification.

## Boundaries
```mermaid
flowchart TD
 UI[React workbench] --> R[Tauri Rust services]
 CLI[CLI] --> R
 R --> DB[SQLite and filesystem]
 R --> B[C# bridge over authenticated pipe]
 B --> C[CorelDRAW COM STA]
 R --> W[Runtime workers]
 R --> E[Restricted extension host]
 R --> A[Optional AI providers]
```
Rust owns policy, projects, persistence and lifecycle; C# owns COM objects and apartment affinity. Studio operates independently. Companion is part of the full product vision and optional at runtime; embedded integration uses only supported mechanisms verified for the target build. Workers use brokered APIs; unrestricted native code is trusted only. Canonical schemas generate language bindings. Domain modules must not depend on UI or infrastructure implementations.
## Failure domains
One serialized dispatcher per connected session. Session and object handles are generation-scoped; disconnect or restart invalidates them and never kills CorelDRAW. If dispatch occurred or cannot be ruled out and a terminal outcome is unconfirmed, report `UNKNOWN`; reconcile before a new mutation and never auto-retry it. SQLite and atomic source writes are separate consistency boundaries.

The [Phase 0 advanced review](PHASE_00_ADVANCED_CAPABILITIES.md) proposes independent capability gates for editor access, event feeds, and optional Companion transport. A trusted signed Companion, if qualified, sends versioned and scoped requests to Rust over authenticated local IPC. It grants no general COM authority. Source indexing is separate from callable binding; neither native events nor source inference can authorize execution. Studio has no dependency on the Companion, native forms designer, or native debugger.

Phase 1 starts from the approved 23.5.0.506 development baseline. Keep host-specific details in capability-selected adapters; unsupported installs retain offline Studio. A separately buildable mock exercises the same transport and contracts. Keep the lab harness independently reproducible, including its consumed one-shot VBA policy. Only verified project and target identity plus explicit authorization can turn a registry candidate into a production call. See [ADR-031](adr/ADR-031.md) and the [foundation plan](PHASE_01_PLAN.md).

Phase 2 workbench mutations are protected by handle-based operation-time containment: pinned root and ancestor identities, pinned mutation targets with restrictive sharing, SHA-256-derived 53-bit revision tokens (JS-safe in JSON transport), handle-relative commits with fail-if-exists semantics and marker-verified interrupted-replacement recovery. See [ADR-035](adr/ADR-035.md).
