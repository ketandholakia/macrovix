# MacroVix — Package Format

Status: proposed baseline v0.1; native capabilities require qualification.

 Contracts, bounds and the signed bytes are set in [ADR-064](adr/ADR-064.md). The accepted archive layout and its limits are in [ADR-065](adr/ADR-065.md). Signing and trusted publishers are in [ADR-066](adr/ADR-066.md). Installing, upgrading and removing are in [ADR-067](adr/ADR-067.md). The command line is in [ADR-068](adr/ADR-068.md).

 .mvxpkg is a ZIP with manifest.json, content/, checksums.json and signature.json. Manifest declares ID, SemVer, kind, engine range, dependencies and permissions. Sign canonical manifest plus file digest list; trust keys separately. Reject traversal, absolute paths, reparse points, duplicate normalized paths, oversized entries and zip bombs. Stage install, verify digest/signature, resolve dependencies, request grants, atomically activate; rollback on failure. No arbitrary install scripts. Lockfile records exact version and digest. Registry optional; offline install supported.
