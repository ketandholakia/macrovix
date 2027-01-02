use crate::{
    PackageError, parse_checksums, parse_extension, parse_lockfile, parse_manifest, signing_payload,
};
use serde_json::{Value, json};

fn manifest() -> Value {
    json!({
        "schemaVersion": 1, "id": "vendor.kit", "version": "1.2.3", "kind": "macro",
        "engine": ">=0.1.0 <1.0.0",
        "dependencies": [
            { "id": "vendor.zeta", "range": "^1.0.0" },
            { "id": "vendor.alpha", "range": "~2.0.0-rc.1" }
        ],
        "permissions": ["workspace.write", "document.read"]
    })
}

fn files(paths: &[&str]) -> Value {
    let files: Vec<Value> = paths
        .iter()
        .map(|path| json!({ "path": path, "sha256": "a".repeat(64), "size": 1 }))
        .collect();
    json!({ "schemaVersion": 1, "files": files })
}

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}

fn manifest_with(key: &str, value: Value) -> Result<(), PackageError> {
    let mut document = manifest();
    document[key] = value;
    parse_manifest(&bytes(&document)).map(drop)
}

#[test]
fn a_valid_manifest_and_digest_list_are_read() {
    assert!(parse_manifest(&bytes(&manifest())).is_ok());
    assert!(parse_checksums(&bytes(&files(&["content/src/Main module.bas"]))).is_ok());
}

#[test]
fn versions_ranges_ids_and_repeats_are_refused() {
    for version in ["10.20", "01.2.3", "1.2.3-", "1.2.3-01", "1.2.3+"] {
        assert_eq!(
            manifest_with("version", json!(version)),
            Err(PackageError::InvalidVersion),
            "{version}"
        );
    }
    for range in [
        "latest",
        ">= 1.0.0",
        "1.0.0  2.0.0",
        ">=1.0.0 <2.0.0 <3.0.0",
    ] {
        assert_eq!(
            manifest_with("engine", json!(range)),
            Err(PackageError::InvalidRange),
            "{range}"
        );
    }
    for id in [".kit", "kit.", "a..b", "nul", "com1.tools"] {
        assert_eq!(
            manifest_with("id", json!(id)),
            Err(PackageError::InvalidId),
            "{id}"
        );
    }
    let twice = json!([
        { "id": "vendor.a", "range": "1.0.0" },
        { "id": "vendor.a", "range": "2.0.0" }
    ]);
    assert_eq!(
        manifest_with("dependencies", twice),
        Err(PackageError::Duplicate)
    );
    assert_eq!(
        manifest_with(
            "dependencies",
            json!([{ "id": "vendor.kit", "range": "1.0.0" }])
        ),
        Err(PackageError::SelfDependency)
    );
    assert_eq!(
        manifest_with("permissions", json!(["document.read", "document.read"])),
        Err(PackageError::Duplicate)
    );
}

#[test]
fn a_repeated_key_and_an_oversized_document_are_refused() {
    let text = manifest().to_string();
    let repeated = text.replacen('{', r#"{"id":"vendor.other","#, 1);
    assert_eq!(
        parse_manifest(repeated.as_bytes()),
        Err(PackageError::Malformed)
    );
    let padded = format!("{text}{}", " ".repeat(64 * 1024));
    assert_eq!(
        parse_manifest(padded.as_bytes()),
        Err(PackageError::TooLarge)
    );
}

#[test]
fn unsafe_paths_are_refused() {
    for path in [
        "main.bas",
        "content/",
        "content/../x",
        "content//x",
        "content/./x",
        "/content/x",
        "C:/x",
        "content\\x",
        "content/x:stream",
        "content/nul.txt",
        "content/dir./x",
        "content/x ",
        "content/caf\u{e9}",
    ] {
        assert_eq!(
            parse_checksums(&bytes(&files(&[path]))),
            Err(PackageError::InvalidPath),
            "{path}"
        );
    }
}

#[test]
fn colliding_names_and_excess_content_are_refused() {
    for paths in [
        ["content/A.bas", "content/a.bas"],
        ["content/a", "content/a/b"],
    ] {
        assert_eq!(
            parse_checksums(&bytes(&files(&paths))),
            Err(PackageError::Duplicate),
            "{paths:?}"
        );
    }
    let mut large = files(&[
        "content/1",
        "content/2",
        "content/3",
        "content/4",
        "content/5",
    ]);
    for file in large["files"].as_array_mut().unwrap() {
        file["size"] = json!(64 * 1024 * 1024);
    }
    assert_eq!(
        parse_checksums(&bytes(&large)),
        Err(PackageError::ContentTooLarge)
    );
}

#[test]
fn lockfile_and_extension_entries_are_unique() {
    let locked = json!({ "id": "vendor.kit", "version": "1.0.0", "sha256": "b".repeat(64) });
    let lockfile = json!({ "schemaVersion": 1, "packages": [locked, locked] });
    assert_eq!(
        parse_lockfile(&bytes(&lockfile)),
        Err(PackageError::Duplicate)
    );

    let item = json!({ "id": "starter", "title": "Starter", "path": "content/starter.bas" });
    let extension = |templates: Value, themes: Value| {
        parse_extension(&bytes(&json!({
            "schemaVersion": 1, "id": "vendor.kit", "version": "1.0.0",
            "engines": { "macrovix": "^0.1.0" }, "permissions": [],
            "contributes": {
                "templates": templates, "snippets": [], "themes": themes, "workflows": []
            }
        })))
    };
    assert!(extension(json!([item]), json!([item])).is_ok());
    assert_eq!(
        extension(json!([item, item]), json!([])),
        Err(PackageError::Duplicate)
    );
}

#[test]
fn signed_bytes_are_canonical() {
    let parsed = parse_manifest(&bytes(&manifest())).unwrap();
    let listed = parse_checksums(&bytes(&files(&["content/b.bas", "content/a.bas"]))).unwrap();
    let payload = signing_payload(&parsed, &listed).unwrap();
    let digest = "a".repeat(64);
    let manifest_json = r#"{"dependencies":[{"id":"vendor.alpha","range":"~2.0.0-rc.1"},{"id":"vendor.zeta","range":"^1.0.0"}],"engine":">=0.1.0 <1.0.0","id":"vendor.kit","kind":"macro","permissions":["document.read","workspace.write"],"schemaVersion":1,"version":"1.2.3"}"#;
    let checksums_json = format!(
        r#"{{"files":[{{"path":"content/a.bas","sha256":"{digest}","size":1}},{{"path":"content/b.bas","sha256":"{digest}","size":1}}],"schemaVersion":1}}"#
    );
    let expected = format!("mvxpkg-signature-v1\n{manifest_json}\n{checksums_json}");
    assert_eq!(String::from_utf8(payload.clone()).unwrap(), expected);

    let mut reordered = parsed.clone();
    reordered.dependencies.reverse();
    reordered.permissions.reverse();
    assert_eq!(signing_payload(&reordered, &listed).unwrap(), payload);

    let mut changed = listed.clone();
    changed.files[0].size += 1;
    assert_ne!(signing_payload(&parsed, &changed).unwrap(), payload);

    let mut invalid = parsed;
    invalid.version = "x".to_string();
    assert_eq!(
        signing_payload(&invalid, &listed),
        Err(PackageError::InvalidVersion)
    );
}
