//! `macrovix`: packages from the command line, over the same services Studio
//! uses (ADR-068). Every approval is an explicit argument; nothing prompts.

use macrovix_database::Store;
use macrovix_package::{
    Approval, InstallPlan, MAX_ARCHIVE_BYTES, PackageError, PublisherKey, Repository, TrustStore,
    pack_directory, sign_package, verify_package,
};
use macrovix_protocol::package::PackagePermission;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "Usage: macrovix [--data <folder>] <command>

  keygen <key-file>                      make a publisher key; prints the public key
  pack <folder> <package>                pack manifest.json and content/
  sign <package> <key-file> <signed>     sign a package
  verify <package>                       check a package against trusted publishers
  trust add <name> <public-key>          trust a publisher
  trust revoke <public-key>              stop trusting a publisher
  trust list
  install <package> [--grant <permission>]... [--accept-publisher <public-key>]
  list
  rollback <id>                          return to the previous version
  remove <id>
  lock                                   print the lockfile

Exit codes: 0 done, 2 invalid input, 3 unavailable, 4 denied, 5 failed.";

// The exit codes of SRS.md. No command here ends with an unknown outcome (6).
const INVALID: u8 = 2;
const UNAVAILABLE: u8 = 3;
const DENIED: u8 = 4;
const FAILED: u8 = 5;

struct Failure {
    code: u8,
    message: String,
}

impl Failure {
    fn new(code: u8, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<PackageError> for Failure {
    fn from(error: PackageError) -> Self {
        use PackageError as E;
        let code = match error {
            E::Unsigned
            | E::BadSignature
            | E::UnknownPublisher
            | E::RevokedPublisher
            | E::PermissionsNotGranted
            | E::PublisherChanged => DENIED,
            E::Busy | E::StorageUnavailable | E::TrustStoreUnavailable | E::EngineMismatch => {
                UNAVAILABLE
            }
            E::TooLarge
            | E::Malformed
            | E::InvalidId
            | E::InvalidVersion
            | E::InvalidRange
            | E::InvalidPath
            | E::Duplicate
            | E::SelfDependency
            | E::ContentTooLarge
            | E::InvalidArchive
            | E::InvalidPublisher => INVALID,
            E::ContentMismatch
            | E::SourceRefused
            | E::ExtensionMismatch
            | E::AlreadyInstalled
            | E::NotNewer
            | E::KindChanged
            | E::MissingDependency
            | E::DependencyCycle
            | E::RequiredByOthers
            | E::NotInstalled
            | E::NoPreviousVersion => FAILED,
        };
        Self::new(code, error.to_string())
    }
}

/// The folder Studio uses, so that both see the same packages.
fn default_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("com.macrovix.studio"))
}

fn read_limited(path: &str, limit: usize) -> Result<Vec<u8>, Failure> {
    let unreadable = |_| Failure::new(INVALID, format!("Cannot read {path}."));
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(unreadable)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > limit {
        return Err(PackageError::TooLarge.into());
    }
    Ok(bytes)
}

/// Never replaces an existing file.
fn write_new(path: &str, bytes: &[u8]) -> Result<(), Failure> {
    let written = File::create_new(path).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    written.map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => {
            Failure::new(INVALID, format!("{path} already exists."))
        }
        _ => Failure::new(FAILED, format!("Cannot write {path}.")),
    })
}

/// The application data folder is no place for a signing key.
fn inside(path: &str, data: &Path) -> bool {
    let parent = Path::new(path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    match (parent.canonicalize(), data.canonicalize()) {
        (Ok(parent), Ok(data)) => parent.starts_with(data),
        _ => false,
    }
}

fn read_key(path: &str) -> Result<PublisherKey, Failure> {
    let bytes = read_limited(path, 128)?;
    std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| PublisherKey::from_secret_hex(text.trim()))
        .ok_or_else(|| Failure::new(INVALID, "The key file does not hold a publisher key."))
}

fn permission_names(permissions: &[PackagePermission]) -> String {
    let names: Vec<String> = permissions
        .iter()
        .filter_map(|permission| serde_json::to_value(permission).ok())
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect();
    if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    }
}

fn describe(plan: &InstallPlan) -> String {
    let mut text = format!(
        "{} {}\npublisher: {} ({})\npermissions: {}",
        plan.id,
        plan.version,
        plan.publisher.name,
        plan.publisher.public_key,
        permission_names(&plan.permissions),
    );
    if let Some(replaces) = &plan.replaces {
        text += &format!(
            "\nreplaces: {replaces}\nnew permissions: {}",
            permission_names(&plan.new_permissions)
        );
    }
    if let Some(previous) = &plan.previous_publisher_key {
        text += &format!("\nTHE PUBLISHER CHANGED. Previous key: {previous}");
    }
    text
}

fn approval(options: &[&str]) -> Result<Approval, Failure> {
    let mut approval = Approval::default();
    for pair in options.chunks(2) {
        match pair {
            ["--grant", name] => {
                let permission = serde_json::from_value(serde_json::Value::from(*name))
                    .map_err(|_| Failure::new(INVALID, "Unknown permission."))?;
                approval.permissions.push(permission);
            }
            ["--accept-publisher", key] => approval.publisher_key = Some(key.to_string()),
            _ => return Err(Failure::new(INVALID, USAGE)),
        }
    }
    Ok(approval)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(1)
}

