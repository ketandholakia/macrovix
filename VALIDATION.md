# Bundle validation

25 specification files under docs plus root AGENTS.md; 24 ADRs; 13 JSON schemas checked against Draft 2020-12 metaschema; 9 phase prompts. No application code or native tests executed. Schema validation is structural only.

These counts describe the original bundle. See [Phase 0 evidence](docs/PHASE_00_EVIDENCE.md) for current checks. Run `pwsh -NoProfile -File tests/contract/Test-Phase00Contracts.ps1` for the Phase 0 fixtures.
