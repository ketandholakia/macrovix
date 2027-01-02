use crate::signing::{decode_hex, encode_hex};
use crate::{
    PackageError, PublisherKey, TrustStore, read_archive, sign_package, verify_package,
    write_archive,
};
use std::path::PathBuf;

const MANIFEST: &str = r#"{"schemaVersion":1,"id":"vendor.kit","version":"1.0.0","kind":"macro","engine":">=0.1.0","dependencies":[],"permissions":[]}"#;

fn unsigned() -> Vec<u8> {
    let manifest = crate::parse_manifest(MANIFEST.as_bytes()).unwrap();
    let files = vec![("content/main.bas".to_string(), b"Sub Main()".to_vec())];
    write_archive(&manifest, &files, None).unwrap()
}

fn key(byte: u8) -> PublisherKey {
    PublisherKey::from_seed(&[byte; 32])
}

fn trusting(key: &PublisherKey) -> TrustStore {
    let mut store = TrustStore::default();
    store.trust("Vendor", &key.public_key()).unwrap();
    store
}

fn refused(archive: &[u8], store: &TrustStore) -> PackageError {
    verify_package(archive, store).unwrap_err()
}

/// RFC 8032, test 1: this is Ed25519 and not something like it.
#[test]
fn the_key_pair_matches_the_published_test_vector() {
    let seed = decode_hex::<32>("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
    assert_eq!(
        PublisherKey::from_seed(&seed.unwrap()).public_key(),
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    );
}

#[test]
fn a_trusted_signature_is_accepted() {
    let signed = sign_package(&unsigned(), &key(1)).unwrap();
    assert_eq!(sign_package(&unsigned(), &key(1)).unwrap(), signed);
    let (package, publisher) = verify_package(&signed, &trusting(&key(1))).unwrap();
    assert_eq!(package.manifest.id, "vendor.kit");
    assert_eq!(publisher.name, "Vendor");

    // Signing again replaces the signature.
    let again = sign_package(&signed, &key(2)).unwrap();
    assert!(verify_package(&again, &trusting(&key(2))).is_ok());
}

#[test]
fn unsigned_unknown_and_revoked_publishers_are_refused() {
    let signed = sign_package(&unsigned(), &key(1)).unwrap();
    assert_eq!(
        refused(&unsigned(), &trusting(&key(1))),
        PackageError::Unsigned
    );
    assert_eq!(
        refused(&signed, &trusting(&key(2))),
        PackageError::UnknownPublisher
    );
    assert_eq!(
        refused(&signed, &TrustStore::default()),
        PackageError::UnknownPublisher
    );
    let mut store = trusting(&key(1));
    store.revoke(&key(1).public_key()).unwrap();
    assert_eq!(refused(&signed, &store), PackageError::RevokedPublisher);
    assert_eq!(
        store.trust("Vendor", &key(1).public_key()),
        Err(PackageError::RevokedPublisher)
    );
}

#[test]
fn anything_changed_after_signing_is_refused() {
    let signed = sign_package(&unsigned(), &key(1)).unwrap();
    let package = read_archive(&signed).unwrap();
    let signature = package.signature.clone().unwrap();
    let store = trusting(&key(1));
    let repacked = |manifest, files: &[(String, Vec<u8>)], signature: &[u8]| {
        write_archive(manifest, files, Some(signature)).unwrap()
    };

    let mut files = package.files.clone();
    files[0].1 = b"Sub Evil()".to_vec();
    let changed = repacked(&package.manifest, &files, &signature);
    assert_eq!(refused(&changed, &store), PackageError::BadSignature);

    let mut manifest = package.manifest.clone();
    manifest.version = "2.0.0".to_string();
    let changed = repacked(&manifest, &package.files, &signature);
    assert_eq!(refused(&changed, &store), PackageError::BadSignature);

    // Another publisher's key named beside the first publisher's signature.
    let text = String::from_utf8(signature).unwrap();
    let swapped = text.replace(&key(1).public_key(), &key(2).public_key());
    for document in [swapped, "{}".to_string(), "not json".to_string()] {
        let changed = repacked(&package.manifest, &package.files, document.as_bytes());
        assert_eq!(
            refused(&changed, &trusting(&key(2))),
            PackageError::BadSignature
        );
    }
}

#[test]
fn weak_and_malformed_publishers_are_not_trusted() {
    let mut store = TrustStore::default();
    let mut identity = [0_u8; 32];
    identity[0] = 1;
    let good = key(1).public_key();
    for (name, public_key) in [
        ("Vendor", encode_hex(&identity)),
        ("Vendor", "ab".to_string()),
        ("Vendor", good.to_uppercase()),
        (" ", good.clone()),
        ("a\nb", good.clone()),
    ] {
        assert_eq!(
            store.trust(name, &public_key),
            Err(PackageError::InvalidPublisher),
            "{name} {public_key}"
        );
    }
    store.trust("Vendor", &good).unwrap();
    assert_eq!(store.trust("Again", &good), Err(PackageError::Duplicate));
    assert_ne!(
        PublisherKey::generate().unwrap().seed(),
        PublisherKey::generate().unwrap().seed()
    );
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_store_is_saved_locked_and_never_read_past_damage() {
    let folder = Folder(std::env::temp_dir().join(format!("mvx-trust-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("trusted-publishers.json");
    let public_key = key(1).public_key();
    assert!(TrustStore::load(&path).unwrap().publishers().is_empty());

    TrustStore::change(&path, |store| store.trust("Vendor", &public_key)).unwrap();
    TrustStore::change(&path, |store| store.revoke(&public_key)).unwrap();
    assert!(TrustStore::load(&path).unwrap().publishers()[0].revoked);

    // A refused change saves nothing, and a second writer is turned away.
    let before = std::fs::read(&path).unwrap();
    assert!(TrustStore::change(&path, |store| store.trust("Vendor", &public_key)).is_err());
    TrustStore::change(&path, |_| {
        assert_eq!(
            TrustStore::change(&path, |_| Ok(())).unwrap_err(),
            PackageError::TrustStoreUnavailable
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);

    for damaged in [
        "",
        "{}",
        r#"{"schemaVersion":2,"publishers":[{"name":"V","publicKey":"x","revoked":false}]}"#,
    ] {
        std::fs::write(&path, damaged).unwrap();
        assert_eq!(
            TrustStore::load(&path).unwrap_err(),
            PackageError::TrustStoreUnavailable,
            "{damaged}"
        );
    }
}
