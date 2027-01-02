//! The publishers the operator trusts, kept in one small JSON file. Adding a
//! key is the operator's decision; asking them belongs to the caller.

use crate::PackageError;
use crate::signing::{decode_hex, usable_key};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

const MAX_STORE_BYTES: u64 = 64 * 1024;
const MAX_PUBLISHERS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Publisher {
    pub name: String,
    /// 64 lowercase hexadecimal digits.
    pub public_key: String,
    /// Kept, not deleted, so that a revoked key cannot be added again.
    pub revoked: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    schema_version: u32,
    publishers: Vec<Publisher>,
}

#[derive(Debug, Default)]
pub struct TrustStore {
    publishers: Vec<Publisher>,
}

fn check(publisher: &Publisher) -> Result<(), PackageError> {
    let name = &publisher.name;
    let named = !name.trim().is_empty()
        && name.chars().count() <= 64
        && !name.chars().any(char::is_control);
    let key = decode_hex::<32>(&publisher.public_key).and_then(|key| usable_key(&key));
    if named && key.is_some() {
        Ok(())
    } else {
        Err(PackageError::InvalidPublisher)
    }
}

impl TrustStore {
    pub fn publishers(&self) -> &[Publisher] {
        &self.publishers
    }

    pub fn find(&self, public_key: &str) -> Option<&Publisher> {
        self.publishers
            .iter()
            .find(|publisher| publisher.public_key == public_key)
    }

    pub fn trust(&mut self, name: &str, public_key: &str) -> Result<(), PackageError> {
        let publisher = Publisher {
            name: name.to_string(),
            public_key: public_key.to_string(),
            revoked: false,
        };
        check(&publisher)?;
        match self.find(public_key) {
            Some(known) if known.revoked => return Err(PackageError::RevokedPublisher),
            Some(_) => return Err(PackageError::Duplicate),
            None => {}
        }
        if self.publishers.len() >= MAX_PUBLISHERS {
            return Err(PackageError::TooLarge);
        }
        self.publishers.push(publisher);
        Ok(())
    }

    pub fn revoke(&mut self, public_key: &str) -> Result<(), PackageError> {
        let publisher = self
            .publishers
            .iter_mut()
            .find(|publisher| publisher.public_key == public_key)
            .ok_or(PackageError::UnknownPublisher)?;
        publisher.revoked = true;
        Ok(())
    }

    /// A missing file trusts nobody. A damaged one is an error, never an empty
    /// list, so that a revocation cannot be lost by reading past it.
    pub fn load(path: &Path) -> Result<Self, PackageError> {
        let unavailable = |_| PackageError::TrustStoreUnavailable;
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(unavailable(error)),
        };
        let mut bytes = Vec::new();
        file.take(MAX_STORE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(unavailable)?;
        if bytes.len() as u64 > MAX_STORE_BYTES {
            return Err(PackageError::TrustStoreUnavailable);
        }
        let document: Document =
            serde_json::from_slice(&bytes).map_err(|_| PackageError::TrustStoreUnavailable)?;
        let mut store = Self::default();
        for publisher in document.publishers {
            let sound = check(&publisher).is_ok() && store.find(&publisher.public_key).is_none();
            if document.schema_version != 1 || !sound {
                return Err(PackageError::TrustStoreUnavailable);
            }
            store.publishers.push(publisher);
        }
        Ok(store)
    }

    /// Loads, changes and replaces the file while holding a lock, so that one
    /// change cannot undo another. Nothing is saved if the change fails.
    pub fn change(
        path: &Path,
        change: impl FnOnce(&mut Self) -> Result<(), PackageError>,
    ) -> Result<Self, PackageError> {
        let unavailable = |_| PackageError::TrustStoreUnavailable;
        // Opened without sharing; Windows releases it even if the process dies.
        let _lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(path.with_extension("lock"))
            .map_err(unavailable)?;
        let mut store = Self::load(path)?;
        change(&mut store)?;
        let document = Document {
            schema_version: 1,
            publishers: store.publishers.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&document)
            .map_err(|_| PackageError::TrustStoreUnavailable)?;
        if bytes.len() as u64 > MAX_STORE_BYTES {
            return Err(PackageError::TooLarge);
        }
        let staged = path.with_extension("new");
        let mut file = std::fs::File::create(&staged).map_err(unavailable)?;
        file.write_all(&bytes).map_err(unavailable)?;
        file.sync_all().map_err(unavailable)?;
        drop(file);
        std::fs::rename(&staged, path).map_err(unavailable)?;
        Ok(store)
    }
}
