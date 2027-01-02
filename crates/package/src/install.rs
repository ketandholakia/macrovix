//! Installs verified packages into one folder and records them in the database
//! (ADR-067). Nothing from a package is ever run. A crash leaves the old state
//! or the new one; files that no row names are removed at the next change.

use crate::archive::Package;
use crate::canonical::canonical_manifest;
use crate::range::{precedence, satisfies};
use crate::rules::{parse_extension, parse_manifest};
use crate::signing::{encode_hex, verify_package};
use crate::{PackageError, Publisher, TrustStore};
use macrovix_database::Store;
use macrovix_database::packages::PackageVersionRow;
use macrovix_protocol::package::{
    LockedPackage, PackageKind, PackageLockfile, PackageManifest, PackagePermission,
};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const EXTENSION_MANIFEST: &str = "content/extension.json";
const STAGING: &str = "staging";

/// What installing an archive would do. Nothing has been written.
#[derive(Debug)]
pub struct InstallPlan {
    pub id: String,
    pub version: String,
    pub kind: PackageKind,
    pub sha256: String,
    pub publisher: Publisher,
    /// The version this one would replace.
    pub replaces: Option<String>,
    /// Set when the replaced version was signed with another key.
    pub previous_publisher_key: Option<String>,
    /// Everything the package asks for, and what is new since the replaced one.
    pub permissions: Vec<PackagePermission>,
    pub new_permissions: Vec<PackagePermission>,
}

/// The operator's decisions about one plan. Nothing is granted by default.
#[derive(Debug, Default)]
pub struct Approval {
    pub permissions: Vec<PackagePermission>,
    /// The new publisher's key, if the operator agreed to a change.
    pub publisher_key: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Installed {
    pub id: String,
    pub version: String,
    pub enabled: bool,
    pub publisher_key: String,
    pub previous_version: Option<String>,
    pub permissions: Vec<PackagePermission>,
    /// Its archive or a content file is missing or differs.
    pub damaged: bool,
}

pub struct Repository<'a> {
    store: &'a Store,
    root: PathBuf,
    trust: PathBuf,
    engine: String,
}

fn storage<E>(_: E) -> PackageError {
    PackageError::StorageUnavailable
}

fn manifest_of(row: &PackageVersionRow) -> Result<PackageManifest, PackageError> {
    parse_manifest(row.manifest.as_bytes()).map_err(storage)
}

fn active<'r>(rows: &'r [PackageVersionRow], id: &str) -> Option<&'r PackageVersionRow> {
    rows.iter().find(|row| row.active && row.package_id == id)
}

/// Whether the active set still holds together with `manifest` in it: its
/// engine and dependencies are met, dependents accept it, and there is no cycle.
fn resolve(
    manifest: &PackageManifest,
    rows: &[PackageVersionRow],
    engine: &str,
) -> Result<(), PackageError> {
    if !satisfies(engine, &manifest.engine) {
        return Err(PackageError::EngineMismatch);
    }
    let mut installed = HashMap::new();
    for row in rows.iter().filter(|row| row.active) {
        installed.insert(row.package_id.clone(), manifest_of(row)?);
    }
    installed.insert(manifest.id.clone(), manifest.clone());
    for dependency in &manifest.dependencies {
        let met = installed
            .get(&dependency.id)
            .is_some_and(|found| satisfies(&found.version, &dependency.range));
        if !met {
            return Err(PackageError::MissingDependency);
        }
    }
    let breaks = installed.values().any(|other| {
        other.dependencies.iter().any(|dependency| {
            dependency.id == manifest.id && !satisfies(&manifest.version, &dependency.range)
        })
    });
    if breaks {
        return Err(PackageError::RequiredByOthers);
    }
    // Only an upgrade can close a loop, and the loop would pass through it.
    let mut pending: Vec<&str> = vec![&manifest.id];
    let mut seen = HashSet::new();
    while let Some(id) = pending.pop() {
        for dependency in installed.get(id).into_iter().flat_map(|m| &m.dependencies) {
            if dependency.id == manifest.id {
                return Err(PackageError::DependencyCycle);
            }
            if seen.insert(dependency.id.as_str()) {
                pending.push(&dependency.id);
            }
        }
    }
    Ok(())
}

