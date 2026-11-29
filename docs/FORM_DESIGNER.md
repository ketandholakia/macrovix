# MacroVix — Form Designer

Status: proposed baseline v0.1; native capabilities require qualification.

Canonical JSON form IR with stable control IDs, bounds in logical pixels, properties, event bindings and children. Toolbox, selection, resize, alignment, undo/redo, property inspector, tab order and preview. Modern WebView runtime renders allowlisted controls; event handlers call brokered actions, not arbitrary HTML/JS. Native UserForm export is a separate target requiring qualification; preserve .frm/.frx originals. Validate unique IDs, bounds, event targets and control types. Test round-trip, DPI, keyboard access and malformed input.

The approved initial form platform is the modern WebView designer and Form IR. Preserve `.frm`/`.frx` pairs and code, event and control dependencies for future native interoperability. Automatic compatibility is unverified. Native designer integration and native modal/modeless behavior require exact-build tests. VBIDE/MSForms metadata exists, but the lab's VBE identity gate stopped before components. [`Designer` can instantiate a native designer](PHASE_00_ADVANCED_CAPABILITIES.md#forms-and-debugger), so it is excluded from discovery.