/// The commands that need the installed packages, and so the database.
async fn installed_command(data: &Path, command: &[&str]) -> Result<String, Failure> {
    let store = Store::open(&data.join("studio.sqlite3"))
        .await
        .map_err(|_| Failure::new(UNAVAILABLE, "The database could not be opened."))?;
    let repository = Repository::new(
        &store,
        data.join("packages"),
        data.join("trusted-publishers.json"),
        env!("CARGO_PKG_VERSION"),
    );
    let output = match command {
        ["install", package, options @ ..] => {
            let approval = approval(options)?;
            let archive = read_limited(package, MAX_ARCHIVE_BYTES)?;
            let plan = repository.plan(&archive).await?;
            match repository.install(&archive, &approval, now_ms()).await {
                Ok(done) => format!("Installed\n{}", describe(&done)),
                Err(error) => {
                    let mut failure = Failure::from(error);
                    if failure.code == DENIED {
                        failure.message = format!("{}\n{}", failure.message, describe(&plan));
                    }
                    return Err(failure);
                }
            }
        }
        ["list"] => {
            let lines: Vec<String> = repository
                .installed()
                .await?
                .into_iter()
                .map(|package| {
                    let previous = package.previous_version.as_deref().unwrap_or("none");
                    let damaged = if package.damaged { "  DAMAGED" } else { "" };
                    format!(
                        "{} {}  previous: {previous}  permissions: {}{damaged}",
                        package.id,
                        package.version,
                        permission_names(&package.permissions)
                    )
                })
                .collect();
            lines.join("\n")
        }
        ["rollback", id] => {
            let version = repository.roll_back(id, now_ms()).await?;
            format!("{id} is now {version}.")
        }
        ["remove", id] => {
            repository.remove(id, now_ms()).await?;
            format!("Removed {id}.")
        }
        ["lock"] => serde_json::to_string_pretty(&repository.lockfile().await?)
            .map_err(|_| Failure::new(FAILED, "The lockfile could not be written."))?,
        _ => return Err(Failure::new(INVALID, USAGE)),
    };
    Ok(output)
}

async fn run(arguments: &[&str]) -> Result<String, Failure> {
    let (data, command) = match arguments {
        ["--data", folder, command @ ..] => (Some(PathBuf::from(folder)), command),
        command => (default_data(), command),
    };
    let data = || {
        let data = data
            .clone()
            .ok_or_else(|| Failure::new(UNAVAILABLE, "LOCALAPPDATA is not set."))?;
        std::fs::create_dir_all(&data)
            .map_err(|_| Failure::new(UNAVAILABLE, "The data folder could not be made."))?;
        Ok::<_, Failure>(data)
    };
    match command {
        ["help" | "--help"] => Ok(USAGE.to_string()),
        ["keygen", path] => {
            if inside(path, &data()?) {
                return Err(Failure::new(
                    INVALID,
                    "Keep the key outside the application data folder.",
                ));
            }
            let key = PublisherKey::generate()?;
            write_new(path, key.secret_hex().as_bytes())?;
            Ok(format!(
                "Public key: {}\nKeep {path} secret and backed up. It is not encrypted.",
                key.public_key()
            ))
        }
        ["pack", folder, package] => {
            write_new(package, &pack_directory(Path::new(folder))?)?;
            Ok(format!("Packed {package}. It is not signed."))
        }
        ["sign", package, key, signed] => {
            let archive = read_limited(package, MAX_ARCHIVE_BYTES)?;
            write_new(signed, &sign_package(&archive, &read_key(key)?)?)?;
            Ok(format!("Signed {signed}."))
        }
        ["verify", package] => {
            let archive = read_limited(package, MAX_ARCHIVE_BYTES)?;
            let trusted = TrustStore::load(&data()?.join("trusted-publishers.json"))?;
            let (package, publisher) = verify_package(&archive, &trusted)?;
            Ok(format!(
                "{} {}\npublisher: {}\npermissions: {}",
                package.manifest.id,
                package.manifest.version,
                publisher.name,
                permission_names(&package.manifest.permissions)
            ))
        }
        ["trust", "add", name, key] => {
            TrustStore::change(&data()?.join("trusted-publishers.json"), |trusted| {
                trusted.trust(name, key)
            })?;
            Ok(format!("Trusted {name}."))
        }
        ["trust", "revoke", key] => {
            TrustStore::change(&data()?.join("trusted-publishers.json"), |trusted| {
                trusted.revoke(key)
            })?;
            Ok("Revoked.".to_string())
        }
        ["trust", "list"] => {
            let trusted = TrustStore::load(&data()?.join("trusted-publishers.json"))?;
            let lines: Vec<String> = trusted
                .publishers()
                .iter()
                .map(|publisher| {
                    let revoked = if publisher.revoked { "  REVOKED" } else { "" };
                    format!("{}  {}{revoked}", publisher.public_key, publisher.name)
                })
                .collect();
            Ok(lines.join("\n"))
        }
        ["install" | "list" | "rollback" | "remove" | "lock", ..] => {
            installed_command(&data()?, command).await
        }
        _ => Err(Failure::new(INVALID, USAGE)),
    }
}

fn main() -> ExitCode {
    let arguments: Result<Vec<String>, _> = std::env::args_os()
        .skip(1)
        .map(std::ffi::OsString::into_string)
        .collect();
    let result = match arguments {
        Err(_) => Err(Failure::new(INVALID, "Arguments must be Unicode.")),
        Ok(arguments) => {
            let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(run(&arguments)),
                Err(_) => Err(Failure::new(UNAVAILABLE, "The runtime could not start.")),
            }
        }
    };
    match result {
        Ok(output) => {
            if !output.is_empty() {
                println!("{output}");
            }
            ExitCode::SUCCESS
        }
        Err(failure) => {
            eprintln!("{}", failure.message);
            ExitCode::from(failure.code)
        }
    }
}
