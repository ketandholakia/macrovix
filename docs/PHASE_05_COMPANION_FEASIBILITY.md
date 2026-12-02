# MacroVix — CorelDRAW Companion Feasibility Proposal (PROPOSED, DEFERRED TO PHASE 7)

Status: **FEASIBILITY STUDY ONLY — NOT AUTHORIZED FOR IMPLEMENTATION OR INSTALLATION.**

Per [ARCHITECTURE.md](ARCHITECTURE.md), [PRD.md](PRD.md), and [BACKLOG.md](BACKLOG.md) (`MVX-0042`), standalone MacroVix Studio has **zero** runtime dependency on an embedded CorelDRAW Companion, and Companion deployment qualification is scoped to **Phase 7**.

## 1. Why Investigate an Optional In-Process Companion?
In Phase 5 (`NQ-03` and `NQ-03b`), external out-of-process COM probes against CorelDRAW 2021.5 x64 (`23.5.0.506`) observed:
- `GetActiveObject` ROT attachment unavailable (`0x800401E3` `MK_E_UNAVAILABLE`) in both background and interactive PowerShell 7.7.0 sessions.
- Headless `CoCreateInstance(CLSCTX_LOCAL_SERVER)` `Application.VBE` and `GMSProjects.Load` faulted with `0x80010105` (`RPC_E_SERVERFAULT`).

An optional in-process Companion executing inside a **normally initialized interactive CorelDRAW desktop session** could avoid out-of-process ROT/headless initialization gaps, provided a vendor-supported mechanism is verified on `23.5.0.506`.

## 2. Evaluation Across Required Dimensions

1. **Execution inside a normally initialized interactive CorelDRAW instance:** Runs in-process with CorelDRAW's already-initialized UI/VBA host rather than spawning a headless `CoCreateInstance` server.
2. **Supported GMS/VBA integration:** In-process VBA/GMS code runs on CorelDRAW's main UI thread when triggered by the user or Scripts docker, but remains subject to CorelDRAW's macro security settings and must never auto-modify `GlobalMacros.gms`.
3. **Supported managed add-in mechanisms (unverified):** Inspection of `C:\Program Files\Corel\CorelDRAW Graphics Suite 2021\Programs64\Addons` shows built-in `ComAddon` and `ScriptHost` folders; however, third-party `.NET` / COM add-in / C++ SDK hosting contracts for `23.5.0.506` are **not yet verified** and must not be assumed supported without live qualification.
4. **CorelDRAW version compatibility:** Strictly gated per build (`23.5.0.506` Extended baseline only; Primary 2023–2026 builds remain `NOT_INVESTIGATED`).
5. **Communication with standalone Studio:** Studio starts and operates independently; Companion connects only as an optional client.
6. **Authenticated local IPC:** Named pipe or loopback transport with mutual version/token handshake, strict length/schema bounds, and no ambient trust.
7. **Session and process identity:** Verify Windows session ID, peer PID, process creation timestamp, and Authenticode signature before accepting any Companion connection.
8. **Thread affinity:** CorelDRAW COM/UI calls inside Companion must execute strictly on CorelDRAW's main STA thread; IPC I/O runs on background worker threads and marshals to STA.
9. **Document ownership:** Every request must bind to `ArtworkTarget` / document identity and generation; stale handles fail closed (`NOT_DISPATCHED`).
10. **Explicit mutation authorization:** Companion never grants COM/execution authority; all mutations still require Rust-side `Trust` + live grant + explicit operator consent.
11. **Deployment and removal:** Clean, reversible user-level install/uninstall + rollback without touching `GlobalMacros.gms` or undocumented registry/GMS internals.
12. **Macro security and trust boundaries:** Never weaken Trust Center settings, bypass VBA protection, or inject DLLs.
13. **Licensing and redistribution requirements:** Subject to CorelDRAW SDK licensing and Authenticode code-signing requirements (`MVX-0042`).
14. **Recovery and failure isolation:** Either CorelDRAW or Studio may exit in any order; Companion crash must not corrupt Studio's SQLite state, and in-flight mutations transition to `UNKNOWN` (`recoveryRequired = true`).

## 3. Phase Placement & Smallest Independently Approvable Feasibility Experiment
- **Phase placement:** **Keep deferred to Phase 7 (`MVX-0042`).** Phase 5 focuses on completing offline `T5-05` external runtime security and persistence without blocking on in-process CorelDRAW add-in hosting.
- **Smallest future feasibility experiment (not authorized now):** In a separately approved interactive CorelDRAW `23.5.0.506` session, test loading a minimal, signed, read-only `ComAddon` / C++ or `.NET` add-in (verified against official CorelDRAW 2021 SDK docs) that reads `Application.Version` + `Documents.Count` on the main STA thread, logs over a local named pipe to a test harness, and unloads cleanly with zero GMS/VBA execution.
