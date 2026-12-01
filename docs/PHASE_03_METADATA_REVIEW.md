# Phase 3 — Derived CorelDRAW API metadata (T3-08 review package)

Status: **DRAFT FOR CONTENT REVIEW — NOT ACCEPTED.** No derived metadata is
committed, no proprietary binary or type library is redistributed, and no live
CorelDRAW capability is claimed. Implementation of the metadata store and the
API browser stays gated on the decisions in
[Open review decisions](#open-review-decisions).

This package answers the Phase 3 gate "derived metadata content" from
[PHASE_03_PLAN.md](PHASE_03_PLAN.md#metadata-strategy): provenance, the
qualified build identity, extraction methodology, schema, representative
records, licensing/redistribution, version boundaries and deterministic
generation tests.

## 1. Scope

In scope (T3-08): a version-selected, provenance-tagged, read-only **static**
API metadata store derived from the qualified installation - no COM call, no
live inspection, no VBA execution, no new command and no new permission.

Out of scope: live COM inspection, generated wrappers that invoke COM, the API
browser UI (T3-09), and any behavioural claim about a build that was not
extracted.

## 2. Qualified identity (recorded evidence)

| Item | Recorded value | Source |
|---|---|---|
| Product | CorelDRAW Graphics Suite 2021 x64, build `23.5.0.506` (Extended tier) | Phase 0 inventory and [ADR-031](adr/ADR-031.md) |
| Installation | `C:\Program Files\Corel\CorelDRAW Graphics Suite 2021` | Phase 0 inventory |
| Automation ProgID | `CorelDRAW.Application.23` | Phase 0 registry inventory |
| CLSID | `{6A5C0002-73E0-4955-850D-3E7D59090A50}` | Phase 0 registry inventory |
| `LocalServer32` | `...\Programs64\CorelDRW.exe /Automation` (AMD64, file build 23.5.0.506) | Phase 0 registry inventory |
| Registered type library | `{FBF4300F-D921-11D1-B806-00A0C90646A9}`, file `TypeLibs\CorelDRAW.tlb`, decimal version `23.5`, `SYS_WIN64`, 419 type names | Phase 0 `Get-TypeLibraryEvidence.ps1` |
| Automation type library | file `TypeLibs\VGCoreAuto.tlb`, library name `VGCore`, GUID `95e23c91-bc5a-49f3-8cd1-1fc515597048`, decimal version `23.5`, `SYS_WIN64`, 729 type names | Read-only re-read 2026-12-01 |
| Interop assembly | `Corel.Interop.VGCore.dll` from the installed SDK - **proprietary, never redistributed** | Phase 0 |

The 2026-12-01 re-read used the existing standalone probe
(`tools/compatibility-runner/Get-TypeLibraryEvidence.ps1`): `LoadTypeLibEx`
with `REGKIND_NONE` in a standalone 64-bit process, references released
immediately. Nothing was registered, no CorelDRAW object was created, and the
one already-running CorelDRAW process was untouched (process count and PID
unchanged before/after).

## 3. What the extraction yields (and what it does not)

Read-only per member: interface name, member name, invocation kind
(`INVOKE_FUNC`, `INVOKE_PROPERTYGET`, `INVOKE_PROPERTYPUT`,
`INVOKE_PROPERTYPUTREF`), help documentation string, and the vtable slot.

Measured shape of the qualified library (2026-12-01 re-read, sample of four
automation interfaces):

| Interface | Members |
|---|---|
| `IVGApplication` | 171 |
| `IVGDocument` | 181 |
| `IVGLayer` | 86 |
| `IVGShape` | 239 |

Two findings that shape the design:

1. **Members do not live on the coclasses.** The coclass names (`Application`,
   `Document`, `Layer`, `Shape`) carry zero functions; the callable surface is
   on the dual interfaces (`IVGApplication`, `IVGDocument`, ...). The metadata
   model must therefore map coclass → default interface (via `TYPEATTR`
   implementation types with `IMPLTYPEFLAG_FDEFAULT`) and must not publish an
   empty coclass entry as if it had no API.
2. **`IUnknown` boilerplate is present.** Every interface reports the seven
   standard slots (`QueryInterface`, `AddRef`, `Release`, `GetTypeInfoCount`,
   `GetTypeInfo`, `GetIDsOfNames`, `Invoke`). They are filtered by an explicit
   name list, never by "looks like plumbing".

Not extracted by the current probe, and therefore **not** in this package's
data model yet: parameter names and types, return types, enum values
(`VARDESC`), and dispatch IDs. Extending the probe to read `ELEMDESC` parameter
descriptors is the next extraction step; the schema below only promises the
fields that will be populated deterministically.

## 4. Proposed metadata schema

Canonical JSON, compiled into the binary per qualified version
(`crates/workbench/src/metadata.rs`, T3-08 service layer). All lengths and
counts are bounded; nothing is unbounded by the source library.

```jsonc
{
  "schemaVersion": 1,
  "identity": {
    "productVersion": "23.5.0.506",       // build identity the data was extracted from
    "architecture": "x64",
    "typeLibraries": [                     // one entry per library actually read
      { "fileName": "VGCoreAuto.tlb", "name": "VGCore",
        "guid": "…", "version": "23.5", "sysKind": "SYS_WIN64",
        "typeCount": 729, "contentSha256": "…" }
    ],
    "extraction": {
      "method": "read-only-typelib",       // never "live"
      "probe": "Get-TypeLibraryEvidence.ps1",
      "capturedUtc": "…",
      "documentationIncluded": false       // always false - see §5
    }
  },
  "types": [
    { "name": "…", "kind": "coclass|dispatch-interface|enum|struct|alias",
      "implements": ["…"],                 // default interface first, bounded
      "members": [
        { "name": "…", "invocation": "INVOKE_FUNC",
          "parameterCount": 0, "returnType": "…",
          "parameters": [ { "name": "…", "type": "…", "isOptional": false } ],
          "vtableSlot": 7 }
      ] }
  ]
}
```

Determinism rules (enforced by tests, not by convention):

- total order: types by ordinal name, then kind; members by vtable slot, then
  name; parameter lists by position;
- no timestamps, machine paths, process IDs or locale-dependent text inside the
  hashed content; the capture time lives in `extraction` and is excluded from
  the determinism hash;
- canonical serialization: fixed key order, `\n` newlines, no trailing spaces,
  one trailing newline;
- per-type member cap (512) and per-member parameter cap (32) with an explicit
  `truncated` flag rather than silent loss;
- `documentationIncluded` is hard-coded `false`; help strings are never emitted,
  regardless of what the extractor reads.

## 5. Licensing and redistribution

Facts:

- `CorelDRAW.tlb`, `VGCoreAuto.tlb` and `Corel.Interop.VGCore.dll` are
  proprietary Corel files. They are **not** redistributed by this project in any
  option below.
- Help documentation strings are expressive text owned by Corel; they are
  excluded under every option.
- Member names, kinds, arities and vtable order are arguably factual interface
  information, but that is a legal judgement this project cannot make on the
  operator's behalf.

Three options, with the recommendation:

| Option | What ships | Redistribution | Risk |
|---|---|---|---|
| **A (recommended)** - generate locally | Nothing derived is committed; the extractor runs on the operator's own qualified installation and writes a local dataset | None | None for redistribution; the product ships an empty store plus the extractor, so a machine without a qualified install reports `unsupported` (with provenance) |
| B - ship names/kinds only | A reviewed dataset of names, invocation kinds, arities (no docs, no types) | Derived data committed | Requires a licensing review of the derived-data question before release |
| C - no metadata | API browser and inspector stay `unsupported` | None | No API assistance in the IDE |

Recommendation: **A** now (it closes T3-08 without an unresolved licensing
question), and revisit B only with an explicit licensing decision. Under A the
schema and the deterministic tests below are still implemented and committed -
they contain no Corel content - while the dataset itself stays local.

## 6. Version boundaries

| Situation | Behaviour | Provenance rendered |
|---|---|---|
| Exact match on `productVersion` | Use that dataset | `recorded-evidence · 23.5.0.506` |
| Same `major.minor` family (e.g. `23.5.x`) | Use the nearest qualified dataset | `recorded-evidence · 23.5.0.506 (fallback for 23.5.x)` |
| Different family or unknown build | No dataset; API browser and completion of native members stay unavailable | `unsupported · no qualified metadata` |
| Dataset present but truncated | Use it, report truncation | `recorded-evidence · … (truncated)` |

Fallback never upgrades a claim: a fallback dataset is always labelled, and no
code may present a fallback entry as exact.

## 7. Deterministic generation tests

Planned and required before T3-08 closes (the metadata store is pure data and
policy, so all of these run without CorelDRAW):

1. **Ordering** - shuffled input types/members produce byte-identical output.
2. **Serialization stability** - golden canonical output for a synthetic
   dataset; regeneration is a no-op (`--check` mode, like the protocol codegen).
3. **Schema validation** - unknown fields, out-of-range bounds, missing
   identity and empty type names are refused.
4. **Documentation exclusion** - a fixture whose input carries help text
   produces output with no help text and `documentationIncluded: false`.
5. **Boilerplate filtering** - the seven `IUnknown` slots never appear; a
   user-defined member with a similar name is retained.
6. **Coclass mapping** - a coclass with zero functions resolves to its default
   interface and never yields an empty member list.
7. **Version selection matrix** - each row of §6 is asserted, including that a
   fallback dataset is labelled and that an unknown build yields `unsupported`.
8. **Bounds** - member/parameter caps truncate with the flag set and never
   panic, on adversarial (oversized) synthetic input.
9. **No live claims** - no metadata path yields a capability report entry, a
   COM call or a bridge method; a test asserts the store has no native
   reachability.
10. **Empty store** - with no dataset compiled in, every query returns
    `unsupported` with provenance and the IDE stays functional (Studio operates
    without CorelDRAW).

## 8. Open review decisions

1. **Option A, B or C** in §5 (recommendation: A).
2. Whether the extractor may be re-run against the qualified installation as a
   normal build step (read-only, non-activating) or only on explicit operator
   request.
3. Whether parameter types/return types (the `ELEMDESC`/`VARDESC` extension) are
   in T3-08 scope or deferred to T3-09 (the API browser renders whatever exists,
   so a name/kind-only dataset is already useful).
4. Whether the metadata store is keyed by `productVersion` alone or by
   `(productVersion, typeLibraryGuid)` - the recommendation is both, so a
   patched installation cannot silently mix datasets.

Until these are answered, T3-08 remains **in progress, content not accepted**:
the review package and the deterministic-test design are complete, the dataset
is not.
