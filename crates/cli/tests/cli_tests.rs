//! Runs the built `macrovix` against a temporary data folder.

use std::path::PathBuf;
use std::process::Command;

struct Lab(PathBuf);

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Lab {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("macrovix-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("data")).unwrap();
        Self(folder)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_string()
    }

    fn run(&self, arguments: &[&str]) -> (i32, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_macrovix"))
            .args(["--data", &self.path("data")])
            .args(arguments)
            .output()
            .unwrap();
        let text = [output.stdout, output.stderr].concat();
        (
            output.status.code().unwrap(),
            String::from_utf8(text).unwrap(),
        )
    }

    fn ok(&self, arguments: &[&str]) -> String {
        let (code, text) = self.run(arguments);
        assert_eq!(code, 0, "{arguments:?}: {text}");
        text
    }

    /// Packs and signs one version, and returns the signed package's path.
    fn package(&self, version: &str, key: &str) -> String {
        let source = self.0.join(format!("source-{version}"));
        std::fs::create_dir_all(source.join("content")).unwrap();
        let manifest = format!(
            r#"{{"schemaVersion":1,"id":"vendor.kit","version":"{version}","kind":"macro","engine":">=0.1.0","dependencies":[],"permissions":["workspace.read"]}}"#
        );
        std::fs::write(source.join("manifest.json"), manifest).unwrap();
        std::fs::write(source.join("content/main.bas"), version).unwrap();
        let unsigned = self.path(&format!("{version}.unsigned"));
        let signed = self.path(&format!("{version}.mvxpkg"));
        self.ok(&["pack", source.to_str().unwrap(), &unsigned]);
        self.ok(&["sign", &unsigned, key, &signed]);
        signed
    }

    fn keygen(&self) -> (String, String) {
        let file = self.path("publisher.key");
        let text = self.ok(&["keygen", &file]);
        let public = text.lines().next().unwrap();
        (
            file,
            public.strip_prefix("Public key: ").unwrap().to_string(),
        )
    }
}

#[test]
fn a_package_goes_from_source_to_installed_and_back() {
    let lab = Lab::new("round");
    let (key, public) = lab.keygen();
    let first = lab.package("1.0.0", &key);

    // Nothing is trusted or granted by default.
    assert_eq!(lab.run(&["verify", &first]).0, 4);
    lab.ok(&["trust", "add", "Vendor", &public]);
    assert!(lab.ok(&["verify", &first]).contains("publisher: Vendor"));
    let (code, text) = lab.run(&["install", &first]);
    assert_eq!(code, 4);
    assert!(text.contains("workspace.read"), "{text}");
    assert_eq!(lab.ok(&["list"]), "");

    lab.ok(&["install", &first, "--grant", "workspace.read"]);
    let second = lab.package("2.0.0", &key);
    lab.ok(&["install", &second, "--grant", "workspace.read"]);
    assert!(
        lab.ok(&["list"])
            .contains("vendor.kit 2.0.0  previous: 1.0.0")
    );
    assert!(lab.ok(&["lock"]).contains("\"version\": \"2.0.0\""));
    assert!(lab.ok(&["rollback", "vendor.kit"]).contains("1.0.0"));
    lab.ok(&["remove", "vendor.kit"]);
    assert_eq!(lab.run(&["remove", "vendor.kit"]).0, 5);

    lab.ok(&["trust", "revoke", &public]);
    assert!(lab.ok(&["trust", "list"]).contains("REVOKED"));
    assert_eq!(lab.run(&["verify", &first]).0, 4);
}

#[test]
fn bad_input_and_unavailable_state_have_their_own_exit_codes() {
    let lab = Lab::new("codes");
    for arguments in [
        &["unknown"][..],
        &["install"],
        &["verify", "no-such-file"],
        &["trust", "add", "Vendor", "not-a-key"],
        &["install", "x", "--grant", "everything"],
    ] {
        assert_eq!(lab.run(arguments).0, 2, "{arguments:?}");
    }
    // Neither an existing file nor the data folder takes a key.
    let (key, _) = lab.keygen();
    let before = std::fs::read(&key).unwrap();
    assert_eq!(lab.run(&["keygen", &key]).0, 2);
    assert_eq!(std::fs::read(&key).unwrap(), before);
    assert_eq!(lab.run(&["keygen", &lab.path("data/other.key")]).0, 2);

    std::fs::write(lab.path("data/trusted-publishers.json"), "damaged").unwrap();
    assert_eq!(lab.run(&["trust", "list"]).0, 3);
}