/// An extension's own manifest must describe the package that carries it.
fn check_extension(package: &Package, engine: &str) -> Result<(), PackageError> {
    if package.manifest.kind != PackageKind::Extension {
        return Ok(());
    }
    let files: HashMap<&str, &[u8]> = package
        .files
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_slice()))
        .collect();
    let document = files
        .get(EXTENSION_MANIFEST)
        .ok_or(PackageError::ExtensionMismatch)?;
    let extension = parse_extension(document)?;
    let contributes = &extension.contributes;
    let listed = [
        &contributes.templates,
        &contributes.snippets,
        &contributes.themes,
        &contributes.workflows,
    ]
    .into_iter()
    .flatten()
    .all(|contribution| files.contains_key(contribution.path.as_str()));
    let agrees = extension.id == package.manifest.id
        && extension.version == package.manifest.version
        && extension
            .permissions
            .iter()
            .all(|permission| package.manifest.permissions.contains(permission));
    if !listed || !agrees {
        return Err(PackageError::ExtensionMismatch);
    }
    if !satisfies(engine, &extension.engines.macrovix) {
        return Err(PackageError::EngineMismatch);
    }
    Ok(())
}

fn permissions_of(row: &PackageVersionRow) -> Result<Vec<PackagePermission>, PackageError> {
    serde_json::from_str(&row.granted_permissions).map_err(storage)
}

fn kind_name(kind: PackageKind) -> Result<String, PackageError> {
    match serde_json::to_value(kind) {
        Ok(serde_json::Value::String(name)) => Ok(name),
        _ => Err(PackageError::Malformed),
    }
}

fn hash(bytes: &[u8]) -> String {
    encode_hex(&Sha256::digest(bytes))
}

/// At most one byte more than `size`, so a grown file shows as different.
fn read_up_to(path: &Path, size: u64) -> std::io::Result<Vec<u8>> {
    let mut content = Vec::new();
    File::open(path)?.take(size + 1).read_to_end(&mut content)?;
    Ok(content)
}

fn write_new(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(content)?;
    file.sync_all()
}

/// Removes a file, folder or link; a link is removed, never followed.
fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(path),
        // A junction or folder link is removed as the folder it looks like.
        Ok(_) => std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

impl<'a> Repository<'a> {
    /// `root` is a folder the application owns, `trust` the trusted publisher
    /// file and `engine` this build's version.
    pub fn new(store: &'a Store, root: PathBuf, trust: PathBuf, engine: &str) -> Self {
        Self {
            store,
            root,
            trust,
            engine: engine.to_string(),
        }
    }

    pub fn archive_path(&self, sha256: &str) -> PathBuf {
        self.root.join(format!("{sha256}.mvxpkg"))
    }

    pub fn content_path(&self, sha256: &str) -> PathBuf {
        self.root.join(sha256)
    }

    async fn rows(&self) -> Result<Vec<PackageVersionRow>, PackageError> {
        self.store.package_versions().await.map_err(storage)
    }

    /// One change at a time, across processes. Windows releases it on exit.
    fn lock(&self) -> Result<File, PackageError> {
        std::fs::create_dir_all(&self.root).map_err(storage)?;
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(self.root.join(".lock"))
            .map_err(|_| PackageError::Busy)
    }

    async fn check(
        &self,
        archive: &[u8],
        rows: &[PackageVersionRow],
    ) -> Result<(InstallPlan, Package), PackageError> {
        let trusted = TrustStore::load(&self.trust)?;
        let (package, publisher) = verify_package(archive, &trusted)?;
        check_extension(&package, &self.engine)?;
        let manifest = &package.manifest;
        let current = active(rows, &manifest.id);
        let sha256 = hash(archive);
        let mut old_permissions = Vec::new();
        if let Some(current) = current {
            if current.sha256 == sha256 {
                return Err(PackageError::AlreadyInstalled);
            }
            if current.kind != kind_name(manifest.kind)? {
                return Err(PackageError::KindChanged);
            }
            if precedence(&manifest.version, &current.version) != Ordering::Greater {
                return Err(PackageError::NotNewer);
            }
            old_permissions = permissions_of(current)?;
        }
        resolve(manifest, rows, &self.engine)?;
        let plan = InstallPlan {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            kind: manifest.kind,
            sha256,
            previous_publisher_key: current
                .filter(|current| current.publisher_key != publisher.public_key)
                .map(|current| current.publisher_key.clone()),
            publisher,
            replaces: current.map(|current| current.version.clone()),
            new_permissions: manifest
                .permissions
                .iter()
                .filter(|permission| !old_permissions.contains(permission))
                .copied()
                .collect(),
            permissions: manifest.permissions.clone(),
        };
        Ok((plan, package))
    }

