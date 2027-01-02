# Phase 7 — Ecosystem plan (packages, extensions, CLI, installer, Hub design)

Status: **APPROVED 2027-01-01** by the operator, with the three recommendations in §5. `T7-01` is done ([ADR-064](adr/ADR-064.md)); Gate A was approved 2027-01-02 ([report](PHASE_07_DEPENDENCY_REPORT_GATE_A.md)). `T7-02` is done ([ADR-065](adr/ADR-065.md)). `T7-03` is done ([ADR-066](adr/ADR-066.md)). `T7-04` is implemented ([ADR-067](adr/ADR-067.md)). `T7-05` is implemented ([ADR-068](adr/ADR-068.md)). Gate B was approved 2027-01-02 ([proposal](PHASE_07_MIGRATION_PROPOSAL_GATE_B.md)). Later tasks require a separate go, and Gates C and D are not approved.

Scope: [prompts/phase-07.md](../prompts/phase-07.md). Exit gate: signed package and upgrade tests. Dependency: Phase 6, closed for the offline scope ([ADR-060](adr/ADR-060.md)). Specs: [PACKAGE_FORMAT.md](PACKAGE_FORMAT.md), [EXTENSION_SDK.md](EXTENSION_SDK.md), [BUILD_AND_RELEASE.md](BUILD_AND_RELEASE.md), [SECURITY_MODEL.md](SECURITY_MODEL.md), ADR-018 and ADR-022 (both proposed). Backlog: `MVX-0026`..`MVX-0030`.

## 1. Where the repo stands

- `contracts/package.schema.json`, `extension.schema.json` and `lockfile.schema.json` exist as minimal schemas with no bindings, version field or bounds.
- No package, extension or CLI code exists.
- `bundle.active` is `false`, so there is no installer. `scripts/package-portable.ps1` makes a portable ZIP.
- No ZIP or signature dependency is in the workspace.

## 2. Boundaries

- Installing a package never runs anything from it. No install scripts.
- Extensions are **declarative only** in this phase (templates, snippets, themes, workflows). Process isolation is not sandboxing, so hosting third-party code waits for an enforceable restricted runtime. `extension.schema.json` requires `main`; it must change.
- Default deny: a package's permissions are requests, granted only by the operator.
- No signing key in the repository, CI logs or the application data directory.
- No network: install is from a local file. The Hub is a design document only.
- Native gates stay open; nothing here activates CorelDRAW.

## 3. Tasks

| ID | Task | Depends | Approval |
| --- | --- | --- | --- |
| `T7-01` | Package, lockfile and extension contracts with bounds and TS/Rust/C# bindings; canonical manifest and digest list | — | Plan |
| `T7-02` | Safe archive reader and writer: traversal, absolute paths, reparse points, duplicate normalized names, size and ratio limits | 01 | Gate A |
| `T7-03` | Signing, verification and trusted-publisher store | 02 | Gate A |
| `T7-04` | Stage, verify, resolve, activate; upgrade, rollback, uninstall; lockfile | 03 | Gate B (migration) |
| `T7-05` | CLI over the same services: pack, sign, verify, install, list, remove; stable exit codes per [SRS.md](SRS.md) | 04 | Plan |
| `T7-06` | Declarative extension contributions and enable/disable | 04 | Plan |
| `T7-07` | Studio package view and commands | 06 | Gate C (ACL above 56) |
| `T7-08` | Per-user Windows installer with upgrade, repair, uninstall and rollback tests; user projects preserved | 04 | Gate D |
| `T7-09` | Hub design document | 03 | Plan |
| `T7-10` | Regression, clean-checkout, exit review | all | Operator |

## 4. Approval gates

| Gate | Decision | Recommendation |
| --- | --- | --- |
| A | New dependencies for ZIP and signatures, after a dependency report | One pinned ZIP crate and one Ed25519 crate. Alternative: ECDSA through Windows CNG, which avoids a signing crate but adds unsafe code |
| B | Migration for `packages`, `extensions` (next free number) | Approve when the SQL is proposed |
| C | Exact ACL increment | Approve when the diff is proposed |
| D | Installer tooling download and code-signing certificate | Build an unsigned installer first; a certificate is a purchase only you can make, and release needs it |

## 5. Decisions (approved)

1. **Declarative extensions only?** Decided: yes.
2. **Who signs packages?** Decided: publishers hold their own keys and the operator trusts each public key; no central authority.
3. **Installer in this phase?** Decided: yes, unsigned, with signing recorded as a release blocker.

## 6. Verification

Positive, failure, denied and unsupported cases per task; malicious-archive fixtures; tampered, unsigned, unknown-publisher and revoked-key refusal; upgrade and rollback interrupted at each step; real-window acceptance for the package view; `scripts/verify.ps1` and clean-checkout at the final commit.

## 7. Carried from Phase 6

The [local model follow-up](PHASE_06_FOLLOWUP_LOCAL_MODEL_PLAN.md) is to run before `T7-01`.

Not in this plan unless you add them: `MVX-0062`..`MVX-0067` (real AI providers, workspace trust and related). The AI panel is also not reset on New Project; fix it before `MVX-0064`. CI is not registered (`MVX-0057`).
