# MacroVix — Corel Bridge Spec

Status: proposed baseline v0.1; native capabilities require qualification.

## Components
InstallationDiscovery, SessionManager, ComDispatcher, ObjectRegistry, CapabilityDetector, TypeLibraryReader, MacroService, DocumentService, EventService and adapters.
## Lifecycle
Discover registry/type libraries without launching; attach or launch only by explicit request. Verify actual version and identity; do not assume ROT exposes every instance. Dedicated STA with message pump, bounded queue, apartment-local COM wrappers and event subscriptions. Marshal only DTOs. Release owned references on dispatcher; avoid forced release of shared wrappers.

For the Phase 0 CorelDRAW 2021 x64 probe, ROT lookup and local-server COM activation use separate explicit commands. Activation can start a new process and requires approval. Compare the registered executable build separately from the application-reported build. Verify that `AppWindow.Handle` belongs to the selected PID and creation time before reading application data. Log the original application version and compare its parsed four-component value to the expected build; allow the observed case-insensitive `Version ` display prefix. On either outcome, report acquired and released owned scopes, cleanup errors, STA shutdown and process snapshots.
## Operations
Document list/create/open, selection inspect, shape rectangle/transform, export, macro discovery/run. Artwork mutation requires current session, document, page and layer handles and permission. At dispatch, check that every handle resolves in the current generation, belongs to the same session and forms a valid document → page → layer hierarchy. Never substitute an active document, page or layer. Disconnect invalidates handles and subscriptions; never terminate CorelDRAW.

### Rectangle geometry
`shape.createRectangle` takes `x`, `y`, `width`, `height` and `unit`. The rectangle is anchored at its bottom-left corner, relative to the targeted page's bottom-left origin; positive X points right and positive Y points up. Internal measurements are millimeters: multiply inches by 25.4 and points by 25.4/72. Reject nonfinite inputs, dimensions at or below zero, and values that cannot be represented or converted without overflow or underflow. JSON Schema checks structure and dimension positivity; the receiver must check finite conversion and runtime handle coherence before dispatch. Translate canonical page coordinates into the documented, verified native coordinate system for the target, including document units and any origin/anchor offsets. If the mapping or target cannot be verified, do not dispatch.

Phase 0 compares all four measured bounds against expected values at an absolute tolerance of 0.01 mm per component. See the [test protocol](PHASE_00_CHECKLIST.md#rectangle-protocol).

On the 23.5 lab build, the original rectangle request was rejected before dispatch when `Layer.Page` did not match the selected page canonically. A same-STA diagnostic later established that even repeated access to the same normal page yields distinct COM page objects. The corrected one-normal-page fixture policy requires a verified owned document, explicit target handles and unique canonical layer membership through the selected page, document page collection, layer page and layer parent collection. The master page must be verified separately and exclude the candidate. Keep native COM identity, logical object ownership and generation-scoped handles distinct: names, positions, dimensions, active state, and collection membership alone do not prove ancestry. The corrected ownership and rectangle mapping passed native mm/in/pt tests in the observed one-page layout. Do not extrapolate to arbitrary shifted anchors or multi-page documents.

The STA message filter retries only classified reads when COM explicitly calls back with `SERVERCALL_RETRYLATER`. No automatic retry is allowed for close, activation, mutation, reference release or unclassified operations. Track close dispatch and response separately from the inventory read and reference/STA shutdown. Use read-only reconciliation after uncertain cleanup and block new disposables if the baseline is unconfirmed. The Welcome Screen recovery confirmed a zero baseline and closure after each case without exercising live retry. See [ADR-028](adr/ADR-028.md).

### Optional native surfaces

The [read-only VBE probe](PHASE_00_ADVANCED_CAPABILITIES.md#gms-and-vbe) verified the VBE root and named project metadata. A mismatch between the VBIDE and GMS paths blocks component and code access. Preserve host policy and keep read-only discovery separate from project lifecycle. `Designer` can instantiate a designer and is excluded from metadata discovery.

App/document event signatures were extracted; delivery is unqualified. Propose generation and sequence tags, bounded DTOs without COM references, resnapshot on gaps, and unsubscribe on the owning STA before releasing references. Treat events as invalidation and observations; do not infer user intent or authorize a replay from payloads. Multipage mutation stays blocked until every target has corroborated uniqueness across normal pages and master projections, with reorders, deletion and closure tested independently. See the [controlled test plan](PHASE_00_EXIT_REVIEW.md#separately-authorized-native-tests).
## Qualification
Test side-by-side installations, modal dialogs, stale handles, units, event reentrancy, shutdown and busy errors.
