//! Rules for package, lockfile and extension documents that the JSON Schema
//! cannot express, a strict reader and writer for `.mvxpkg` archives, and
//! signing and verification against the publishers the operator trusts, and
//! installing what verifies. Nothing from a package is ever run.

mod archive;
mod canonical;
mod install;
mod layout;
mod range;
mod rules;
mod signing;
mod trust;

pub use archive::{Package, pack_directory, read_archive, write_archive};
pub use canonical::signing_payload;
pub use install::{Approval, InstallPlan, Installed, Repository};
/// The largest archive accepted.
pub const MAX_ARCHIVE_BYTES: usize = layout::MAX_ARCHIVE_BYTES;
pub use rules::{parse_checksums, parse_extension, parse_lockfile, parse_manifest};
pub use signing::{PublisherKey, sign_package, verify_package};
pub use trust::{Publisher, TrustStore};

use std::fmt;

/// Fixed reasons, safe to show: they never repeat untrusted text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageError {
    TooLarge,
    Malformed,
    InvalidId,
    InvalidVersion,
    InvalidRange,
    InvalidPath,
    Duplicate,
    SelfDependency,
    ContentTooLarge,
    InvalidArchive,
    ContentMismatch,
    SourceRefused,
    Unsigned,
    BadSignature,
    UnknownPublisher,
    RevokedPublisher,
    InvalidPublisher,
    TrustStoreUnavailable,
    EngineMismatch,
    ExtensionMismatch,
    AlreadyInstalled,
    NotNewer,
    KindChanged,
    MissingDependency,
    DependencyCycle,
    RequiredByOthers,
    PermissionsNotGranted,
    PublisherChanged,
    NotInstalled,
    NoPreviousVersion,
    Busy,
    StorageUnavailable,
}

impl fmt::Display for PackageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::TooLarge => "The document is too large.",
            Self::Malformed => "The document does not match the package contract.",
            Self::InvalidId => "A package or contribution id is not allowed.",
            Self::InvalidVersion => "A version is not a semantic version.",
            Self::InvalidRange => "A version range is not supported.",
            Self::InvalidPath => "A file path is not allowed.",
            Self::Duplicate => "An entry is listed twice.",
            Self::SelfDependency => "A package cannot depend on itself.",
            Self::ContentTooLarge => "The package contents are too large.",
            Self::InvalidArchive => "The archive is damaged or uses a feature that is not allowed.",
            Self::ContentMismatch => "The archive contents do not match its file list.",
            Self::SourceRefused => "A source file could not be read, or is a link.",
            Self::Unsigned => "The package is not signed.",
            Self::BadSignature => "The package signature is not valid.",
            Self::UnknownPublisher => "The package publisher is not trusted.",
            Self::RevokedPublisher => "Trust in this publisher was revoked.",
            Self::InvalidPublisher => "The publisher name or key is not allowed.",
            Self::TrustStoreUnavailable => "The trusted publisher list could not be read or saved.",
            Self::EngineMismatch => "The package needs a different MacroVix version.",
            Self::ExtensionMismatch => "The extension description does not match its package.",
            Self::AlreadyInstalled => "This package is already installed.",
            Self::NotNewer => "The installed version is the same or newer.",
            Self::KindChanged => "An upgrade cannot change the kind of package.",
            Self::MissingDependency => "A required package is not installed at a suitable version.",
            Self::DependencyCycle => "The packages would depend on each other.",
            Self::RequiredByOthers => "Another installed package depends on this one.",
            Self::PermissionsNotGranted => "The requested permissions were not granted.",
            Self::PublisherChanged => {
                "The publisher differs from the installed one and was not approved."
            }
            Self::NotInstalled => "The package is not installed.",
            Self::NoPreviousVersion => "There is no previous version to return to.",
            Self::Busy => "Another package change is in progress.",
            Self::StorageUnavailable => "The installed packages could not be read or saved.",
        })
    }
}

impl std::error::Error for PackageError {}

#[cfg(test)]
mod archive_tests;
#[cfg(test)]
mod install_tests;
#[cfg(test)]
mod signing_tests;
#[cfg(test)]
mod tests;
