# Initial baseline commit plan — for review only, nothing is staged

Status: proposed 2026-11-29. The repository is on unborn `main` with **no commits and no staged files**. This plan proposes the first commit; staging, committing and pushing require separate approval.

## Proposed commit

One commit on `main`:

- Message: `Phase 0 evidence and Phase 1 foundation (contracts, IPC lifecycle, capability registry, diagnostics, verified desktop shell)`
- Body summarizing: Phase 0 closure per ADR-031; 141-check regression preserved; per-method contract generation in TS/Rust/C# with 43 shared fixtures; authenticated pipe transport with bounded-queue lifecycle and explicit restart; default-deny capability registry; bounded redacted diagnostics; production desktop launch verified by window smoke and WebView2 UI smoke; full `scripts/verify.ps1` exit 0.
- Author/committer: the configured local identity (`Ketan Dholakia <ketanmci@gmail.com>`). No `Signed-off-by` or Co-Authored-By lines.
- `core.autocrlf=true` is the local Git setting; text files enter the index as LF. Only `tests/compatibility/fixtures/MacroVixPhase00.bas` is pinned to LF in `.gitattributes` (SHA-256 evidence pin); no other eol attribute is added.

## Files included — 213 tracked paths, all currently untracked

Recounted at final inspection (adds `docs/INITIAL_COMMIT_PLAN.md` itself; one duplicate smoke screenshot was deleted after hash comparison).

| Area | Count | Contents |
|---|---|---|
| Root | 17 | `.editorconfig`, `.gitattributes`, `.gitignore`, `AGENTS.md`, `Cargo.toml`, `Cargo.lock`, `MacroVixPhase00.exported.bas` (operator-exported Phase 0 artifact, preserved), `README.md`, `REPOSITORY_STRUCTURE.md`, `VALIDATION.md`, `global.json`, `opencode.json`, `package.json`, `pnpm-lock.yaml`, `pnpm-workspace.yaml`, `rust-toolchain.toml`, `tsconfig.base.json` |
| docs/ | 71 | All Phase 0/1 plans, checklists, evidence, specs, ADRs, this plan, and `docs/evidence/desktop-smoke-20261129-151526.png` + `desktop-smoke-20261129-154749.png` (window-smoke evidence; a duplicate capture was deleted after its hash matched a second run's) |
| tools/ | 23 | codegen (`protocol.mjs`, `bridge.mjs`, `studio-icon.mjs`), compatibility runner sources |
| native/ | 22 | `MacroVix.sln`, `Directory.Build.props`, `MacroVix.Protocol` (generated + negotiation), `MacroVix.Bridge.Transport`, `MacroVix.Bridge` (production host), `MacroVix.MockBridge`, `MacroVix.Protocol.Tests` |
| apps/ | 19 | `apps/studio` React workbench + tests, `apps/studio/e2e/desktop-ui.mjs` (WebView2 UI smoke), `apps/studio/src-tauri` (production Tauri crate, capabilities, config, build.rs, icon) |
| contracts/ | 17 | JSON Schema 2020-12 contracts incl. `protocol-version.schema.json`, `bridge-methods.schema.json`, and the Phase 0 method schemas |
| crates/ | 13 | `platform-core` (settings, capability policy/registry, diagnostics), `protocol` (generated + version), `security`, `database`, `ipc-client` |
| tests/ | 10 | Phase 0/1 contract runners, fixtures (`protocol-version.json`, `bridge-methods.json`), compatibility policy test project, runner scripts, pinned `MacroVixPhase00.bas` |
| prompts/ | 9 | phase-00 … phase-08 task prompts |
| packages/ | 7 | `@macrovix/protocol` TS package (generated types, validators, tests) |
| scripts/ | 3 | `doctor.ps1`, `verify.ps1`, `desktop-smoke.ps1` |
| migrations/ | 1 | SQLite migration |
| .github/ | 1 | `workflows/verify-windows.yml` (dispatch-only, pinned SHAs) |

## Excluded by `.gitignore` (verified ignored, not committed)

`target/`, `node_modules/`, `apps/studio/dist/`, `apps/studio/src-tauri/gen/`, `bin/`, `obj/`, `TestResults/`, `playwright-report/`, `test-results/` (added in this session for future Playwright runs), `.vs/`, `*.user`, `*.suo`, `.env*` (except `.env.example`), `/.phase-00-local/`. Ignored build outputs under `tests/compatibility/ReadOnlyProbe.PolicyTests/{bin,obj}` and `native/**/bin|obj` are covered by the same rules.

## Sensitive content review

- Pattern scan (password, api key, secret, private key blocks, bearer tokens) over all 212 tracked-worthy files: only documentation prose, code identifiers, redaction-test fixtures and the official repository URL matched. No credentials, tokens or keys.
- Local filesystem paths (`D:\ketan\github\macrovix`, `C:\Users\Ketan\...`) appear in the Phase 0 evidence log as factual records of where raw evidence lives. They are deliberately retained (previously reviewed Phase 0 evidence), are not credentials, and raw evidence itself stays outside Git.
- No `.env` files exist. `opencode.json` contains only documentation instruction references.
- Lockfiles: `pnpm-lock.yaml` and `Cargo.lock` committed (supply-chain pins; 102+447 packages audited, 0 advisories).
- Binary files in the commit: `docs/evidence/*.png` (2 × ~27 KB screenshots) and `apps/studio/src-tauri/icons/icon.ico` (generated deterministic icon). No executables, DLLs or databases.

## Clean-checkout verification procedure (after the commit is approved and pushed)

1. Clone `https://github.com/ketandholakia/macrovix.git` into a fresh directory (never over the working tree).
2. Run `pwsh -NoProfile -File scripts/doctor.ps1` — requires the pinned toolchain (Node 26.13.1, pnpm 12.23.0, .NET 10.0.404, Rust 1.100.1, Build Tools 17.14.37906.3, SDK 10.0.26100.0).
3. Run `pwsh -NoProfile -File scripts/verify.ps1` — frozen pnpm install with the supply-chain policy, drift checks, frontend lint/typecheck/tests/build, contract fixtures, locked .NET restore/build/fixture, Rust fmt/clippy/tests plus the six cross-process IPC tests, production `tauri build --no-bundle` and both desktop smokes.
4. Compare the passing set and the `git ls-files` listing against this plan; any drift blocks the clean-checkout claim.

## Outstanding authorization

- Approval of this plan → then stage exactly `git add -A` on the reviewed tree, commit, and push to `origin main` (already configured, empty remote). No force push; remote history is empty.
- After cutoff 2026-11-29T15:06:19Z: remove the 13 temporary `minimumReleaseAgeExclude` entries and rerun the frozen install, supply-chain policy and full verify (scheduled automation created; not yet due at plan time).
