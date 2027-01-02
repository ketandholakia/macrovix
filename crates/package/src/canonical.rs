use crate::PackageError;
use crate::rules::{check_checksums, check_manifest};
use macrovix_protocol::package::{PackageChecksums, PackageManifest};
use serde::Serialize;
use serde_json::Value;

/// Separates package signatures from anything else signed with the same key.
const DOMAIN: &str = "mvxpkg-signature-v1\n";

/// The bytes a signature covers: the domain line, the manifest and the digest
/// list, each as canonical JSON. Reordering or reformatting the source files
/// does not change them.
pub fn signing_payload(
    manifest: &PackageManifest,
    checksums: &PackageChecksums,
) -> Result<Vec<u8>, PackageError> {
    check_manifest(manifest)?;
    check_checksums(checksums)?;
    let mut manifest = manifest.clone();
    manifest.dependencies.sort_by(|a, b| a.id.cmp(&b.id));
    manifest
        .permissions
        .sort_by_cached_key(|permission| serde_json::to_string(permission).ok());
    let mut checksums = checksums.clone();
    checksums.files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut payload = DOMAIN.to_string();
    write(&to_value(&manifest)?, &mut payload);
    payload.push('\n');
    write(&to_value(&checksums)?, &mut payload);
    Ok(payload.into_bytes())
}

fn to_value<T: Serialize>(document: &T) -> Result<Value, PackageError> {
    serde_json::to_value(document).map_err(|_| PackageError::Malformed)
}

/// Sorted keys and no spacing. The contracts hold only strings, whole numbers,
/// lists and objects, so no other normalization applies.
fn write(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(key.as_str()).to_string());
                out.push(':');
                write(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}
