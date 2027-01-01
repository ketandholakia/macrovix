# Phase 6 follow-up — usable local model

Status: **APPROVED 2027-01-01** by the operator. Gates 3 to 7 were approved 2027-01-01. Runs before `T7-01`.

Goal: Studio's AI answers from a model running on this computer, reads the project with approval, and proposes changes the operator applies. No cloud provider and no API key.

Covers `MVX-0062` (local part only), `MVX-0063` (settings only), `MVX-0064`, `MVX-0065`.

## 1. Gaps found in the delivered code

| Gap | Effect with a real model |
| --- | --- |
| ~~The approved context is shown, then dropped~~ | Fixed by `F-02` |
| ~~Tool results are not returned to the provider~~ | Fixed by `F-02` |
| ~~`ai_proposal_apply` checked workspace trust but not the `workbench_write` grant~~ | Fixed 2027-01-01 ([PR 4](https://github.com/ketandholakia/macrovix/pull/4)) |
| ~~A request cannot be cancelled while the provider is running~~ | Fixed by `F-04` |
| The AI panel is not reset on New Project | A preview of the previous project stays on screen |
| ~~`ai_sessions.provider_kind` allows only `mock`~~ | Fixed by migration `0018` |

## 2. Boundaries

- Loopback only: literal `127.0.0.1` or `[::1]`, no name lookup, no redirects, no system proxy.
- The transport lives in a new crate, so `macrovix-ai-core` keeps having no network code.
- Disabled until the operator enters an endpoint and model and turns it on.
- The preview names the endpoint and model. A local server can itself forward to a cloud service; Studio cannot detect that, and the setting says so.
- Model output stays untrusted: same tool policy, approvals, size limits and diff review.
- `run macro` and terminal stay refused.

## 3. Tasks

| ID | Task | Approval |
| --- | --- | --- |
| `F-01` | Require the `workbench_write` grant for AI apply, with tests — **done**, [PR 4](https://github.com/ketandholakia/macrovix/pull/4) | — |
| `F-02` | Carry the approved context and prior tool results in the request, within size limits; injection and redaction tests — **done** | Plan |
| `F-03` | Loopback adapter for the OpenAI-compatible chat endpoint common local servers offer, with deadline and cancel; tested against a fake server — **done** ([ADR-061](adr/ADR-061.md)), not connected to the app | Gates 3 and 4 |
| `F-08` | Give the model each approved file's revision token and line numbers; without them it cannot make a valid `proposePatch` (found during `F-03`). Before `F-07` — **done**: only an attached file sent unchanged gets them; redacted, cut or search-found files cannot be patched | Plan |
| `F-04` | Settings for endpoint, model and on/off; label answers with the model instead of "Simulated"; Cancel during a request — **done** ([ADR-062](adr/ADR-062.md)) | Gates 5 and 6 |
| `F-05` | Grant and revoke workspace trust and the write grant from Studio | Gate 7 ([proposal](PHASE_06_F05_PROPOSAL.md)), done ([ADR-063](adr/ADR-063.md)) |
| `F-06` | Reset the panel on project change — **done** | Plan |
| `F-07` | Real-window acceptance with the fake server, clean-checkout, then a manual run against a real local model | Operator |

`F-06` is a fix that needs no new approval beyond this plan.

## 4. Approval gates

| Gate | Decision | Recommendation |
| --- | --- | --- |
| 3 | HTTP client dependency, after a dependency report | A small pinned blocking client without TLS; loopback needs none |
| 4 | Egress to a loopback endpoint | Approve loopback only |
| 5 | Two commands to read and save AI settings (ACL 56 to 58) | Approve when the diff is proposed |
| 6 | Migration to allow `localEndpoint` sessions (next free number) | Approve when the SQL is proposed |
| 7 | Trust and grant controls | Separate proposal: workspace trust also unlocks non-AI features, so it is wider than AI |

## 5. Decisions

1. **Which local server do you use or plan to use?** The adapter targets the common endpoint; the manual run needs a real one.
2. **Trust in the app now?** Decided: yes, through the Gate 7 proposal. Without it, answers work but tools and apply need the developer helper `issue_local_grant`.

## 6. Verification

Positive, failure, denied and unsupported cases; a fake server that is slow, malformed, oversized, redirecting, or calls forbidden tools; non-loopback endpoints refused; history holds no content; `scripts/verify.ps1` and clean-checkout. A fake server proves the protocol handling, not how a real model behaves.
