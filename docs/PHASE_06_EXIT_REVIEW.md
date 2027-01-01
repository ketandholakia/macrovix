# Phase 6 — Exit review

Status: **FINAL — Phase 6 COMPLETE for the offline scope** (accepted 2027-01-01, [ADR-060](adr/ADR-060.md)). Providers beyond the offline mock are not delivered.

Final qualified commit: `2d75a6ed1d30940653d23a0f3d70ac9e4d8016ca`.

## Delivered

| Task | Result |
| --- | --- |
| `T6-01`, `T6-02` | AI contracts with TS/Rust/C# bindings; provider trait, budgets and offline mock |
| `T6-03` | Credential Manager vault, settings validation, redaction ([ADR-054](adr/ADR-054.md)) |
| `T6-04` | Bounded, redacted context with digest-bound consent ([ADR-055](adr/ADR-055.md)) |
| `T6-05` | Deny-by-default tool policy, per-call approval, audit ([ADR-056](adr/ADR-056.md)) |
| `T6-06` | Revision-bound diff proposals ([ADR-057](adr/ADR-057.md)) |
| `T6-07` | Studio AI panel and diff review ([ADR-058](adr/ADR-058.md)) |
| `T6-08` | Six commands (ACL 56), migration `0017` ([ADR-059](adr/ADR-059.md)) |
| `T6-09` | Permission and privacy tests, real-window acceptance ([evidence](PHASE_06_EVIDENCE.md)) |

## Exit gate: permission and privacy tests

Met for the offline scope; the table in [PHASE_06_EVIDENCE.md](PHASE_06_EVIDENCE.md) lists the proofs.

## Not delivered (backlog `MVX-0062`..`MVX-0067`)

The plan's objectives or [AI_AGENT_SPEC.md](AI_AGENT_SPEC.md) name these:

1. **Local-endpoint and cloud adapters.** Only the mock exists. A network adapter needs Gate 3 (dependency) and Gate 4 (egress).
2. **Provider settings and key entry.** The vault and validation have no screen or command.
3. **Workspace trust.** Nothing in the app grants it, so tools and apply are unreachable in the shipped build.
4. **Tool results are not returned to the provider**, so agent mode cannot act on what it reads.
5. **Validate/build/test tools.** `validateBuild` is refused; there is no test tool.
6. **Context choices.** The panel offers the open file and Git diff. Editor selection, diagnostics and API metadata exist in the builder only.

`run macro` and terminal are refused by design.

## Other limitations

- The typed request is not pattern-redacted; only vaulted keys are refused.
- A pending request or proposal is lost on restart.
- The main-window check is tested on the label, not from a second window.
- Native gates `NQ-03b`/`NQ-07`/`NQ-08` stay open and the four production dispatch gates stay `false`.
- ADR-054 to ADR-059 await review.

## Verification

| Check | Result |
| --- | --- |
| `scripts/verify.ps1` on the `T6-09` tree | exit 0: 448 Rust, 52 Studio, 22 protocol tests, contract checks, desktop smokes, AI acceptance 19/19 |
| `scripts/clean-checkout-verify.ps1` at `2d75a6e` (2027-01-01) | PASS: fresh clone, doctor and full pipeline exit 0, tree clean |
