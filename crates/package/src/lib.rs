//! Rules for package, lockfile and extension documents that the JSON Schema
//! cannot express, and the exact bytes a package signature covers. Nothing here
//! reads archives, verifies signatures or installs anything.

mod canonical;
mod rules;

pub use canonical::signing_payload;
pub use rules::{parse_checksums, parse_extension, parse_lockfile, parse_manifest};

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
        })
    }
}

impl std::error::Error for PackageError {}

#[cfg(test)]
mod tests;
