//! Provider secrets and the OS vault (`T6-03`, ADR-054).
//!
//! A [`SecretValue`] cannot be displayed, serialized or cloned, and is wiped
//! when dropped. The only persistent store is Windows Credential Manager:
//! secrets never enter SQLite, project files, logs or the WebView.
//!
//! Credential Manager protects a secret from other Windows accounts, not from
//! other processes running as the same user.

use std::{ffi::c_void, fmt, ptr};

/// Shortest accepted secret. Exact-match redaction of anything shorter would
/// also remove ordinary words.
pub const MIN_SECRET_BYTES: usize = 8;
/// Longest accepted secret; below the Credential Manager blob limit of 2560.
pub const MAX_SECRET_BYTES: usize = 2048;
const MAX_NAME_BYTES: usize = 64;

/// Vault failures carry no dynamic text, so none of them can echo a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultError {
    InvalidSecret,
    InvalidName,
    /// The stored entry is not a secret this vault wrote.
    CorruptEntry,
    /// The operating system refused the call (`GetLastError` value).
    Os(u32),
}

impl fmt::Display for VaultError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VaultError::InvalidSecret => {
                formatter.write_str("Secret must be 8..=2048 printable ASCII characters.")
            }
            VaultError::InvalidName => {
                formatter.write_str("Vault name must be 1..=64 of a-z, 0-9 or '-'.")
            }
            VaultError::CorruptEntry => formatter.write_str("Stored secret is not readable."),
            VaultError::Os(code) => write!(formatter, "Credential Manager error {code}."),
        }
    }
}

impl std::error::Error for VaultError {}

/// Key material held in memory.
pub struct SecretValue(Vec<u8>);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Result<Self, VaultError> {
        Self::from_bytes(value.into().into_bytes())
    }

    fn from_bytes(bytes: Vec<u8>) -> Result<Self, VaultError> {
        // Wrap first so rejected input is wiped too.
        let secret = Self(bytes);
        if (MIN_SECRET_BYTES..=MAX_SECRET_BYTES).contains(&secret.0.len())
            && secret.0.iter().all(u8::is_ascii_graphic)
        {
            Ok(secret)
        } else {
            Err(VaultError::InvalidSecret)
        }
    }

    /// The raw secret, for the Rust transport and redaction only. Never copy it
    /// into a contract type, a log line or an error.
    pub fn expose(&self) -> &str {
        // Construction admits ASCII only.
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretValue([REDACTED])")
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: `byte` is a valid, exclusive reference. The volatile write
        // keeps the wipe from being optimized away.
        unsafe { ptr::write_volatile(byte, 0) };
    }
}

pub trait SecretVault {
    /// Creates or replaces the secret stored under `name`.
    fn store(&self, name: &str, secret: &SecretValue) -> Result<(), VaultError>;
    /// `Ok(None)` when nothing is stored under `name`.
    fn load(&self, name: &str) -> Result<Option<SecretValue>, VaultError>;
    /// Returns whether an entry existed.
    fn delete(&self, name: &str) -> Result<bool, VaultError>;
}

fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

const CRED_TYPE_GENERIC: u32 = 1;
/// Survives sign-out; never roams to other machines.
const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
const ERROR_NOT_FOUND: u32 = 1168;

/// `CREDENTIALW` from `wincred.h`.
#[repr(C)]
struct Credential {
    flags: u32,
    kind: u32,
    target_name: *mut u16,
    comment: *mut u16,
    last_written: [u32; 2],
    blob_size: u32,
    blob: *mut u8,
    persist: u32,
    attribute_count: u32,
    attributes: *mut c_void,
    target_alias: *mut u16,
    user_name: *mut u16,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CredWriteW(credential: *const Credential, flags: u32) -> i32;
    fn CredReadW(target: *const u16, kind: u32, flags: u32, out: *mut *mut Credential) -> i32;
    fn CredDeleteW(target: *const u16, kind: u32, flags: u32) -> i32;
    fn CredFree(buffer: *mut c_void);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

/// Windows Credential Manager vault for the signed-in user.
pub struct CredentialManagerVault {
    namespace: String,
}

impl CredentialManagerVault {
    /// Entries are named `MacroVix/<namespace>/<name>`.
    pub fn new(namespace: &str) -> Result<Self, VaultError> {
        if !valid_name(namespace) {
            return Err(VaultError::InvalidName);
        }
        Ok(Self {
            namespace: namespace.to_string(),
        })
    }

