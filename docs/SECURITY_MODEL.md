# MacroVix — Security Model

Status: proposed baseline v0.1; native capabilities require qualification.

## Trust boundaries
WebView, Rust broker, native bridge, workers, packages, extensions and external AI. Restricted workspaces permit editing/static analysis only. Grants bind subject, workspace, scope and expiry; default deny. Native VBA and unrestricted scripts cannot be sandboxed by broker permissions.
## Threats and controls
IPC impersonation: ACL and secret; injection: CSP and typed commands; path escape: canonical containment and reparse checks; malicious archives: limits and signatures; prompt injection: tool policy; secrets: DPAPI/Credential Manager; destructive artwork: target confirmation and backups; supply chain: lockfiles, SBOM, signing. No arbitrary shell or COM exposure to WebView. Audit approvals and outcomes without secrets. Security review and critical finding closure required before release.

On the native STA, retries are allowed only for explicitly scoped read-only calls and an actual `SERVERCALL_RETRYLATER` callback. A final busy HRESULT alone is not permission to replay. After an unresolved mutation or close, stop further mutations and reconcile by inspection. A durable lifecycle record supports recovery but does not restore expired COM ownership; an ambiguous document must be reconciled by the operator. Do not suppress global warnings or change security configuration to bypass the gate.

Workbench filesystem mutations follow the same fail-closed discipline at the file layer: pinned root/ancestor/target identities with restrictive sharing, handle-relative commits, revision verification before every write, and explicit operator recovery for interrupted replacements. Authorized commands are dual-gated (capability allowlist plus a Rust-side trust-and-grant evaluation per call); see [ADR-035](adr/ADR-035.md). The operator grants trust and write access from Studio behind a Windows confirmation box that page script cannot answer; see [ADR-063](adr/ADR-063.md).
