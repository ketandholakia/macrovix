# MacroVix — Ai Agent Spec

Status: proposed baseline v0.1; native capabilities require qualification.

Provider adapters for cloud and local endpoints; detect streaming, tool calls and structured output. Modes ask, plan, edit, agent, debug and review. Context engine selects project files, diagnostics, Git diff and version-specific API metadata. Treat retrieved content as untrusted data. Show outbound context and require consent before sending sensitive files. Tools: read/search, propose patch, API lookup, validate/build/test, inspect selection, run macro and terminal. Backend authorizes each tool; destructive or native execution requires explicit approval. Review diff before apply; never invent API members or bypass macro security. Store credentials in vault; AI optional offline.
