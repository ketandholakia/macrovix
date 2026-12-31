use super::*;
use macrovix_platform_core::WorkspaceTrust;
use macrovix_protocol::ai::{AiDiffHunk, AiDiffProposalStatus, ConsentDecision};
use macrovix_security::secrets::SecretValue;
use macrovix_workbench::{ProjectService, revision_token_from_bytes};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const KEY: &str = "vaulted-key-000001";
const SOURCE: &[u8] = b"Sub A()\r\n    x = 1\r\nEnd Sub\r\n";

struct Workspace(PathBuf);
impl Workspace {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("mvx-diff-{tag}-{nanos}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.bas"), SOURCE).unwrap();
        Self(root)
    }
    fn project(&self) -> ProjectService {
        ProjectService::new(self.0.clone())
    }
    fn read(&self) -> Vec<u8> {
        std::fs::read(self.0.join("a.bas")).unwrap()
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn redactor() -> Redactor {
    Redactor::new(vec![SecretValue::new(KEY).unwrap()])
}

fn hunk(start_line: u32, line_count: u32, replacement: &str) -> AiDiffHunk {
    AiDiffHunk {
        start_line,
        line_count,
        replacement: replacement.into(),
    }
}

fn request(path: &str, content: &[u8], hunks: Vec<AiDiffHunk>) -> PatchRequest {
    PatchRequest {
        target_path: path.into(),
        base_revision_token: revision_token_from_bytes(content),
        hunks,
        summary: "Change x".into(),
    }
}

fn propose(
    store: &mut ProposalStore,
    workspace: &Workspace,
    id: &str,
    request: PatchRequest,
) -> Result<Review, ProposalError> {
    store.propose(
        &workspace.project(),
        "ais_1",
        id,
        request,
        &redactor(),
        SystemTime::UNIX_EPOCH,
    )
}

fn change() -> PatchRequest {
    request("a.bas", SOURCE, vec![hunk(2, 1, "    x = 2")])
}

const SOON: Duration = Duration::from_secs(60);

#[test]
fn approved_proposal_is_applied_once_with_line_endings_kept() {
    let workspace = Workspace::new("apply");
    let mut store = ProposalStore::default();
    let review = propose(&mut store, &workspace, "p1", change()).unwrap();
    assert_eq!(review.after, "Sub A()\r\n    x = 2\r\nEnd Sub\r\n");
    assert_eq!(workspace.read(), SOURCE, "proposing writes nothing");
    let at = UNIX_EPOCH + SOON;
    store
        .decide("p1", ConsentDecision::Approved, &review.digest, at)
        .unwrap();
    assert_eq!(workspace.read(), SOURCE, "approving writes nothing");
    let project = workspace.project();
    let revision = store
        .apply("p1", &project, WorkspaceTrust::Trusted, at)
        .unwrap();
    assert_eq!(workspace.read(), review.after.as_bytes());
    assert_eq!(revision, revision_token_from_bytes(review.after.as_bytes()));
    assert_eq!(
        store.apply("p1", &project, WorkspaceTrust::Trusted, at),
        Err(ProposalError::WrongState)
    );
    assert_eq!(
        store.history().iter().map(|h| h.1).collect::<Vec<_>>(),
        [
            AiDiffProposalStatus::Proposed,
            AiDiffProposalStatus::Approved,
            AiDiffProposalStatus::Applied
        ]
    );
}

#[test]
fn apply_needs_the_reviewed_digest_approval_trust_and_freshness() {
    let workspace = Workspace::new("gates");
    let project = workspace.project();
    let at = UNIX_EPOCH + SOON;
    let mut store = ProposalStore::default();
    let review = propose(&mut store, &workspace, "p1", change()).unwrap();
    let apply = |store: &mut ProposalStore, id: &str, trust, at| {
        store.apply(id, &project, trust, at).unwrap_err()
    };
    let trusted = WorkspaceTrust::Trusted;
    assert_eq!(
        apply(&mut store, "p1", trusted, at),
        ProposalError::WrongState
    );
    assert_eq!(
        store.decide("p1", ConsentDecision::Approved, "other", at),
        Err(ProposalError::ReviewMismatch)
    );
    store
        .decide("p1", ConsentDecision::Approved, &review.digest, at)
        .unwrap();
    assert_eq!(
        apply(&mut store, "p1", WorkspaceTrust::Restricted, at),
        ProposalError::Untrusted
    );
    assert_eq!(
        apply(&mut store, "p1", trusted, UNIX_EPOCH + PROPOSAL_LIFETIME),
        ProposalError::Expired
    );

    let review = propose(&mut store, &workspace, "p2", change()).unwrap();
    store
        .decide("p2", ConsentDecision::Rejected, &review.digest, at)
        .unwrap();
    assert_eq!(
        apply(&mut store, "p2", trusted, at),
        ProposalError::WrongState
    );
    assert_eq!(workspace.read(), SOURCE);
}

#[test]
fn a_file_changed_after_review_is_not_overwritten() {
    let workspace = Workspace::new("stale");
    let at = UNIX_EPOCH + SOON;
    let mut store = ProposalStore::default();
    let review = propose(&mut store, &workspace, "p1", change()).unwrap();
    store
        .decide("p1", ConsentDecision::Approved, &review.digest, at)
        .unwrap();
    std::fs::write(workspace.0.join("a.bas"), "operator edit").unwrap();
    assert_eq!(
        store.apply("p1", &workspace.project(), WorkspaceTrust::Trusted, at),
        Err(ProposalError::Conflict)
    );
    assert_eq!(workspace.read(), b"operator edit");
    assert_eq!(store.status("p1"), Some(AiDiffProposalStatus::Conflict));
    assert_eq!(
        propose(&mut store, &workspace, "p2", change()),
        Err(ProposalError::Conflict)
    );
}

#[test]
fn unsafe_targets_content_and_hunks_are_refused() {
    let workspace = Workspace::new("refuse");
    for name in ["form.frm", "app.csproj", "secrets.txt"] {
        std::fs::write(workspace.0.join(name), SOURCE).unwrap();
    }
    let mut store = ProposalStore::default();
    let mut refused = |request| propose(&mut store, &workspace, "p", request).unwrap_err();
    let one = || vec![hunk(1, 1, "y")];
    for path in ["../a.bas", "C:/a.bas", "missing.bas", ".git/a.txt"] {
        assert_eq!(
            refused(request(path, SOURCE, one())),
            ProposalError::InvalidPath,
            "{path}"
        );
    }
    for path in ["form.frm", "app.csproj", "secrets.txt"] {
        assert_eq!(
            refused(request(path, SOURCE, one())),
            ProposalError::NotPatchable,
            "{path}"
        );
    }
    for text in [KEY, "k = [REDACTED]"] {
        assert_eq!(
            refused(request("a.bas", SOURCE, vec![hunk(1, 1, text)])),
            ProposalError::UnsafeContent
        );
    }
    for hunks in [
        vec![],
        vec![hunk(5, 0, "y")],
        vec![hunk(1, 4, "y")],
        vec![hunk(2, 2, "y"), hunk(3, 1, "z")],
        vec![hunk(1, 0, "y"), hunk(1, 0, "z")],
    ] {
        assert_eq!(
            refused(request("a.bas", SOURCE, hunks)),
            ProposalError::InvalidHunks
        );
    }
    assert_eq!(
        refused(request("a.bas", SOURCE, vec![hunk(1, 1, "Sub A()")])),
        ProposalError::NoChange
    );
    assert!(store.history().is_empty());
}

#[test]
fn arguments_parse_strictly_and_hunks_keep_bom_and_open_ends() {
    let token = revision_token_from_bytes(b"x");
    let json = format!(
        r#"{{"targetPath":"a.bas","baseRevisionToken":"{token}","summary":"s",
        "hunks":[{{"startLine":1,"lineCount":0,"replacement":"y"}}]}}"#
    );
    assert!(PatchRequest::from_arguments(&json).is_ok());
    let extra = json.replace("\"summary\"", "\"apply\":true,\"summary\"");
    assert_eq!(
        PatchRequest::from_arguments(&extra).unwrap_err(),
        ProposalError::Invalid
    );

    let workspace = Workspace::new("bom");
    for (id, before, hunks, after) in [
        ("p1", "\u{feff}a\nb", vec![hunk(1, 1, "z")], "\u{feff}z\nb"),
        ("p2", "a\nb", vec![hunk(2, 1, "z")], "a\nz"),
        ("p3", "a\nb", vec![hunk(3, 0, "c")], "a\nb\nc"),
        ("p4", "a\nb\n", vec![hunk(1, 1, "")], "b\n"),
    ] {
        std::fs::write(workspace.0.join("a.bas"), before).unwrap();
        let mut store = ProposalStore::default();
        let request = request("a.bas", before.as_bytes(), hunks);
        let review = propose(&mut store, &workspace, id, request).unwrap();
        assert_eq!(review.after, after, "{id}");
    }
}
