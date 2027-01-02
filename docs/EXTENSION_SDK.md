# MacroVix — Extension Sdk

Status: proposed baseline v0.1; native capabilities require qualification.

Phase 7 extensions are declarative only: templates, snippets, themes and workflows, with no entry point ([ADR-064](adr/ADR-064.md)). The rest is the later direction.

Versioned contributions: commands, views, languages, runtimes, debug adapters, form controls, workflow nodes, AI tools, themes and templates. Manifest declares engine compatibility and permissions. Activation on explicit event; deactivate with cleanup. Host outside IDE; process isolation is not sandboxing. Untrusted extensions require enforceable restricted runtime/OS policy; otherwise trusted-only. Broker all privileged operations. Quarantine crash loops; revoke grants on uninstall. Test incompatible versions, denied permissions and host failure.
