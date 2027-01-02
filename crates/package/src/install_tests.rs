use crate::{
    Approval, PackageError, PublisherKey, Repository, TrustStore, sign_package, write_archive,
};
use macrovix_database::Store;
use macrovix_protocol::package::PackagePermission;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);
const ENGINE: &str = "0.1.0";
const READ: &str = r#""workspace.read""#;

struct Lab {
    folder: PathBuf,
    store: Store,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn key(byte: u8) -> PublisherKey {
    PublisherKey::from_seed(&[byte; 32])
}

impl Lab {
    /// A temporary database and package folder that trust publishers 1 and 2.
    async fn new() -> Self {
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "macrovix-install-{}-{sequence}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let store = Store::open(&folder.join("store.sqlite3")).await.unwrap();
        TrustStore::change(&folder.join("trust.json"), |trusted| {
            trusted.trust("One", &key(1).public_key())?;
            trusted.trust("Two", &key(2).public_key())
        })
        .unwrap();
        Self { folder, store }
    }

    fn root(&self) -> PathBuf {
        self.folder.join("packages")
    }

    fn repository(&self) -> Repository<'_> {
        Repository::new(
            &self.store,
            self.root(),
            self.folder.join("trust.json"),
            ENGINE,
        )
    }

    async fn install(&self, archive: &[u8]) -> Result<(), PackageError> {
        let approval = Approval {
            permissions: vec![
                PackagePermission::WorkspaceRead,
                PackagePermission::WorkspaceWrite,
            ],
            publisher_key: None,
        };
        self.repository()
            .install(archive, &approval, 1)
            .await
            .map(|_| ())
    }

    async fn versions(&self) -> Vec<(String, String, Option<String>)> {
        self.repository()
            .installed()
            .await
            .unwrap()
            .into_iter()
            .map(|found| (found.id, found.version, found.previous_version))
            .collect()
    }

    /// Names in the package folder, without the lock.
    fn files(&self) -> usize {
        std::fs::read_dir(self.root())
            .unwrap()
            .filter(|entry| entry.as_ref().unwrap().file_name() != ".lock")
            .count()
    }
}