    pub async fn plan(&self, archive: &[u8]) -> Result<InstallPlan, PackageError> {
        let rows = self.rows().await?;
        Ok(self.check(archive, &rows).await?.0)
    }

    /// Writes the archive and its content under their digest. Each is complete
    /// before it takes its name.
    fn place(&self, sha256: &str, archive: &[u8], package: &Package) -> std::io::Result<()> {
        let staging = self.root.join(STAGING);
        remove(&staging)?;
        let content = staging.join("content-tree");
        std::fs::create_dir_all(&content)?;
        for (path, bytes) in &package.files {
            // The path passed the package rules: plain names under content/.
            let target = content.join(path.split('/').collect::<PathBuf>());
            if let Some(folder) = target.parent() {
                std::fs::create_dir_all(folder)?;
            }
            write_new(&target, bytes)?;
        }
        let staged = staging.join("archive");
        write_new(&staged, archive)?;
        remove(&self.content_path(sha256))?;
        std::fs::rename(content, self.content_path(sha256))?;
        std::fs::rename(staged, self.archive_path(sha256))?;
        remove(&staging)
    }

    /// Deletes staging and every archive or folder that no row names. Only names
    /// this type makes are touched.
    async fn sweep(&self) -> Result<(), PackageError> {
        // Without the rows nothing is known to be unused.
        let kept: HashSet<String> = self
            .rows()
            .await?
            .into_iter()
            .map(|row| row.sha256)
            .collect();
        for entry in std::fs::read_dir(&self.root).map_err(storage)? {
            let entry = entry.map_err(storage)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let digest = name.strip_suffix(".mvxpkg").unwrap_or(name);
            let ours = digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit());
            if name == STAGING || (ours && !kept.contains(digest)) {
                // Left for the next sweep if something holds it open.
                let _ = remove(&entry.path());
            }
        }
        Ok(())
    }

    /// For application start: clears what an interrupted change left behind.
    pub async fn recover(&self) -> Result<(), PackageError> {
        let _lock = self.lock()?;
        self.sweep().await
    }

    pub async fn install(
        &self,
        archive: &[u8],
        approval: &Approval,
        now_ms: i64,
    ) -> Result<InstallPlan, PackageError> {
        let _lock = self.lock()?;
        self.sweep().await?;
        let rows = self.rows().await?;
        let (plan, package) = self.check(archive, &rows).await?;
        if plan
            .permissions
            .iter()
            .any(|permission| !approval.permissions.contains(permission))
        {
            return Err(PackageError::PermissionsNotGranted);
        }
        let changed = plan.previous_publisher_key.is_some();
        if changed && approval.publisher_key.as_deref() != Some(&plan.publisher.public_key) {
            return Err(PackageError::PublisherChanged);
        }
        let mut actions = Vec::new();
        if changed {
            actions.push("publisherChanged");
        }
        actions.push(if plan.replaces.is_some() {
            "upgraded"
        } else {
            "installed"
        });
        let row = PackageVersionRow {
            package_id: plan.id.clone(),
            kind: kind_name(plan.kind)?,
            enabled: false,
            version: plan.version.clone(),
            sha256: plan.sha256.clone(),
            publisher_key: plan.publisher.public_key.clone(),
            manifest: canonical_manifest(&package.manifest)?,
            // Only what the package asks for, whatever else was approved.
            granted_permissions: serde_json::to_string(&plan.permissions).map_err(storage)?,
            active: true,
        };
        self.place(&plan.sha256, archive, &package)
            .map_err(storage)?;
        self.store
            .activate_new_package_version(&row, &actions, now_ms)
            .await
            .map_err(storage)?;
        // Done. What cannot be tidied now is tidied at the next change.
        let _ = self.sweep().await;
        Ok(plan)
    }

    /// The kept archive, if it is still the one that was installed.
    fn stored_archive(&self, row: &PackageVersionRow) -> Result<Vec<u8>, PackageError> {
        let limit = crate::layout::MAX_ARCHIVE_BYTES as u64;
        let archive = read_up_to(&self.archive_path(&row.sha256), limit).map_err(storage)?;
        if hash(&archive) != row.sha256 {
            return Err(PackageError::ContentMismatch);
        }
        Ok(archive)
    }

    /// Returns to the previous version, verified again, so that a revoked
    /// publisher or a changed file refuses.
    pub async fn roll_back(&self, id: &str, now_ms: i64) -> Result<String, PackageError> {
        let _lock = self.lock()?;
        self.sweep().await?;
        let rows = self.rows().await?;
        active(&rows, id).ok_or(PackageError::NotInstalled)?;
        let previous = rows
            .iter()
            .find(|row| !row.active && row.package_id == id)
            .ok_or(PackageError::NoPreviousVersion)?;
        let archive = self.stored_archive(previous)?;
        let (package, publisher) = verify_package(&archive, &TrustStore::load(&self.trust)?)?;
        if publisher.public_key != previous.publisher_key {
            return Err(PackageError::ContentMismatch);
        }
        check_extension(&package, &self.engine)?;
        resolve(&package.manifest, &rows, &self.engine)?;
        // Unpacked again, so that edited content does not come back.
        self.place(&previous.sha256, &archive, &package)
            .map_err(storage)?;
        self.store
            .roll_back_package(id, &previous.version, now_ms)
            .await
            .map_err(storage)?;
        Ok(previous.version.clone())
    }

    pub async fn remove(&self, id: &str, now_ms: i64) -> Result<(), PackageError> {
        let _lock = self.lock()?;
        let rows = self.rows().await?;
        let current = active(&rows, id).ok_or(PackageError::NotInstalled)?;
        for row in rows.iter().filter(|row| row.active && row.package_id != id) {
            let needs = manifest_of(row)?.dependencies;
            if needs.iter().any(|dependency| dependency.id == id) {
                return Err(PackageError::RequiredByOthers);
            }
        }
        self.store
            .remove_package(id, &current.version, now_ms)
            .await
            .map_err(storage)?;
        let _ = self.sweep().await;
        Ok(())
    }

    fn damaged(&self, row: &PackageVersionRow) -> bool {
        let sound = || -> Result<bool, PackageError> {
            let package = crate::read_archive(&self.stored_archive(row)?)?;
            let folder = self.content_path(&row.sha256);
            Ok(package.files.iter().all(|(path, content)| {
                let path = folder.join(path.split('/').collect::<PathBuf>());
                read_up_to(&path, content.len() as u64).is_ok_and(|found| found == *content)
            }))
        };
        !sound().unwrap_or(false)
    }

    /// The installed packages. Reads every archive to report damage.
    pub async fn installed(&self) -> Result<Vec<Installed>, PackageError> {
        let rows = self.rows().await?;
        rows.iter()
            .filter(|row| row.active)
            .map(|row| {
                Ok(Installed {
                    id: row.package_id.clone(),
                    version: row.version.clone(),
                    enabled: row.enabled,
                    publisher_key: row.publisher_key.clone(),
                    previous_version: rows
                        .iter()
                        .find(|other| !other.active && other.package_id == row.package_id)
                        .map(|other| other.version.clone()),
                    permissions: permissions_of(row)?,
                    damaged: self.damaged(row),
                })
            })
            .collect()
    }

    /// The active versions and their digests, in id order.
    pub async fn lockfile(&self) -> Result<PackageLockfile, PackageError> {
        let rows = self.rows().await?;
        let packages: Vec<LockedPackage> = rows
            .into_iter()
            .filter(|row| row.active)
            .map(|row| LockedPackage {
                id: row.package_id,
                version: row.version,
                sha256: row.sha256,
            })
            .collect();
        if packages.len() > 256 {
            return Err(PackageError::TooLarge);
        }
        Ok(PackageLockfile {
            schema_version: 1,
            packages,
        })
    }
}
