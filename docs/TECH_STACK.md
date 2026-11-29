# MacroVix — Tech Stack

Status: proposed baseline v0.1; native capabilities require qualification.

| Layer | Choice |
|---|---|
| Desktop | Tauri 2, WebView2 |
| UI | React, strict TypeScript, Vite, Tailwind, Dockview, Monaco, Zustand, TanStack Query |
| Visual graphs | React Flow |
| Services | Rust, Tokio, SQLx, SQLite, tracing |
| Native | C#, supported .NET LTS, COM STA |
| Protocol | JSON-RPC 2.0, named pipes, JSON Schema 2020-12, LSP, DAP |
| Tooling | pnpm, Cargo, .NET solution, Vitest, Playwright, xUnit, GitHub Actions |
Pin exact versions after feasibility; commit lockfiles and toolchain manifests. Evaluate redistribution, licensing, security and runtime prerequisites. Do not assume WebView2 or .NET is present.
