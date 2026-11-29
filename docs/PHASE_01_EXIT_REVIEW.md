# Phase 1 — Exit review

Status: **Phase 1 remains open.** All foundation criteria are implemented and verified against the real production surface, but the qualified read-only native handshake failed on its single authorized attempt and is still an open mandatory criterion. A proposed exit decision is at the end.

## Evidence summary

- Phase 0 remains COMPLETE ([ADR-031](adr/ADR-031.md)); all **141** Phase 0 checks pass unchanged (90 policy/COM/VBA, 37 contract fixtures, 5 offline infrastructure, 6 CLI/runner, 3 offline VBA). No live activation and no GMS change occurred in Phase 1; the laboratory GMS digest still matches the Phase 0 recorded value.
- Per-method contracts: canonical `bridge-methods` schema, deterministic TS/Rust/C# generation (fmt-stable, drift-checked), 43 shared accept/deny fixtures passing identically in three languages, and a transport ingress gate (`-32601`/`-32602`/`-32603`) proven over the real pipe.
- IPC and lifecycle: authenticated current-user named pipe with role-separated HMAC, bounded frames, per-request and startup deadlines; worker-owned pipe with a bounded request queue (8), explicit backpressure refusal, pending-request termination without replay, fail-closed crash/timeout behavior, and an explicit operator-only `restart()` that always starts an empty, unauthorized instance. Nine deterministic cross-process tests pass, including wrong broker pid, malformed hello, zero-length frame, expired authentication context, handshake replay and second-client busy rejection.
- Workspace trust: authoritative Rust-boundary gate (`crates/security::evaluate`) re-read on every command; unknown workspaces denied; mock operations allowed in restricted workspaces; native connect requires trusted workspace plus a live `connect_read_only` grant; scoped, expiring, revocable grants persisted across restart (`0002_authorization_grants`); denials recorded as redacted diagnostics.
- Capabilities: default-deny provenance-checked registry, generation-bound, wired into the desktop mock session; approval cannot promote mock claims to verified native behavior.
- Diagnostics: bounded 512-entry in-memory log with classified, correlated events plus a rotating, redacted, byte- and count-bounded file sink for bridge requests and gate denials; fails soft on disk errors.
- Desktop: the production app launches for real and is verified three ways — window smoke with per-window screenshot and clean shutdown, a Playwright/WebView2 smoke over the production command boundary (ACL rejection, invalid-argument rejection, mock refusal, theme persistence, blocked remote navigation), and a mock-connected Playwright smoke (simulation labeling, capability provenance, disconnect/reconnect, transport-failure presentation, stale-state removal). Nine Rust security tests pin the static boundaries.
- Verification: `scripts/verify.ps1` passes end to end (doctor 6/6; frozen install + supply-chain policy; protocol and bridge drift; frontend lint/typecheck/test/build; contract fixtures; locked .NET zero-warning build; Rust fmt/clippy `-D warnings`; workspace unit suites database 5, platform-core 14, protocol 4, security 4, studio 9; nine cross-process IPC tests; production `tauri build --no-bundle`; all three desktop smokes). Phase 0 regression rerun 141/141.
- Git: three commits on `origin main` — `5523d059…` (baseline, 213 paths), `b78ef1cf…` (sqlx LF pin), `74efc594…` (Phase 1 implementation). Clean checkouts of the first baseline and (pending result) the final commit passed `doctor.ps1` and full `verify.ps1`.

## Mandatory criterion still open

**Qualified read-only native handshake — NOT PASSED.** The pre-native gate passed (GO) and the single authorized connection attempt was made against the verified CorelDRAW 2021.5 x64 build 23.5.0.506 laboratory installation (PID 10072, zero-drawing gate designed into the adapter). The production host **terminated unexpectedly during the attach dispatch**; the Rust client observed a transport failure and the test failed. No mutation, VBA invocation or GMS access exists in the adapter code paths; the post-attempt census showed CorelDRAW unchanged and the laboratory GMS digest unchanged. The failure was an unhandled exception escaping the dispatcher; the crash paths are hardened since (correlated `-32603`/`UNKNOWN` dispatcher errors, `-32008` adapter conversion, evidence written on failure). A **new operator authorization is required for exactly one further attempt**; until that attempt passes with complete cleanup evidence (reference release, filter restoration, census, zero mutations), Phase 1 cannot close.

## Remaining deferred work (non-blocking for the native gate)

- Persist per-install capability evidence rows into the SQLite `capability_evidence` table.
- Keyboard/focus UI automation and the full React state matrix (task 03 was outside this increment).
- CI runner execution of the dispatch-only workflow, including the documented Phase 0 lane.
- Playwright coverage beyond the three implemented desktop smokes.

## Proposed exit decision

**NO-GO for Phase 1 closure at this time.** Recommend: re-authorize exactly one read-only native handshake attempt on the hardened build; if it passes with complete cleanup evidence and unchanged census/GMS/artifacts, close Phase 1 with GO for Phase 2 subject to operator review of this file; if it fails again, keep Phase 1 open and treat the adapter as an open qualification item (the desktop, mock, trust, IPC and diagnostics foundation is complete and does not depend on native access).
