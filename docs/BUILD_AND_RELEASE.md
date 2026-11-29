# MacroVix — Build And Release

Status: proposed baseline v0.1; native capabilities require qualification.

PowerShell scripts: bootstrap, doctor, dev, build, test, verify, release. Pin Node/pnpm, Rust and .NET; doctor checks WebView2, SDKs and optional CorelDRAW. CI runs formatting, lint, typecheck, Rust clippy/test, .NET build/test, schema validation, E2E, security scans. Licensed native tests on interactive self-hosted Windows runners; never expose signing secrets to untrusted PRs. Release signed installer, updater signature, checksums, SBOM, notes and compatibility report. Stable/beta/nightly channels. Test upgrade, repair, uninstall and rollback; preserve user projects. No release until quality gate passes.
