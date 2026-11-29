# MacroVix — Ipc Protocol

Status: proposed baseline v0.1; native capabilities require qualification.

## Transport
Current-user ACL named pipes, reject remote clients, per-launch secret via protected inherited channel, handshake with protocol major/minor and session nonce. Four-byte little-endian length followed by UTF-8 JSON; max 8 MiB; reject malformed frames. Never log secrets. JSON-RPC request IDs correlate responses; notifications have no ID.

Phase 1 authenticates before JSON-RPC dispatch using the framed, role-separated challenge in [ADR-032](adr/ADR-032.md). The current mock accepts correlated requests for health and the read-only discovery/session/diagnostic surface listed in its implementation; other methods return method-not-found. The planned method list below does not grant any native capability.
## Methods
system.handshake/health; corel.discover/connect/disconnect/capabilities; document.list/create; selection.get; shape.createRectangle; object.inspect/release; macro.list/execute; execution.cancel/status; metadata.search; events.subscribe/unsubscribe.
## Semantics
Major mismatch fails closed; additive minor changes are negotiated. This JSON-RPC profile uses nonempty string request IDs and object parameters. Omit the ID only for notifications; mutations require an ID. Error IDs may be null only if the request ID could not be established before dispatch. Validate method-specific params before dispatch. Bound queues and deadlines; sequence events per session generation. Reconnect by resyncing and drop stale-generation events.

Success wraps the method value as `result: {outcome: "SUCCEEDED", value: ...}`. Errors include `code`, `message` and `data: {correlationId, retryable, outcome}`:

| Outcome | Meaning |
|---|---|
| `NOT_DISPATCHED` | The operation did not enter the native call; examples include validation, denial and stale targets. |
| `SUCCEEDED` | The operation completed with the reported result. |
| `FAILED` | A terminal failure was confirmed. This does not imply rollback or absence of side effects. |
| `UNKNOWN` | Dispatch occurred or cannot be ruled out and the terminal outcome cannot be established. |

Only `NOT_DISPATCHED` may carry `retryable: true`. Never automatically retry an uncertain mutation. Reconcile against actual artwork before authorizing a new attempt. Cancellation is cooperative; no claim of stopping native work without evidence. When querying execution status, the RPC outcome describes the query itself; runtime lifecycle status is a separate field in the method value.

See `contracts/rpc.schema.json` for the envelope and rectangle method binding. `artwork-target.schema.json` requires a session and typed document, page and layer handles. The dispatcher enforces session/generation equality, parentage and authorization; schemas cannot prove object identity or permission.
