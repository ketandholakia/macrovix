# Target repository
```text
macrovix/
  AGENTS.md
  apps/{studio,companion,cli,hub,documentation}/
  packages/{ui,workbench,editor,project-system,form-designer,workflow-designer,api-explorer,corel-sdk,extension-sdk,protocol}/
  crates/{platform-core,ipc-client,bridge-manager,execution-manager,security,database,workflow-engine,package-manager,ai-gateway}/
  native/MacroVix.sln
  native/src/{MacroVix.Bridge,MacroVix.Interop,MacroVix.Execution,MacroVix.Companion}/
  language-servers/{vba,dotnet}/
  runtimes/{vba,dotnet,python,javascript,workflow}/
  contracts/
  resources/{templates,metadata,snippets}/
  migrations/
  tests/{contract,integration,e2e,compatibility,security,mock-corel}/
  tools/{codegen,metadata-extractor,compatibility-runner}/
  scripts/{bootstrap,doctor,dev,build,test,verify,release}.ps1
  docs/adr/
  prompts/
  .github/workflows/
```
Create directories only when needed; this bundle is specifications, not application scaffolding.
