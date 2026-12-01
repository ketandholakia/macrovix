# T3-11 read-only Git status/diff permission proposal

Status: **APPROVED AND ACTIVATED for exactly the read-only scope below.** The
production allowlist contains only `git_status` and `git_diff` as the T3-11
increment. T3-12 stage/commit remains a separate unapproved, unimplemented
scope; no mutation command is registered or granted.

## Proposed incremental scope

| Field | Proposal |
|---|---|
| Commands | `git_status` and `git_diff` only |
| Permissions | `allow-git-status` and `allow-git-diff` only |
| Window | `main` only |
| ACL | Exact 25-entry ACL extended by exactly these two to 27. A Rust regression pins the full allowlist and confirms no stage/commit/history command. |
| Runtime strategy | Fixed argument vectors to one verified absolute Git executable; no shell, caller-provided arguments, or new Cargo dependency. Production supports only the exact qualified Git for Windows build `2.56.1.windows.1`; all other installations and versions fail closed. No wider compatibility range is claimed. |
| Executable trust | Production does not consult PATH or accept a frontend executable path. It pins `C:\Program Files\Git\ucrt64\bin\git.exe`, canonicalizes it, rejects reparse components, enforces a bounded regular-file size, verifies SHA-256 `9BF8EE81D79F38A11EAF7799499A634C46A718E009A4A9B2B20B115804643302`, then invokes it and checks the exact version string. Authenticode was separately observed valid for the executable and launcher, signer `CN=Johannes Schindelin, O=Johannes Schindelin, L=Bruehl, C=DE`. The production implementation relies on the pinned file hash rather than making a runtime publisher assertion. No auto-update/downgrade policy is claimed; replacement changes the hash and fails closed. |
| Child-process environment | Every child uses `env_clear()` and a small fixed allowlist (`PATH`, `GIT_EXEC_PATH`, Windows system variables, no optional locks, no system/global config, no prompts, and no system attributes). Git control/config variables, tracing variables, pager/editor variables and caller environment are not inherited. Per-call config disables pager, fsmonitor, optional index locks, external diff and textconv; stdout is bounded, stderr/stdin are null, and the child has a five-second limit. |
| Repository scope and indirection | Rust derives the registered project root and requires it under the canonical app-local projects root. The service canonicalizes the Git root, requires project containment, uses the project root as cwd and `.` as the fixed pathspec, and returns only workspace-relative paths. It refuses `.git` redirection files, reparse/symlink components, linked-worktree `commondir`, and object alternates. It also refuses any local/included `filter.*` config before status/diff to prevent clean-filter execution. |
| Status | Bounded porcelain-v1 `-z` status, including untracked files and staged/worktree status characters; reject malformed, non-UTF-8, traversal and out-of-scope records. |
| Diff | Separate staged and unstaged diffs, fixed unified context, `--no-ext-diff`, `--no-textconv`, no color, and strict process/output caps. No file contents outside the project root are returned. |
| Read-only controls | Rust rechecks registered workspace authorization and project registration on each call. The UI exposes refresh, status and separate diffs only. Synthetic tests verify filter refusal before helper execution, no execution of configured fsmonitor/diff/textconv/credential/signing/hook sentinels, and unchanged source/index/config/ref bytes. The production real-window test verifies source/index/ref preservation. |
| Frontend | Tauri receives only typed bounded results. The UI may show status badges and diffs; it cannot choose an executable, flags, repository path, or pathspec. No stage/commit/push action is included. |
| Negative tests | Deny unknown/unregistered projects and non-repositories; verify nested workspace containment, malformed paths and oversized output; test supported/unsupported Git versions and executable replacement; hostile inherited environment and local/system/global config; linked worktrees and Git indirection; prove index/config/source bytes unchanged and sentinel pager/fsmonitor/diff helpers never execute. |

## Exact proposed permission diff

The approved and activated diff:

```diff
--- a/apps/studio/src-tauri/build.rs
+++ b/apps/studio/src-tauri/build.rs
@@ allowed command names
+            "git_status",
+            "git_diff",

--- a/apps/studio/src-tauri/src/main.rs
+++ b/apps/studio/src-tauri/src/main.rs
@@ invoke handler
+            git_commands::git_status,
+            git_commands::git_diff,
@@ exact ACL list and parity tests
+                "allow-git-status",
+                "allow-git-diff",
+            "git_status",
+            "git_diff",

--- a/apps/studio/src-tauri/capabilities/main.json
+++ b/apps/studio/src-tauri/capabilities/main.json
@@ main-window permissions
+    "allow-git-status",
+    "allow-git-diff"

--- a/apps/studio/src-tauri/permissions/autogenerated/git_status.toml
+++ b/apps/studio/src-tauri/permissions/autogenerated/git_status.toml
+[[permission]]
+identifier = "allow-git-status"
+description = "Enables read-only Git status for the registered project."
+commands.allow = ["git_status"]
+[[permission]]
+identifier = "deny-git-status"
+description = "Denies read-only Git status."
+commands.deny = ["git_status"]

--- a/apps/studio/src-tauri/permissions/autogenerated/git_diff.toml
+++ b/apps/studio/src-tauri/permissions/autogenerated/git_diff.toml
+[[permission]]
+identifier = "allow-git-diff"
+description = "Enables bounded read-only Git diffs for the registered project."
+commands.allow = ["git_diff"]
+[[permission]]
+identifier = "deny-git-diff"
+description = "Denies read-only Git diffs."
+commands.deny = ["git_diff"]
```

No filesystem scope, dependency, schema migration, shell permission, CSP
exception, history command or Git mutation is included. The SHA-256 pin is
specific to the qualified host build and must be deliberately requalified when
Git is updated.
