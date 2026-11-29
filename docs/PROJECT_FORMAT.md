# MacroVix — Project Format

Status: proposed baseline v0.1; native capabilities require qualification.

Source-first workspace: macrovix.json, macrovix.lock.json, src/, forms/, workflows/, assets/, tests/, docs/, dist/. Manifest declares runtime, entry points, versions, capabilities and requested permissions; grants are separate. Validate paths within workspace including reparse points. Preserve VBA encoding, line endings, attributes and .frx companions. Atomic save with conflict detection. GMS is a deployment artifact: preserve original, use verified native import/export, never bypass protection or rewrite unknown binary structures. Build must fail clearly if native assembly unavailable. Lockfile pins dependency versions and hashes.
