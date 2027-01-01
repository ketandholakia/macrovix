# Phase 6 evidence

## T6-09 — permission and privacy suite, real-window acceptance (2026-12-31)

`scripts/verify.ps1` exit 0: 448 Rust tests, 52 Studio tests, 22 protocol tests, contract checks and desktop smokes. Clean-checkout verification passed later at `2d75a6e` (`T6-10`).

| Area | Proof |
| --- | --- |
| Permission | ACL exactly 56; only the `main` window label is served; restricted workspace and trust revoked between approval and execution or apply; stale, forged, replayed and unapproved decisions; full mode and tool policy matrix |
| Injection | A provider assumed to obey planted instructions: `terminal`, `runMacro`, patches to parent, absolute, `.env` and `.git` paths, and extra tool arguments all stop with the files unchanged |
| Privacy | Vaulted value and token absent from preview, tool results, answer and audit; Git diff redacted with `.env` withheld; junctions not followed; history holds no prompt, source or secret |
| Egress | `macrovix-ai-core` has only internal and serde dependencies and no socket code; in the real window the page requested nothing remote and the Studio process held no TCP connection |
| Failure | Provider failure ends the session; a file changed after review is not overwritten |

Real window: `apps/studio/e2e/stage-ai-acceptance.mjs`, 19 checks over CDP on the debug build with a disposable state directory. It replaces the `T6-08` smoke. Debug builds read a scripted mock from `MACROVIX_AI_SCRIPT`; the script checks that the release binary does not contain that name.

Fixed here: a session whose provider failed was never closed in history.

## Correction (2027-01-01)

As delivered, `ai_proposal_apply` checked workspace trust but not the `workbench_write` grant, short of the two-gated flow the plan requires, and no test covered it. Apply now requires both; revoked and expired grants are tested, and the acceptance script checks a missing one (now 20 checks).

## Limits

- Everything uses the offline mock. No real model, so nothing here measures how one behaves.
- The loop does not yet return tool results to the provider.
- The typed request is not pattern-redacted; only vaulted keys are refused. It is the operator's own text.
- Egress proofs cover the AI crate and one observed run; the TCP check is a single sample, and other Studio dependencies are not audited.
- The main-window check is tested on the label, not by calling from a second window.
