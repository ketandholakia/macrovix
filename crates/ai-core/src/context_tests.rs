use super::*;
use macrovix_protocol::ai::ConsentDecision;
use macrovix_security::secrets::SecretValue;
use macrovix_workbench::git::GitDiff;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const KEY: &str = "vaulted-key-000001";

fn redactor() -> Redactor {
    Redactor::new(vec![SecretValue::new(KEY).unwrap()])
}

/// A workspace under the temp directory, removed on drop.
struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mvx-ctx-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join("ws/.git")).unwrap();
        Self(root)
    }
    fn root(&self) -> PathBuf {
        self.0.join("ws")
    }
    fn write(&self, relative: &str, content: &[u8]) {
        std::fs::write(self.root().join(relative), content).unwrap();
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add(builder: &mut ContextBuilder, root: &Path, path: &str) -> Result<(), ContextError> {
    builder.add_project_file(root, path, Sensitivity::Refuse)
}

#[test]
fn files_are_redacted_labelled_and_contract_conformant() {
    let workspace = Workspace::new();
    workspace.write(
        "a.bas",
        format!("x = \"{KEY}\"\nPassword = \"hunter2\"\nSub A()\nEnd Sub\n").as_bytes(),
    );
    let redactor = redactor();
    let mut builder = ContextBuilder::new("ais_1", "ctx_1", &redactor).unwrap();
    add(&mut builder, &workspace.root(), "a.bas").unwrap();
    let preview = builder.preview();
    let content = &preview.entries()[0].content;
    assert!(
        !content.contains(KEY) && !content.contains("hunter2"),
        "{content}"
    );
    assert!(content.contains("Sub A()"));
    let item = &preview.pack().items[0];
    assert!(item.redacted);
    assert_eq!(item.provenance, "projectFile");
    assert_eq!(item.byte_count as usize, content.len());
    assert!(preview.pack().requires_consent);
    let value = serde_json::to_value(preview.pack()).unwrap();
    macrovix_protocol::ai::check_ai_value("ContextPack", &value).unwrap();
}

#[test]
fn paths_outside_policy_are_refused() {
    let workspace = Workspace::new();
    std::fs::write(workspace.0.join("outside.txt"), "x").unwrap();
    workspace.write(".git/config", b"url=x");
    workspace.write(".env", b"A=1");
    workspace.write("bin.dat", &[0, 159, 146]);
    workspace.write("big.txt", &vec![b'a'; 2 * 1024 * 1024 + 1]);
    let redactor = redactor();
    let mut builder = ContextBuilder::new("s", "c", &redactor).unwrap();
    let root = workspace.root();
    for bad in [
        "../outside.txt",
        "a\\b",
        "C:/Windows/win.ini",
        "/etc/passwd",
        ".git/config",
        ".GIT./config",
        "missing.txt",
    ] {
        assert_eq!(
            add(&mut builder, &root, bad),
            Err(ContextError::InvalidPath),
            "{bad}"
        );
    }
    assert_eq!(
        add(&mut builder, &root, ".env"),
        Err(ContextError::SensitivePath)
    );
    assert_eq!(
        add(&mut builder, &root, "bin.dat"),
        Err(ContextError::NotText)
    );
    assert_eq!(
        add(&mut builder, &root, "big.txt"),
        Err(ContextError::SourceTooLarge)
    );
    assert!(builder.preview().entries().is_empty());

    let mut approved = ContextBuilder::new("s", "c", &redactor).unwrap();
    approved
        .add_project_file(&root, ".env", Sensitivity::ApprovedByOperator)
        .unwrap();
}

#[test]
fn pack_is_bounded_and_says_when_it_truncated() {
    let redactor = redactor();
    let mut builder = ContextBuilder::new("s", "c", &redactor).unwrap();
    let large = "é".repeat(MAX_ITEM_BYTES);
    let mut full = false;
    for _ in 0..8 {
        match builder.add_editor_selection("a.bas", &large, Sensitivity::Refuse) {
            Ok(()) => {}
            Err(error) => {
                assert_eq!(error, ContextError::PackFull);
                full = true;
            }
        }
    }
    let preview = builder.preview();
    assert!(full && preview.pack().truncated);
    assert!(preview.pack().total_bytes as usize <= MAX_PACK_BYTES);
    assert!(
        preview
            .entries()
            .iter()
            .all(|e| e.content.len() <= MAX_ITEM_BYTES)
    );

    let mut many = ContextBuilder::new("s", "c", &redactor).unwrap();
    for _ in 0..MAX_CONTEXT_ITEMS {
        many.add_editor_selection("a.bas", "x", Sensitivity::Refuse)
            .unwrap();
    }
    assert_eq!(
        many.add_editor_selection("a.bas", "x", Sensitivity::Refuse),
        Err(ContextError::PackFull)
    );
}

#[test]
fn consent_is_bound_to_what_was_shown() {
    let redactor = redactor();
    let build = |text: &str| {
        let mut builder = ContextBuilder::new("s", "c", &redactor).unwrap();
        builder
            .add_editor_selection("a.bas", text, Sensitivity::Refuse)
            .unwrap();
        builder.preview()
    };
    let shown = build("one").digest().to_string();
    assert_eq!(
        build("two")
            .decide(ConsentDecision::Approved, &shown)
            .unwrap_err(),
        ContextError::PreviewMismatch
    );
    assert_eq!(
        build("one")
            .decide(ConsentDecision::Rejected, &shown)
            .unwrap_err(),
        ContextError::Rejected
    );
    let approved = build("one")
        .decide(ConsentDecision::Approved, &shown)
        .unwrap();
    assert_eq!(approved.entries()[0].content, "one");
}

#[test]
fn diff_sections_for_sensitive_files_are_withheld() {
    let section = |name: &str| format!("diff --git a/{name} b/{name}\n+value-of-{name}\n");
    let diff = GitDiff {
        staged: section("a.bas") + &section(".env") + &section("b.bas"),
        unstaged: section("keys/server.pem") + "diff --git \"a/x y\" \"b/x y\"\n+q\n",
        recovery_required: false,
        mutation_snapshot: None,
    };
    let redactor = redactor();
    let mut builder = ContextBuilder::new("s", "c", &redactor).unwrap();
    assert_eq!(builder.add_git_diff(&diff), Ok(3));
    let preview = builder.preview();
    assert_eq!(preview.entries().len(), 1);
    let content = &preview.entries()[0].content;
    assert!(content.contains("value-of-a.bas") && content.contains("value-of-b.bas"));
    assert!(!content.contains("value-of-.env") && !content.contains("server.pem"));
}

#[test]
fn diagnostics_come_from_the_parser() {
    let workspace = Workspace::new();
    workspace.write("bad.bas", b"Sub A(\n");
    workspace.write("good.bas", b"Sub A()\nEnd Sub\n");
    let redactor = redactor();
    let mut builder = ContextBuilder::new("s", "c", &redactor).unwrap();
    assert_eq!(
        builder.add_diagnostics(&workspace.root(), "good.bas"),
        Ok(false)
    );
    assert_eq!(
        builder.add_diagnostics(&workspace.root(), "bad.bas"),
        Ok(true)
    );
    assert_eq!(builder.preview().pack().items[0].provenance, "diagnostics");
}

#[test]
fn content_patterns_redact_secrets_but_keep_ordinary_code() {
    let redactor = redactor();
    for secret in [
        "API_KEY=abc123def456",
        "\"apiKey\": \"plainvalue\"",
        "{\"token\": \"abc123def456\", \"password\": \"plainvalue\"}",
        "Server=x;Pwd=p4ssw0rd;",
        "Authorization: Bearer abcdefgh12345",
        "k = sk-abcdefghijklmnop1234",
        "-----BEGIN RSA PRIVATE KEY-----\nMIIEsecretbody\n-----END RSA PRIVATE KEY-----",
        r"C:\Users\someone\file.txt",
        "/home/someone/x",
    ] {
        let (clean, changed) = redactor.for_context(secret);
        assert!(
            changed && clean.contains("[REDACTED]"),
            "{secret} -> {clean}"
        );
        for leaked in [
            "abc123def456",
            "plainvalue",
            "p4ssw0rd",
            "abcdefgh12345",
            "ijklmnop",
            "MIIEsecretbody",
            "someone",
        ] {
            assert!(!clean.contains(leaked), "{clean}");
        }
    }
    for code in [
        "token = NextToken()",
        "Dim password As String",
        "If secretCount = 0 Then",
        "Set shape = ActiveLayer.CreateRectangle(0, 0, 1, 1)\r\n",
    ] {
        assert_eq!(redactor.for_context(code), (code.to_string(), false));
    }
}
