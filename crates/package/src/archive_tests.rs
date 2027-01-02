use crate::{PackageError, pack_directory, read_archive, write_archive};
use macrovix_protocol::package::PackageManifest;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const MANIFEST: &str = r#"{"schemaVersion":1,"id":"vendor.kit","version":"1.0.0","kind":"macro","engine":">=0.1.0","dependencies":[],"permissions":[]}"#;

fn manifest() -> PackageManifest {
    crate::parse_manifest(MANIFEST.as_bytes()).unwrap()
}

fn content() -> Vec<(String, Vec<u8>)> {
    vec![
        (
            "content/b.bas".to_string(),
            b"Sub B()\r\nEnd Sub\r\n".to_vec(),
        ),
        (
            "content/a/a.bas".to_string(),
            b"Sub A()\r\nEnd Sub\r\n".to_vec(),
        ),
    ]
}

fn archive() -> Vec<u8> {
    write_archive(&manifest(), &content(), None).unwrap()
}

/// Any entries at all, as a hostile packer would write them. Stored, so that the
/// bytes are easy to find and change.
fn raw(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// The archive's own documents with other entries beside them.
fn with_entries(extra: &[(&str, &[u8])]) -> Vec<u8> {
    let package = read_archive(&archive()).unwrap();
    let manifest = serde_json::to_vec(&package.manifest).unwrap();
    let checksums = serde_json::to_vec(&package.checksums).unwrap();
    let mut entries: Vec<(&str, &[u8])> =
        vec![("manifest.json", &manifest), ("checksums.json", &checksums)];
    entries.extend_from_slice(extra);
    raw(&entries)
}

fn refused(bytes: &[u8]) -> PackageError {
    read_archive(bytes).unwrap_err()
}

fn find(bytes: &[u8], needle: &[u8], from: usize) -> usize {
    from + bytes[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap()
}

#[test]
fn an_archive_round_trips_and_is_reproducible() {
    let bytes = archive();
    let mut reversed = content();
    reversed.reverse();
    assert_eq!(write_archive(&manifest(), &reversed, None).unwrap(), bytes);

    let package = read_archive(&bytes).unwrap();
    assert_eq!(package.manifest.id, "vendor.kit");
    assert_eq!(package.signature, None);
    let paths: Vec<&str> = package
        .files
        .iter()
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(paths, ["content/a/a.bas", "content/b.bas"]);
    assert_eq!(package.files[1].1, b"Sub B()\r\nEnd Sub\r\n");

    let signed = write_archive(&manifest(), &content(), Some(b"{}")).unwrap();
    assert_eq!(read_archive(&signed).unwrap().signature.unwrap(), b"{}");
}

#[test]
fn repetitive_content_is_stored_rather_than_looking_like_a_bomb() {
    let files = vec![("content/zero".to_string(), vec![0_u8; 8 * 1024 * 1024])];
    let bytes = write_archive(&manifest(), &files, None).unwrap();
    assert!(bytes.len() > 8 * 1024 * 1024);

    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer.start_file("content/zero", options).unwrap();
    writer.write_all(&files[0].1).unwrap();
    let bomb = writer.finish().unwrap().into_inner();
    assert_eq!(refused(&bomb), PackageError::ContentTooLarge);
}

#[test]
fn names_outside_content_and_repeated_names_are_refused() {
    for name in [
        "evil.exe",
        "content/../evil",
        "/content/x",
        "content\\x",
        "C:/x",
        "content/nul",
        "content/dir/",
    ] {
        let error = refused(&with_entries(&[(name, b"x")]));
        assert!(
            matches!(
                error,
                PackageError::InvalidPath | PackageError::InvalidArchive
            ),
            "{name}: {error:?}"
        );
    }
    let two = with_entries(&[("content/A.bas", b"1"), ("content/a.bas", b"2")]);
    assert_eq!(refused(&two), PackageError::Duplicate);

    // A library cannot write the same name twice, so rename one afterwards.
    let mut same = with_entries(&[("content/x.bas", b"1"), ("content/y.bas", b"2")]);
    while let Some(at) = same.windows(13).position(|w| w == b"content/y.bas") {
        same[at..at + 13].copy_from_slice(b"content/x.bas");
    }
    assert_eq!(refused(&same), PackageError::Duplicate);
}

#[test]
fn content_must_be_exactly_what_the_list_says() {
    let a = ("content/a/a.bas", &b"Sub A()\r\nEnd Sub\r\n"[..]);
    let b = ("content/b.bas", &b"Sub B()\r\nEnd Sub\r\n"[..]);
    assert!(read_archive(&with_entries(&[a, b])).is_ok());
    for entries in [
        vec![a],
        vec![a, b, ("content/c.bas", &b"x"[..])],
        vec![a, ("content/b.bas", &b"Sub Z()\r\nEnd Sub\r\n"[..])],
    ] {
        assert_eq!(
            refused(&with_entries(&entries)),
            PackageError::ContentMismatch
        );
    }
    assert_eq!(
        refused(&raw(&[("content/a", b"x")])),
        PackageError::InvalidArchive
    );
}

#[test]
fn altered_containers_are_refused() {
    let good = with_entries(&[("content/a", b"x")]);
    let directory = find(&good, b"PK\x01\x02", 0);
    let change = |at: usize, value: u8| {
        let mut bytes = good.clone();
        bytes[at] = value;
        bytes
    };
    // Offsets are within the first local header and the first directory record.
    for (what, bytes) in [
        ("local name differs", change(30, b'M')),
        ("local size differs", change(22, 1)),
        ("local method differs", change(8, 8)),
        ("encrypted", change(directory + 8, 1)),
        ("unknown method", change(directory + 10, 12)),
        ("folder attribute", change(directory + 38, 0x10)),
        ("unix link", change(directory + 41, 0xA0)),
        ("comment", [good.clone(), b"x".to_vec()].concat()),
        ("prefix", [b"MZ".to_vec(), good.clone()].concat()),
        ("truncated", good[..good.len() - 5].to_vec()),
        ("empty", Vec::new()),
    ] {
        assert_eq!(refused(&bytes), PackageError::InvalidArchive, "{what}");
    }
    // Stored data that no longer matches its checksum.
    let data = find(&good, b"content/a", 0) + "content/a".len();
    assert!(read_archive(&change(data, b'y')).is_err());
}

struct Source(PathBuf);

impl Source {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("mvx-pack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("content/sub")).unwrap();
        std::fs::write(root.join("manifest.json"), MANIFEST).unwrap();
        std::fs::write(
            root.join("content/sub/main.bas"),
            b"Sub Main()\r\nEnd Sub\r\n",
        )
        .unwrap();
        Self(root)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_folder_is_packed_and_a_junction_in_it_is_refused() {
    let source = Source::new("ok");
    let package = read_archive(&pack_directory(&source.0).unwrap()).unwrap();
    assert_eq!(package.files[0].0, "content/sub/main.bas");

    let outside = Source::new("outside");
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(source.0.join("content").join("linked"))
        .arg(outside.0.join("content"))
        .output()
        .unwrap();
    assert!(made.status.success(), "a junction could not be created");
    assert_eq!(
        pack_directory(&source.0).unwrap_err(),
        PackageError::SourceRefused
    );
    // Remove the link itself, so that cleanup never walks through it.
    std::fs::remove_dir(source.0.join("content").join("linked")).unwrap();
}
