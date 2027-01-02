# Phase 6 follow-up — usable local model

Status: **COMPLETE 2027-01-01** ([F-07 results](#f-07-results)). Approved 2027-01-01 by the operator. Gates 3 to 7 were approved 2027-01-01. Runs before `T7-01`.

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
| `F-07` | Real-window acceptance with the fake server, clean-checkout, then a run against a real local model — **done** ([results](#f-07-results)) | Operator |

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

## F-07 results

Recorded 2027-01-01 for `main` at `1e4fd87`.

**Automated.** `scripts/clean-checkout-verify.ps1` passed: doctor and the full pipeline from a fresh clone, including 29 real-window AI checks with the fake server, and the tree stayed clean.

**Real model.** Ollama 0.40.26 with `qwen3.5:4b`, fully on an RTX 3050 (8 GB), 16K context, cloud features off, listening on `127.0.0.1`. A one-off script drove the debug build on a throwaway project and database; it is not committed, and it answered the confirmation box with the debug-only stand-in.

- **Ask:** found the planted bug (`w + h` instead of `w * h`). The second sentence of the answer was muddled.
- **Edit:** called `proposePatch`; after approval the file held `w * h`. The model dropped the line's four-space indent.
- **Time:** about 3 minutes for the first answer (model load, warm-up and about 3,300 generated tokens, mostly reasoning); 2 to 8 seconds for later calls.

**Not covered.** One small example says little about quality on real macros. Only this model and server were used.

### Run in the release window

Done the same day on the operator's own database, with the same model. Write access was granted through the real Windows confirmation box, and one edit was previewed, proposed, approved and applied.

| Found | State |
| --- | --- |
| The open editor did not reload the file an apply wrote | Fixed after this run; checked by the automated real-window acceptance, not repeated with the real model |
| A refused proposal ends the request with only "a tool failed". One of three replays failed because the model gave a line number past the end of a one-line file | The message now gives the reason. The model can still make the mistake, and the request still ends |
| AI panel checkbox labels sit below their boxes | Fixed |
| Output panel timestamps are in UTC | Fixed: local time |