    fn target(&self, name: &str) -> Result<Vec<u16>, VaultError> {
        if !valid_name(name) {
            return Err(VaultError::InvalidName);
        }
        Ok(format!("MacroVix/{}/{name}", self.namespace)
            .encode_utf16()
            .chain([0])
            .collect())
    }
}

impl SecretVault for CredentialManagerVault {
    fn store(&self, name: &str, secret: &SecretValue) -> Result<(), VaultError> {
        let mut target = self.target(name)?;
        let credential = Credential {
            flags: 0,
            kind: CRED_TYPE_GENERIC,
            target_name: target.as_mut_ptr(),
            comment: ptr::null_mut(),
            last_written: [0; 2],
            blob_size: secret.0.len() as u32,
            blob: secret.0.as_ptr().cast_mut(),
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: ptr::null_mut(),
            target_alias: ptr::null_mut(),
            user_name: ptr::null_mut(),
        };
        // SAFETY: every pointer is null or outlives the call, and CredWriteW
        // only reads the structure and its buffers.
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            // SAFETY: reads this thread's last-error value.
            return Err(VaultError::Os(unsafe { GetLastError() }));
        }
        Ok(())
    }

    fn load(&self, name: &str) -> Result<Option<SecretValue>, VaultError> {
        let target = self.target(name)?;
        let mut found: *mut Credential = ptr::null_mut();
        // SAFETY: `target` is NUL-terminated and `found` is a valid out pointer.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
            // SAFETY: reads this thread's last-error value.
            let code = unsafe { GetLastError() };
            return if code == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(VaultError::Os(code))
            };
        }
        // SAFETY: on success `found` points to one credential whose blob holds
        // `blob_size` bytes until CredFree; the copy is taken and the OS buffer
        // wiped before it is freed.
        let bytes = unsafe {
            let credential = &*found;
            let bytes = if credential.blob.is_null() {
                Vec::new()
            } else {
                let blob =
                    std::slice::from_raw_parts_mut(credential.blob, credential.blob_size as usize);
                let copy = blob.to_vec();
                wipe(blob);
                copy
            };
            CredFree(found.cast());
            bytes
        };
        SecretValue::from_bytes(bytes)
            .map(Some)
            .map_err(|_| VaultError::CorruptEntry)
    }

    fn delete(&self, name: &str) -> Result<bool, VaultError> {
        let target = self.target(name)?;
        // SAFETY: `target` is NUL-terminated.
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
            return Ok(true);
        }
        // SAFETY: reads this thread's last-error value.
        match unsafe { GetLastError() } {
            ERROR_NOT_FOUND => Ok(false),
            code => Err(VaultError::Os(code)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Removes the test entry even when an assertion fails.
    struct Cleanup<'a>(&'a CredentialManagerVault);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = self.0.delete("key");
        }
    }

    #[test]
    fn credential_manager_round_trips_replaces_and_deletes() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let vault =
            CredentialManagerVault::new(&format!("test-{}-{nanos}", std::process::id())).unwrap();
        let _cleanup = Cleanup(&vault);

        assert!(vault.load("key").unwrap().is_none());
        vault
            .store("key", &SecretValue::new("sk-test-first-000001").unwrap())
            .unwrap();
        vault
            .store("key", &SecretValue::new("sk-test-second-00002").unwrap())
            .unwrap();
        assert_eq!(
            vault.load("key").unwrap().unwrap().expose(),
            "sk-test-second-00002"
        );
        assert_eq!(vault.delete("key"), Ok(true));
        assert_eq!(vault.delete("key"), Ok(false));
        assert!(vault.load("key").unwrap().is_none());
    }

    #[test]
    fn invalid_secrets_and_names_are_refused_without_echo() {
        for bad in ["", "short", "has a space in it", "line\nbreak-secret"] {
            let error = SecretValue::new(bad).unwrap_err();
            assert_eq!(error, VaultError::InvalidSecret);
        }
        assert!(SecretValue::new("x".repeat(MAX_SECRET_BYTES + 1)).is_err());
        assert!(CredentialManagerVault::new("Bad/Name").is_err());
        let vault = CredentialManagerVault::new("test").unwrap();
        assert_eq!(vault.load("../x").unwrap_err(), VaultError::InvalidName);
    }

    #[test]
    fn debug_output_never_contains_the_secret() {
        let secret = SecretValue::new("sk-test-debug-000001").unwrap();
        assert_eq!(format!("{secret:?}"), "SecretValue([REDACTED])");
    }
}
