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
}

#[derive(Clone, Debug)]
pub struct Grant {
    pub actor: String,
    pub workspace: String,
    pub scope: Scope,
    pub expires_at: SystemTime,
    pub revoked: bool,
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