struct Spec {
    id: &'static str,
    version: &'static str,
    kind: &'static str,
    engine: &'static str,
    dependencies: &'static str,
    permissions: &'static str,
    publisher: u8,
    files: Vec<(&'static str, String)>,
}

fn spec(id: &'static str, version: &'static str) -> Spec {
    Spec {
        id,
        version,
        kind: "macro",
        engine: ">=0.1.0",
        dependencies: "",
        permissions: "",
        publisher: 1,
        files: vec![("content/src/main.bas", format!("' {id} {version}"))],
    }
}

impl Spec {
    fn build(&self) -> Vec<u8> {
        let manifest = format!(
            r#"{{"schemaVersion":1,"id":"{}","version":"{}","kind":"{}","engine":"{}","dependencies":[{}],"permissions":[{}]}}"#,
            self.id, self.version, self.kind, self.engine, self.dependencies, self.permissions
        );
        let manifest = crate::parse_manifest(manifest.as_bytes()).unwrap();
        let files: Vec<(String, Vec<u8>)> = self
            .files
            .iter()
            .map(|(path, text)| (path.to_string(), text.clone().into_bytes()))
            .collect();
        let unsigned = write_archive(&manifest, &files, None).unwrap();
        sign_package(&unsigned, &key(self.publisher)).unwrap()
    }
}

fn needs(id: &str, version: &'static str, range: &str) -> Vec<u8> {
    let dependency = format!(r#"{{"id":"{id}","range":"{range}"}}"#);
    Spec {
        dependencies: dependency.leak(),
        ..spec("vendor.app", version)
    }
    .build()
}

#[tokio::test]
async fn installing_records_files_lockfile_and_audit() {
    let lab = Lab::new().await;
    let archive = spec("vendor.kit", "1.0.0").build();
    let plan = lab.repository().plan(&archive).await.unwrap();
    assert!(!lab.root().exists(), "planning writes nothing");
    assert_eq!(plan.replaces, None);
    lab.install(&archive).await.unwrap();

    let content = lab.repository().content_path(&plan.sha256);
    assert_eq!(
        std::fs::read_to_string(content.join("content/src/main.bas")).unwrap(),
        "' vendor.kit 1.0.0"
    );
    assert_eq!(
        std::fs::read(lab.repository().archive_path(&plan.sha256)).unwrap(),
        archive
    );
    let installed = lab.repository().installed().await.unwrap();
    assert!(!installed[0].damaged && !installed[0].enabled);
    let lockfile = lab.repository().lockfile().await.unwrap();
    assert_eq!(lockfile.packages[0].sha256, plan.sha256);
    let lockfile = serde_json::to_vec(&lockfile).unwrap();
    assert!(crate::parse_lockfile(&lockfile).is_ok());
    let events = lab.store.package_events("vendor.kit").await.unwrap();
    assert_eq!(events[0].action, "installed");
    assert_eq!(
        lab.install(&archive).await,
        Err(PackageError::AlreadyInstalled)
    );
}

#[tokio::test]
async fn refused_packages_leave_nothing_behind() {
    let lab = Lab::new().await;
    let stranger = Spec {
        publisher: 9,
        ..spec("vendor.kit", "1.0.0")
    };
    let future = Spec {
        engine: ">=2.0.0",
        ..spec("vendor.kit", "1.0.0")
    };
    let greedy = Spec {
        permissions: r#""document.write""#,
        ..spec("vendor.kit", "1.0.0")
    };
    for (archive, reason) in [
        (stranger.build(), PackageError::UnknownPublisher),
        (future.build(), PackageError::EngineMismatch),
        (greedy.build(), PackageError::PermissionsNotGranted),
        (
            needs("vendor.lib", "1.0.0", "^1.0.0"),
            PackageError::MissingDependency,
        ),
        (b"not a package".to_vec(), PackageError::InvalidArchive),
    ] {
        assert_eq!(lab.install(&archive).await, Err(reason));
    }
    assert_eq!(lab.files(), 0);
    assert!(lab.versions().await.is_empty());
}

#[tokio::test]
async fn an_upgrade_keeps_one_previous_version_and_only_moves_forward() {
    let lab = Lab::new().await;
    for version in ["1.0.0", "1.1.0", "2.0.0"] {
        lab.install(&spec("vendor.kit", version).build())
            .await
            .unwrap();
    }
    assert_eq!(
        lab.versions().await,
        [(
            "vendor.kit".into(),
            "2.0.0".into(),
            Some("1.1.0".to_string())
        )]
    );
    // Two archives and two folders: 1.0.0 is gone.
    assert_eq!(lab.files(), 4);
    assert_eq!(
        lab.install(&spec("vendor.kit", "1.5.0").build()).await,
        Err(PackageError::NotNewer)
    );
    let theme = Spec {
        kind: "theme",
        ..spec("vendor.kit", "3.0.0")
    };
    assert_eq!(
        lab.install(&theme.build()).await,
        Err(PackageError::KindChanged)
    );
}

#[tokio::test]
async fn a_new_publisher_or_permission_needs_the_operator() {
    let lab = Lab::new().await;
    let first = Spec {
        permissions: READ,
        ..spec("vendor.kit", "1.0.0")
    };
    lab.install(&first.build()).await.unwrap();
    let other = Spec {
        publisher: 2,
        permissions: r#""workspace.read","workspace.write""#,
        ..spec("vendor.kit", "1.1.0")
    }
    .build();
    let plan = lab.repository().plan(&other).await.unwrap();
    assert_eq!(plan.previous_publisher_key, Some(key(1).public_key()));
    assert_eq!(plan.new_permissions, [PackagePermission::WorkspaceWrite]);
    assert_eq!(
        lab.install(&other).await,
        Err(PackageError::PublisherChanged)
    );

    let mut approval = Approval {
        permissions: plan.permissions.clone(),
        publisher_key: Some(key(1).public_key()),
    };
    // Agreeing to some other key is not agreeing to this one.
    let refused = lab.repository().install(&other, &approval, 2).await;
    assert_eq!(refused.unwrap_err(), PackageError::PublisherChanged);
    approval.publisher_key = Some(key(2).public_key());
    lab.repository()
        .install(&other, &approval, 2)
        .await
        .unwrap();
    let actions: Vec<String> = lab
        .store
        .package_events("vendor.kit")
        .await
        .unwrap()
        .into_iter()
        .map(|event| event.action)
        .collect();
    assert_eq!(actions, ["installed", "publisherChanged", "upgraded"]);
}

#[tokio::test]
async fn dependents_hold_their_dependencies_in_place() {
    let lab = Lab::new().await;
    lab.install(&spec("vendor.lib", "1.0.0").build())
        .await
        .unwrap();
    lab.install(&needs("vendor.lib", "1.0.0", "^1.0.0"))
        .await
        .unwrap();
    assert_eq!(
        lab.repository().remove("vendor.lib", 2).await,
        Err(PackageError::RequiredByOthers)
    );
    assert_eq!(
        lab.install(&spec("vendor.lib", "2.0.0").build()).await,
        Err(PackageError::RequiredByOthers)
    );
    let loops = Spec {
        dependencies: r#"{"id":"vendor.app","range":"^1.0.0"}"#,
        ..spec("vendor.lib", "1.2.0")
    };
    assert_eq!(
        lab.install(&loops.build()).await,
        Err(PackageError::DependencyCycle)
    );
    lab.repository().remove("vendor.app", 3).await.unwrap();
    lab.repository().remove("vendor.lib", 4).await.unwrap();
    assert_eq!(lab.files(), 0);
    let events = lab.store.package_events("vendor.lib").await.unwrap();
    assert_eq!(events.last().unwrap().action, "removed");
    assert_eq!(
        lab.repository().remove("vendor.lib", 5).await,
        Err(PackageError::NotInstalled)
    );
}

#[tokio::test]
async fn rollback_verifies_the_previous_version_again() {
    let lab = Lab::new().await;
    let old = spec("vendor.kit", "1.0.0").build();
    let old_sha = lab.repository().plan(&old).await.unwrap().sha256;
    lab.install(&old).await.unwrap();
    assert_eq!(
        lab.repository().roll_back("vendor.kit", 2).await,
        Err(PackageError::NoPreviousVersion)
    );
    lab.install(&spec("vendor.kit", "2.0.0").build())
        .await
        .unwrap();

    // Edited content is replaced from the verified archive.
    let main = lab
        .repository()
        .content_path(&old_sha)
        .join("content/src/main.bas");
    std::fs::write(&main, "edited").unwrap();
    assert_eq!(
        lab.repository().roll_back("vendor.kit", 3).await,
        Ok("1.0.0".to_string())
    );
    assert_eq!(
        std::fs::read_to_string(&main).unwrap(),
        "' vendor.kit 1.0.0"
    );
    assert_eq!(
        lab.versions().await,
        [(
            "vendor.kit".into(),
            "1.0.0".into(),
            Some("2.0.0".to_string())
        )]
    );

    // A changed archive is refused and the active version stays.
    let newer = spec("vendor.kit", "2.0.0").build();
    let newer_sha = lab
        .store
        .package_versions()
        .await
        .unwrap()
        .into_iter()
        .find(|row| !row.active)
        .unwrap()
        .sha256;
    let stored = lab.repository().archive_path(&newer_sha);
    std::fs::write(&stored, b"replaced").unwrap();
    assert_eq!(
        lab.repository().roll_back("vendor.kit", 4).await,
        Err(PackageError::ContentMismatch)
    );

    std::fs::write(&stored, newer).unwrap();
    TrustStore::change(&lab.folder.join("trust.json"), |trusted| {
        trusted.revoke(&key(1).public_key())
    })
    .unwrap();
    assert_eq!(
        lab.repository().roll_back("vendor.kit", 5).await,
        Err(PackageError::RevokedPublisher)
    );
    assert_eq!(lab.versions().await[0].1, "1.0.0");
}

#[tokio::test]
async fn an_interrupted_change_is_cleared_and_damage_is_reported() {
    let lab = Lab::new().await;
    lab.install(&spec("vendor.kit", "1.0.0").build())
        .await
        .unwrap();
    let orphan = "c".repeat(64);
    std::fs::create_dir_all(lab.root().join("staging/content-tree")).unwrap();
    std::fs::create_dir_all(lab.root().join(&orphan).join("content")).unwrap();
    std::fs::write(lab.root().join(format!("{orphan}.mvxpkg")), b"half").unwrap();
    std::fs::write(lab.root().join("notes.txt"), b"not ours").unwrap();
    lab.repository().recover().await.unwrap();
    // The package's archive and folder, and the file the installer did not make.
    assert_eq!(lab.files(), 3);

    let sha = lab.repository().lockfile().await.unwrap().packages[0]
        .sha256
        .clone();
    std::fs::remove_file(
        lab.repository()
            .content_path(&sha)
            .join("content/src/main.bas"),
    )
    .unwrap();
    assert!(lab.repository().installed().await.unwrap()[0].damaged);
}

#[tokio::test]
async fn nothing_is_deleted_without_the_database_or_the_lock() {
    use std::os::windows::fs::OpenOptionsExt;
    let lab = Lab::new().await;
    lab.install(&spec("vendor.kit", "1.0.0").build())
        .await
        .unwrap();
    let held = std::fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(lab.root().join(".lock"))
        .unwrap();
    assert_eq!(lab.repository().recover().await, Err(PackageError::Busy));
    drop(held);
    lab.store.clone().close().await;
    assert_eq!(
        lab.repository().recover().await,
        Err(PackageError::StorageUnavailable)
    );
    assert_eq!(lab.files(), 2);
}

#[tokio::test]
async fn an_extension_must_describe_its_own_package() {
    let lab = Lab::new().await;
    let extension = |id: &str, path: &str| Spec {
        kind: "extension",
        files: vec![
            (
                "content/extension.json",
                format!(
                    r#"{{"schemaVersion":1,"id":"{id}","version":"1.0.0","engines":{{"macrovix":">=0.1.0"}},"permissions":[],"contributes":{{"templates":[{{"id":"t","title":"T","path":"{path}"}}],"snippets":[],"themes":[],"workflows":[]}}}}"#
                ),
            ),
            ("content/t.txt", "template".to_string()),
        ],
        ..spec("vendor.ext", "1.0.0")
    };
    for wrong in [
        extension("vendor.other", "content/t.txt"),
        extension("vendor.ext", "content/missing.txt"),
    ] {
        assert_eq!(
            lab.install(&wrong.build()).await,
            Err(PackageError::ExtensionMismatch)
        );
    }
    lab.install(&extension("vendor.ext", "content/t.txt").build())
        .await
        .unwrap();
}
