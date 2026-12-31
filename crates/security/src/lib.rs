pub mod secrets;

use macrovix_platform_core::WorkspaceTrust;
use std::{
    io,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    ConnectReadOnly,
    /// Local workbench filesystem/persistence mutations for the Studio's own
    /// registered workspace (project create, document save/rename/delete,
    /// session, layout and recovery writes). Issued only by operator action.
    WorkbenchWrite,
    /// Stage A mock execution scope (offline/simulated only; zero native or
    /// external worker reachability).
    ExecuteMock,
    /// Stage B restricted external runtime scope (reviewed synthetic .NET and
    /// Node.js workers only; never arbitrary user scripts or native CorelDRAW).
    ExecuteRuntime,
    /// Stage F1 controlled C# workspace compilation scope.
    BuildWorkspace,
    /// Stage F2 external DAP debugger scope (inactive until Stage F2 approval).
    DebugExternal,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::ConnectReadOnly => "connect_read_only",
            Scope::WorkbenchWrite => "workbench_write",
            Scope::ExecuteMock => "execute_mock",
            Scope::ExecuteRuntime => "execute_runtime",
            Scope::BuildWorkspace => "build_workspace",
            Scope::DebugExternal => "debug_external",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Grant {
    pub actor: String,
    pub workspace: String,
    pub scope: Scope,
    pub expires_at: SystemTime,
    pub revoked: bool,
}

/// Bridge operations the gate can authorize. Every operation without an explicit
/// rule in [`evaluate`] is denied by construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeOperation {
    Health,
    Discover,
    ConnectMock,
    ConnectNative,
    Disconnect,
    Capabilities,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
}

impl Decision {
    pub fn is_allowed(self) -> bool {
        self == Decision::Allowed
    }

    pub fn reason(self) -> &'static str {
        match self {
            Decision::Allowed => "allowed",
            Decision::Denied => "denied by workspace trust policy",
        }
    }
}

/// Authoritative workspace-trust policy, evaluated at the Rust boundary before any
/// transport dispatch. Nothing is cached: callers must re-evaluate per operation so a
/// trust change, revocation or expiry takes effect on the next request.
///
/// - Unknown workspace identity denies everything (no session can exist for it).
/// - Health, discovery and disconnect are read-only or fail-safe and run in any
///   known workspace, restricted or trusted.
/// - The simulated mock connect runs in any known workspace: it never reaches native
///   code and its provenance is always simulated.
/// - Native connect requires a trusted workspace plus a live, unexpired,
///   unrevoked `ConnectReadOnly` grant for this actor and workspace.
/// - Capability reads stay session-bound; no native capability data can exist
///   without a gated native connect.
pub fn evaluate(
    operation: BridgeOperation,
    known_workspace: bool,
    trust: WorkspaceTrust,
    grant: Option<&Grant>,
    actor: &str,
    workspace: &str,
    now: SystemTime,
) -> Decision {
    if !known_workspace {
        return Decision::Denied;
    }
    match operation {
        BridgeOperation::Health
        | BridgeOperation::Discover
        | BridgeOperation::Disconnect
        | BridgeOperation::ConnectMock
        | BridgeOperation::Capabilities => Decision::Allowed,
        BridgeOperation::ConnectNative => {
            if allows(trust, grant, actor, workspace, Scope::ConnectReadOnly, now) {
                Decision::Allowed
            } else {
                Decision::Denied
            }
        }
    }
}

pub fn allows(
    trust: WorkspaceTrust,
    grant: Option<&Grant>,
    actor: &str,
    workspace: &str,
    scope: Scope,
    now: SystemTime,
) -> bool {
    trust == WorkspaceTrust::Trusted
        && !actor.is_empty()
        && !workspace.is_empty()
        && grant.is_some_and(|grant| {
            !grant.revoked
                && grant.actor == actor
                && grant.workspace == workspace
                && grant.scope == scope
                && now < grant.expires_at
        })
}

