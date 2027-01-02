//! Ed25519 signatures over the bytes set in ADR-064. Publishers hold their own
//! private keys; nothing here stores one.

use crate::PackageError;
use crate::archive::{Package, read_archive, write_archive};
use crate::canonical::signing_payload;
use crate::rules::read;
use crate::trust::{Publisher, TrustStore};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use macrovix_protocol::package::{PackageSignature, SignatureAlgorithm};

pub(crate) fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Exactly `N` bytes of lowercase hexadecimal.
pub(crate) fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    let valid = digits.len() == 2 * N
        && digits
            .iter()
            .all(|d| matches!(d, b'0'..=b'9' | b'a'..=b'f'));
    if !valid {
        return None;
    }
    let mut bytes = [0; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok()?;
    }
    Some(bytes)
}

/// A public key that a signature can be held to: on the curve and not weak.
pub(crate) fn usable_key(bytes: &[u8; 32]) -> Option<VerifyingKey> {
    VerifyingKey::from_bytes(bytes)
        .ok()
        .filter(|key| !key.is_weak())
}

/// A publisher's private key. It is wiped when dropped and has no `Debug`.
pub struct PublisherKey(SigningKey);

impl PublisherKey {
    pub fn generate() -> Result<Self, PackageError> {
        let mut seed = [0; 32];
        getrandom::fill(&mut seed).map_err(|_| PackageError::InvalidPublisher)?;
        Ok(Self::from_seed(&seed))
    }

    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    /// The secret itself, for the publisher to keep.
    pub fn seed(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    /// The secret as text, for the publisher's key file.
    pub fn secret_hex(&self) -> String {
        encode_hex(&self.seed())
    }

    pub fn from_secret_hex(text: &str) -> Option<Self> {
        decode_hex::<32>(text).map(|seed| Self::from_seed(&seed))
    }

    pub fn public_key(&self) -> String {
        encode_hex(self.0.verifying_key().as_bytes())
    }
}

/// The same package with this publisher's signature, replacing any other.
pub fn sign_package(archive: &[u8], key: &PublisherKey) -> Result<Vec<u8>, PackageError> {
    let package = read_archive(archive)?;
    let payload = signing_payload(&package.manifest, &package.checksums)?;
    let signature = PackageSignature {
        schema_version: 1,
        algorithm: SignatureAlgorithm::Ed25519,
        public_key: key.public_key(),
        signature: encode_hex(&key.0.sign(&payload).to_bytes()),
    };
    let document = serde_json::to_vec(&signature).map_err(|_| PackageError::Malformed)?;
    write_archive(&package.manifest, &package.files, Some(&document))
}

/// Reads an archive and accepts it only if a publisher the operator trusts
/// signed exactly this manifest and these files. Takes the archive's bytes, so
/// that the contents checked are the contents returned.
pub fn verify_package(
    archive: &[u8],
    trusted: &TrustStore,
) -> Result<(Package, Publisher), PackageError> {
    let package = read_archive(archive)?;
    let document = package.signature.as_deref().ok_or(PackageError::Unsigned)?;
    let signature: PackageSignature = read(document, document.len(), "PackageSignature")
        .map_err(|_| PackageError::BadSignature)?;
    let key = decode_hex::<32>(&signature.public_key)
        .and_then(|bytes| usable_key(&bytes))
        .ok_or(PackageError::BadSignature)?;
    let bytes = decode_hex::<64>(&signature.signature).ok_or(PackageError::BadSignature)?;
    let payload = signing_payload(&package.manifest, &package.checksums)?;
    key.verify_strict(&payload, &Signature::from_bytes(&bytes))
        .map_err(|_| PackageError::BadSignature)?;
    let publisher = trusted
        .find(&signature.public_key)
        .ok_or(PackageError::UnknownPublisher)?;
    if publisher.revoked {
        return Err(PackageError::RevokedPublisher);
    }
    Ok((package, publisher.clone()))
}
