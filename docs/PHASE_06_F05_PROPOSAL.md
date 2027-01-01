# F-05 proposal — workspace trust and write access (Gate 7)

Status: **APPROVED 2027-01-01** with all three recommendations, and built ([ADR-063](adr/ADR-063.md)). The text below is as proposed. Part of the [local model follow-up](PHASE_06_FOLLOWUP_LOCAL_MODEL_PLAN.md).

## Where things stand

No command or screen in Studio grants trust or a write grant; only the developer helper `issue_local_grant` does. So this is wider than AI: **creating a project, saving a file and the other workbench changes are refused** until the helper has been run on that database.

## What each permission unlocks

| Permission | On its own | Also needs |
| --- | --- | --- |
| Workspace trust | AI read, search and lookup tools; AI proposals | — |
| Trust + `workbench_write` grant | Create, save, rename, delete and import; AI apply; Git stage and commit (with their own previews) | — |
| Running, building, debugging, connecting | Nothing | Their own grants, which this proposal does **not** issue |

There is one workspace, so trust covers **every project in it**, including ones you import.

## Proposed

Three commands (ACL 58 to 61), main window and known workspace only:

| Command | Does |
| --- | --- |
| `workspace_access_get` | Returns whether the workspace is trusted and when write access ends |
| `workspace_access_grant` | Takes 1 or 8 hours; trusts the workspace and issues one `workbench_write` grant |
| `workspace_access_revoke` | Revokes every grant, of all kinds, and restricts the workspace |

- **A Windows confirmation box, shown by Rust, before granting.** Page script cannot click it, so a script bug or injected content cannot grant itself access. It states what is unlocked and for how long. Revoking needs no confirmation.
- A status line in Studio shows "Restricted" or "Write access until 18:00", with the two actions. It does not depend on the AI panel.
- Trust stays until revoked; write access expires. After expiry, reading and AI tools still work.
- No migration and no new grant kind. No new crate: the box uses `windows-sys`, already a dependency, with one more feature and a small `unsafe` call.

## Decisions for you

1. **Confirmation box in Rust?** Recommended: yes.
2. **Lifetime:** 1 or 8 hours, with 8 as the default? Recommended: yes.
3. **Should revoking also remove grants the helper issued for building and debugging?** Recommended: yes, so trusting again revives nothing.

## Verification

Refusal before granting; grant, save, revoke, refused; expiry; declined confirmation changes nothing; no other grant kind is issued; command and window restrictions; real-window check. The native box itself needs a manual check, since the automated run cannot click it; tests use a stand-in that debug builds alone can select.