/// Resolve a read target, refusing reparse points and any crossing of the selected workspace.
/// Mutations also need handle-based revalidation; this is not a durable authorization.
pub fn contained_existing_path(workspace: &Path, relative: &Path) -> io::Result<PathBuf> {
    const REPARSE_POINT: u32 = 0x400;
    if !workspace.is_absolute()
        || !matches!(workspace.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_)))
        || relative.as_os_str().is_empty()
        || !relative.components().all(|part| {
            matches!(part, Component::Normal(name)
            if !name.to_string_lossy().contains(':'))
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "invalid workspace path",
        ));
    }
    let root = workspace.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "workspace must be a directory",
        ));
    }
    let candidate = workspace.join(relative);
    for path in candidate.ancestors().filter(|path| path.has_root()) {
        if std::fs::symlink_metadata(path)?.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "reparse point in workspace path",
            ));
        }
    }
    let real = candidate.canonicalize()?;
    if !real.starts_with(root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path escapes workspace",
        ));
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn grant(expires_in: i64, revoked: bool) -> Grant {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        Grant {
            actor: "studio-broker".into(),
            workspace: "studio-local".into(),
            scope: Scope::ConnectReadOnly,
            expires_at: now + Duration::from_secs(expires_in.max(0) as u64),
            revoked,
        }
    }

    #[test]
    fn grant_fails_closed_on_scope_context_or_lifetime_mismatch() {
        let now = SystemTime::UNIX_EPOCH;
        let grant = Grant {
            actor: "operator".into(),
            workspace: "workspace-a".into(),
            scope: Scope::ConnectReadOnly,
            expires_at: now + Duration::from_secs(30),
            revoked: false,
        };
        let check = |trust, grant, actor, workspace, at| {
            allows(trust, grant, actor, workspace, Scope::ConnectReadOnly, at)
        };
        let trusted = WorkspaceTrust::Trusted;
        assert!(check(trusted, Some(&grant), "operator", "workspace-a", now));
        assert!(!check(trusted, None, "operator", "workspace-a", now));
        assert!(!check(
            WorkspaceTrust::Restricted,
            Some(&grant),
            "operator",
            "workspace-a",
            now
        ));
        assert!(!check(trusted, Some(&grant), "other", "workspace-a", now));
        assert!(!check(
            trusted,
            Some(&grant),
            "operator",
            "workspace-b",
            now
        ));
        assert!(!check(
            trusted,
            Some(&grant),
            "operator",
            "workspace-a",
            grant.expires_at
        ));
        let revoked = Grant {
            revoked: true,
            ..grant.clone()
        };
        assert!(!check(
            trusted,
            Some(&revoked),
            "operator",
            "workspace-a",
            now
        ));
    }

    #[test]
    fn trust_policy_matrix_denies_untrusted_native_and_unknown_workspaces() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let cases = [
            (
                true,
                WorkspaceTrust::Restricted,
                None,
                BridgeOperation::Health,
                true,
            ),
            (
                true,
                WorkspaceTrust::Restricted,
                None,
                BridgeOperation::Discover,
                true,
            ),
            (
                true,
                WorkspaceTrust::Restricted,
                None,
                BridgeOperation::ConnectMock,
                true,
            ),
            (
                true,
                WorkspaceTrust::Restricted,
                None,
                BridgeOperation::Disconnect,
                true,
            ),
            (
                true,
                WorkspaceTrust::Restricted,
                None,
                BridgeOperation::Capabilities,
                true,
            ),
            (
                true,
                WorkspaceTrust::Restricted,
                None,
                BridgeOperation::ConnectNative,
                false,
            ),
            (
                true,
                WorkspaceTrust::Trusted,
                Some(grant(30, false)),
                BridgeOperation::ConnectNative,
                true,
            ),
            (
                true,
                WorkspaceTrust::Restricted,
                Some(grant(30, false)),
                BridgeOperation::ConnectNative,
                false,
            ),
            (
                true,
                WorkspaceTrust::Trusted,
                Some(grant(-1, false)),
                BridgeOperation::ConnectNative,
                false,
            ),
            (
                true,
                WorkspaceTrust::Trusted,
                Some(grant(30, true)),
                BridgeOperation::ConnectNative,
                false,
            ),
            (
                true,
                WorkspaceTrust::Trusted,
                None,
                BridgeOperation::ConnectNative,
                false,
            ),
            (
                false,
                WorkspaceTrust::Trusted,
                Some(grant(30, false)),
                BridgeOperation::ConnectMock,
                false,
            ),
            (
                false,
                WorkspaceTrust::Trusted,
                Some(grant(30, false)),
                BridgeOperation::Health,
                false,
            ),
            (
                false,
                WorkspaceTrust::Trusted,
                Some(grant(30, false)),
                BridgeOperation::Disconnect,
                false,
            ),
        ];
        for (index, (known, trust, grant, operation, allowed)) in cases.iter().enumerate() {
            let decision = evaluate(
                *operation,
                *known,
                *trust,
                grant.as_ref(),
                "studio-broker",
                "studio-local",
                now,
            );
            assert_eq!(
                decision.is_allowed(),
                *allowed,
                "case {index}: {operation:?} known={known} trust={trust:?}"
            );
        }
        // Wrong actor or workspace never authorizes a native connect.
        let live = grant(30, false);
        assert!(
            !evaluate(
                BridgeOperation::ConnectNative,
                true,
                WorkspaceTrust::Trusted,
                Some(&live),
                "someone-else",
                "studio-local",
                now
            )
            .is_allowed()
        );
        assert!(
            !evaluate(
                BridgeOperation::ConnectNative,
                true,
                WorkspaceTrust::Trusted,
                Some(&live),
                "studio-broker",
                "other-workspace",
                now
            )
            .is_allowed()
        );
    }

    #[test]
    fn trust_changes_take_effect_between_evaluations() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let live = grant(30, false);
        // The gate re-reads trust per call, so a restriction applied after one allowed
        // native connect denies the next one with the same grant.
        assert!(
            evaluate(
                BridgeOperation::ConnectNative,
                true,
                WorkspaceTrust::Trusted,
                Some(&live),
                "studio-broker",
                "studio-local",
                now
            )
            .is_allowed()
        );
        assert!(
            !evaluate(
                BridgeOperation::ConnectNative,
                true,
                WorkspaceTrust::Restricted,
                Some(&live),
                "studio-broker",
                "studio-local",
                now
            )
            .is_allowed()
        );
        // A stale (expired) decision must not be reused: evaluation at a later time denies.
        let later = now + Duration::from_secs(31);
        assert!(
            !evaluate(
                BridgeOperation::ConnectNative,
                true,
                WorkspaceTrust::Trusted,
                Some(&live),
                "studio-broker",
                "studio-local",
                later
            )
            .is_allowed()
        );
    }

    #[test]
    fn path_policy_refuses_parent_traversal_absolute_paths_and_alternate_streams() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(
            contained_existing_path(workspace, Path::new("Cargo.toml"))
                .unwrap()
                .is_file()
        );
        for path in ["../Cargo.toml", r"C:\Windows", "Cargo.toml:stream"] {
            assert_eq!(
                contained_existing_path(workspace, Path::new(path))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
        }
    }
}
