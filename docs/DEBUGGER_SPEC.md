# MacroVix — Debugger Spec

Status: proposed baseline v0.1; native capabilities require qualification.

DAP client supports launch/attach, breakpoints, stack, scopes, variables, stepping and evaluation only when adapter advertises support. .NET adapter, debugpy and Node inspector adapters require licensing and integration qualification. VBA tiers: run/log, instrumentation, native VBE delegation, external debugger only if verified. Instrumentation must preserve original sources and disclose semantic changes. Evaluate expressions may mutate state; gate accordingly. Test source maps, disconnect, exception, breakpoint binding and unsupported requests.

The approved initial scope is run, result capture, error reporting, structured execution logs with explicit dispatch and uncertainty, and native VBE debugger handoff where supported. Defer breakpoint synchronization, variable inspection and source instrumentation. External integration requires a verified supported adapter. Installed `VBProject.Mode` is read-only and does not provide debug control or notifications. The [advanced investigation](PHASE_00_ADVANCED_CAPABILITIES.md#forms-and-debugger) established no supported external debug control and did not exercise the native UI.
