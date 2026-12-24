# F1 packaged release qualification

Rewritten on 2026-12-24 from the F1 acceptance scripts, replacing the F1-R6
handover scripts that were only kept in a Temp directory.
Both acceptance scripts passed against the 19 Dec release package on 2026-12-24
(section 12 of the F1-R6 report).

| Script | What it does | Expected last line |
| --- | --- | --- |
| `release-acceptance.mjs` | 21 build checks and 16 crash/restart checks | `PASS packaged release acceptance (37 checks).` |
| `negative-watchdog.mjs` | Missing and tampered watchdog, on disposable copies | `PASS packaged watchdog negative qualification (17 checks).` |
| `monitor.mjs` | Read-only record of running images and durable rows | writes `monitor_summary.json` |

## Requirements

- Windows, Node 26, PowerShell 7, WebView2, the .NET SDK the product uses.
- `pnpm install --frozen-lockfile` done in this checkout (for Playwright).
- `cargo build --locked -p macrovix-workbench --example issue_local_grant`
- Every Studio window closed.

A release build always uses `%LOCALAPPDATA%\com.macrovix.studio`. Back that
directory up first and restore it afterwards. The scripts revoke the
`workbench_write`, `execute_runtime` and `build_workspace` grants when they
finish, including grants that existed before.

The operator commands are in section 10 of
[the F1-R6 report](../../docs/PHASE_05_F1R6_QUALIFICATION.md), with `$tools`
set to this directory.
