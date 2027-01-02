use crate::PackageError;
use macrovix_protocol::package::{
    ExtensionManifest, PackageChecksums, PackageLockfile, PackageManifest, check_package_value,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashSet;

const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_CHECKSUMS_BYTES: usize = 1024 * 1024;
const MAX_LOCKFILE_BYTES: usize = 256 * 1024;
pub(crate) const MAX_CONTENT_BYTES: u64 = 256 * 1024 * 1024;

/// Reads into the type first, which refuses a repeated key, then applies the
/// generated bounds.
pub(crate) fn read<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    limit: usize,
    type_name: &str,
) -> Result<T, PackageError> {
    if bytes.len() > limit {
        return Err(PackageError::TooLarge);
    }
    let parsed: T = serde_json::from_slice(bytes).map_err(|_| PackageError::Malformed)?;
    let original: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| PackageError::Malformed)?;
    check_package_value(type_name, &original).map_err(|_| PackageError::Malformed)?;
    Ok(parsed)
}

pub fn parse_manifest(bytes: &[u8]) -> Result<PackageManifest, PackageError> {
    let manifest: PackageManifest = read(bytes, MAX_MANIFEST_BYTES, "PackageManifest")?;
    check_manifest(&manifest)?;
    Ok(manifest)
}

pub fn parse_checksums(bytes: &[u8]) -> Result<PackageChecksums, PackageError> {
    let checksums: PackageChecksums = read(bytes, MAX_CHECKSUMS_BYTES, "PackageChecksums")?;
    check_checksums(&checksums)?;
    Ok(checksums)
}

pub fn parse_lockfile(bytes: &[u8]) -> Result<PackageLockfile, PackageError> {
    let lockfile: PackageLockfile = read(bytes, MAX_LOCKFILE_BYTES, "PackageLockfile")?;
    let mut ids = HashSet::new();
    for package in &lockfile.packages {
        check_id(&package.id)?;
        check_version(&package.version)?;
        unique(&mut ids, &package.id)?;
    }
    Ok(lockfile)
}

pub fn parse_extension(bytes: &[u8]) -> Result<ExtensionManifest, PackageError> {
    let extension: ExtensionManifest = read(bytes, MAX_MANIFEST_BYTES, "ExtensionManifest")?;
    check_id(&extension.id)?;
    check_version(&extension.version)?;
    check_range(&extension.engines.macrovix)?;
    check_permissions(&extension.permissions)?;
    let contributes = &extension.contributes;
    for list in [
        &contributes.templates,
        &contributes.snippets,
        &contributes.themes,
        &contributes.workflows,
    ] {
        let mut ids = HashSet::new();
        for contribution in list {
            check_id(&contribution.id)?;
            check_path(&contribution.path)?;
            unique(&mut ids, &contribution.id)?;
        }
    }
    Ok(extension)
}

pub(crate) fn check_manifest(manifest: &PackageManifest) -> Result<(), PackageError> {
    check_id(&manifest.id)?;
    check_version(&manifest.version)?;
    check_range(&manifest.engine)?;
    check_permissions(&manifest.permissions)?;
    let mut ids = HashSet::new();
    for dependency in &manifest.dependencies {
        check_id(&dependency.id)?;
        check_range(&dependency.range)?;
        if dependency.id == manifest.id {
            return Err(PackageError::SelfDependency);
        }
        unique(&mut ids, &dependency.id)?;
    }
    Ok(())
}

pub(crate) fn check_checksums(checksums: &PackageChecksums) -> Result<(), PackageError> {
    // Windows file names ignore case, so two spellings are one file.
    let mut files = HashSet::new();
    let mut total = 0_u64;
    for file in &checksums.files {
        check_path(&file.path)?;
        unique(&mut files, &file.path.to_ascii_lowercase())?;
        total += u64::from(file.size);
    }
    // A name cannot be both a file and a folder.
    for file in &files {
        if file
            .match_indices('/')
            .any(|(end, _)| files.contains(&file[..end]))
        {
            return Err(PackageError::Duplicate);
        }
    }
    if total > MAX_CONTENT_BYTES {
        return Err(PackageError::ContentTooLarge);
    }
    Ok(())
}

fn unique(seen: &mut HashSet<String>, value: &str) -> Result<(), PackageError> {
    if seen.insert(value.to_string()) {
        Ok(())
    } else {
        Err(PackageError::Duplicate)
    }
}

fn check_permissions<T: PartialEq>(permissions: &[T]) -> Result<(), PackageError> {
    let repeated = permissions
        .iter()
        .enumerate()
        .any(|(index, permission)| permissions[..index].contains(permission));
    if repeated {
        Err(PackageError::Duplicate)
    } else {
        Ok(())
    }
}

/// Names Windows reserves for devices, whatever the extension.
fn reserved(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or("").trim_end();
    let stem = stem.to_ascii_lowercase();
    matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|device| {
            stem.strip_prefix(device)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        })
}

/// An id names a folder once installed.
fn check_id(id: &str) -> Result<(), PackageError> {
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    if edge(id.chars().next()) && edge(id.chars().last()) && !id.contains("..") && !reserved(id) {
        Ok(())
    } else {
        Err(PackageError::InvalidId)
    }
}

/// Relative, under `content/`, and printable ASCII so that no two spellings
/// normalize to one Windows file.
pub(crate) fn check_path(path: &str) -> Result<(), PackageError> {
    let safe = |segment: &str| {
        !segment.is_empty()
            && !segment.ends_with(['.', ' '])
            && !segment.starts_with(' ')
            && segment
                .chars()
                .all(|c| (c.is_ascii_graphic() || c == ' ') && !"<>:\"\\|?*".contains(c))
            && !reserved(segment)
    };
    match path.strip_prefix("content/") {
        Some(rest) if rest.split('/').all(safe) => Ok(()),
        _ => Err(PackageError::InvalidPath),
    }
}

/// Semantic Versioning 2.0.0.
fn check_version(version: &str) -> Result<(), PackageError> {
    let (rest, build) = match version.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (version, None),
    };
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    let number = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
    };
    let word = |part: &str| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    // A numeric pre-release identifier may not have a leading zero.
    let pre_part =
        |part: &str| word(part) && (!part.bytes().all(|b| b.is_ascii_digit()) || number(part));
    let valid = core.split('.').count() == 3
        && core.split('.').all(number)
        && pre.is_none_or(|pre| pre.split('.').all(pre_part))
        && build.is_none_or(|build| build.split('.').all(word));
    if valid {
        Ok(())
    } else {
        Err(PackageError::InvalidVersion)
    }
}

/// One or two comparators separated by a space, such as `>=1.0.0 <2.0.0`.
fn check_range(range: &str) -> Result<(), PackageError> {
    let comparators: Vec<&str> = range.split(' ').collect();
    let valid = comparators.len() <= 2
        && comparators.iter().all(|comparator| {
            let version = [">=", "<=", ">", "<", "=", "^", "~"]
                .iter()
                .find_map(|operator| comparator.strip_prefix(operator))
                .unwrap_or(comparator);
            check_version(version).is_ok()
        });
    if valid {
        Ok(())
    } else {
        Err(PackageError::InvalidRange)
    }
}
