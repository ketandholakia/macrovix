//! Reads and writes `.mvxpkg` archives in memory. Nothing is written to disk and
//! no signature is verified here.

use crate::PackageError;
use crate::canonical::{canonical_checksums, canonical_manifest};
use crate::layout::{self, CHECKSUMS, Entry, MANIFEST, MAX_SIGNATURE_BYTES, SIGNATURE};
use crate::rules::{parse_checksums, parse_manifest};
use macrovix_protocol::package::{PackageChecksums, PackageFile, PackageManifest};
use macrovix_security::contained_existing_path;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MAX_CONTENT_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// A package whose layout, documents and digests agree. Its publisher is not
/// yet known: the signature is returned unread.
#[derive(Debug)]
pub struct Package {
    pub manifest: PackageManifest,
    pub checksums: PackageChecksums,
    pub signature: Option<Vec<u8>>,
    /// Content by path, in archive order.
    pub files: Vec<(String, Vec<u8>)>,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn read_archive(bytes: &[u8]) -> Result<Package, PackageError> {
    let entries = layout::check(bytes)?;
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| PackageError::InvalidArchive)?;
    if zip.len() != entries.len() {
        return Err(PackageError::InvalidArchive);
    }
    let mut unpacked = HashMap::new();
    for (index, Entry { name, size }) in entries.iter().enumerate() {
        let entry = zip
            .by_index(index)
            .map_err(|_| PackageError::InvalidArchive)?;
        if entry.name().ok().as_deref() != Some(name.as_str()) {
            return Err(PackageError::InvalidArchive);
        }
        // One byte past the declared size shows that it was understated.
        let mut content = Vec::new();
        entry
            .take(u64::from(*size) + 1)
            .read_to_end(&mut content)
            .map_err(|_| PackageError::InvalidArchive)?;
        if content.len() != *size as usize {
            return Err(PackageError::ContentMismatch);
        }
        unpacked.insert(name.clone(), content);
    }

    let mut document = |name| unpacked.remove(name).ok_or(PackageError::InvalidArchive);
    let manifest = parse_manifest(&document(MANIFEST)?)?;
    let checksums = parse_checksums(&document(CHECKSUMS)?)?;
    let signature = unpacked.remove(SIGNATURE);
    // What is left is content: exactly the listed files, each as listed.
    if unpacked.len() != checksums.files.len() {
        return Err(PackageError::ContentMismatch);
    }
    for file in &checksums.files {
        let matches = unpacked.get(&file.path).is_some_and(|content| {
            content.len() == file.size as usize && digest(content) == file.sha256
        });
        if !matches {
            return Err(PackageError::ContentMismatch);
        }
    }
    let files = entries
        .into_iter()
        .filter_map(|entry| unpacked.remove_entry(&entry.name))
        .collect();
    Ok(Package {
        manifest,
        checksums,
        signature,
        files,
    })
}

/// Builds an archive. The same input gives the same bytes, and the result has
/// passed [`read_archive`].
pub fn write_archive(
    manifest: &PackageManifest,
    files: &[(String, Vec<u8>)],
    signature: Option<&[u8]>,
) -> Result<Vec<u8>, PackageError> {
    if signature.is_some_and(|bytes| bytes.len() > MAX_SIGNATURE_BYTES) {
        return Err(PackageError::TooLarge);
    }
    let mut files: Vec<&(String, Vec<u8>)> = files.iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut listed = Vec::new();
    for (path, content) in &files {
        if content.len() as u64 > MAX_CONTENT_FILE_BYTES {
            return Err(PackageError::TooLarge);
        }
        listed.push(PackageFile {
            path: path.clone(),
            sha256: digest(content),
            size: content.len() as u32,
        });
    }
    let checksums = PackageChecksums {
        schema_version: 1,
        files: listed,
    };
    let manifest = canonical_manifest(manifest)?;
    let checksums = canonical_checksums(&checksums)?;

    let mut entries: Vec<(&str, &[u8])> = vec![
        (MANIFEST, manifest.as_bytes()),
        (CHECKSUMS, checksums.as_bytes()),
    ];
    entries.extend(signature.map(|bytes| (SIGNATURE, bytes)));
    entries.extend(
        files
            .iter()
            .map(|(path, content)| (path.as_str(), content.as_slice())),
    );

    let unpacked: u64 = entries.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    let mut archive = zipped(&entries, CompressionMethod::Deflated)?;
    // Very repetitive content would look like a decompression bomb.
    if layout::exceeds_ratio(unpacked, archive.len()) {
        archive = zipped(&entries, CompressionMethod::Stored)?;
    }
    read_archive(&archive)?;
    Ok(archive)
}

fn zipped(entries: &[(&str, &[u8])], method: CompressionMethod) -> Result<Vec<u8>, PackageError> {
    let options = SimpleFileOptions::default().compression_method(method);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in entries {
        writer
            .start_file(*name, options)
            .map_err(|_| PackageError::InvalidArchive)?;
        writer
            .write_all(content)
            .map_err(|_| PackageError::InvalidArchive)?;
    }
    let cursor = writer.finish().map_err(|_| PackageError::InvalidArchive)?;
    Ok(cursor.into_inner())
}

/// Builds an unsigned archive from a folder holding `manifest.json` and
/// `content/`. Links and junctions are refused, never followed.
pub fn pack_directory(source: &Path) -> Result<Vec<u8>, PackageError> {
    let mut total = 0;
    let manifest = parse_manifest(&read_source(source, Path::new(MANIFEST), &mut total)?)?;
    let mut files = Vec::new();
    let mut pending = vec![PathBuf::from("content")];
    let mut folders = 0;
    while let Some(folder) = pending.pop() {
        let path =
            contained_existing_path(source, &folder).map_err(|_| PackageError::SourceRefused)?;
        for entry in std::fs::read_dir(path).map_err(|_| PackageError::SourceRefused)? {
            let entry = entry.map_err(|_| PackageError::SourceRefused)?;
            let relative = folder.join(entry.file_name());
            let kind = entry.file_type().map_err(|_| PackageError::SourceRefused)?;
            if kind.is_dir() {
                folders += 1;
                if folders > 2000 {
                    return Err(PackageError::TooLarge);
                }
                pending.push(relative);
                continue;
            }
            if files.len() >= 2000 {
                return Err(PackageError::TooLarge);
            }
            let content = read_source(source, &relative, &mut total)?;
            let name: Option<Vec<&str>> = relative.iter().map(|part| part.to_str()).collect();
            let name = name.ok_or(PackageError::InvalidPath)?.join("/");
            files.push((name, content));
        }
    }
    write_archive(&manifest, &files, None)
}

/// Reads one source file, refusing links and stopping at the size limits.
fn read_source(root: &Path, relative: &Path, total: &mut u64) -> Result<Vec<u8>, PackageError> {
    let path = contained_existing_path(root, relative).map_err(|_| PackageError::SourceRefused)?;
    let file = std::fs::File::open(path).map_err(|_| PackageError::SourceRefused)?;
    let mut content = Vec::new();
    file.take(MAX_CONTENT_FILE_BYTES + 1)
        .read_to_end(&mut content)
        .map_err(|_| PackageError::SourceRefused)?;
    *total += content.len() as u64;
    if content.len() as u64 > MAX_CONTENT_FILE_BYTES {
        return Err(PackageError::TooLarge);
    }
    if *total > crate::rules::MAX_CONTENT_BYTES {
        return Err(PackageError::ContentTooLarge);
    }
    Ok(content)
}
