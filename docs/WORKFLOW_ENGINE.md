# MacroVix — Workflow Engine

Status: proposed baseline v0.1; native capabilities require qualification.

Typed graph with node IDs, node types, configuration and directed edges. Validate unique IDs, port types, references and cycles; loops only through explicit bounded loop nodes. Interpreter is canonical; code export optional. Nodes: trigger, document, selection, shape, export, condition, loop, subworkflow and script. Execution uses permission gateway, explicit session/document, bounded steps and cancellation. Record per-node input/output summaries with redaction. No automatic retry of uncertain mutations. Test invalid graph, loop limits, cancellation and deterministic mock traces.
