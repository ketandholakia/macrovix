# MacroVix — Srs

Status: proposed baseline v0.1; native capabilities require qualification.

## Functional contracts
The workbench shall expose project CRUD, editor recovery, session selection, capability reports, API search, execution history, diagnostics, Git diffs, form/workflow editing and package management. CLI shall reuse application services and return stable exit codes (0 success, 2 invalid input, 3 unavailable, 4 denied, 5 failed, 6 unknown outcome).
## Nonfunctional targets
On a documented reference Windows x64 machine: cold startup <=3 s excluding CorelDRAW; cached completion p95 <=150 ms; IPC overhead p95 <=10 ms excluding COM; critical domain coverage >=85%. Targets are provisional. Support keyboard navigation, high DPI, screen readers, offline operation and crash recovery.
## Acceptance
Each feature requires a positive, negative, denied, unsupported and recovery test where applicable. Native compatibility requires real licensed installations, not mocks.
