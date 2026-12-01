//! Handle-based filesystem mutation security for workbench operations.
//!
//! Threat model and supported baseline:
//!
//! * **Supported filesystem:** local NTFS volumes. Identity (volume serial +
//!   file index) and POSIX-style handle-relative operations require NTFS.
//! * **Reparse points** (junctions, symlinks): mutation targets that are
//!   reparse points are refused outright — the broker cannot guarantee where a
//!   write through an aliased name lands. Read-only paths follow reparse points
//!   only as far as resolution, and every read result is still confined to the
//!   workspace by handle-resolved final-path verification.
//! * **Hard links:** a hard link is the same file object; an alias inside the
//!   workspace is an approved name for the workspace content. An external hard
//!   link grants no broker authority (it is another principal's name); saving
//!   through an in-workspace name is verified and pinned like any other file.
//! * **Adversary model:** another local process racing the same directory
//!   between validation and commit. Defense is layered:
//!   1. the workspace root identity (volume serial + file index) is captured on
//!      an open handle and re-verified immediately before the commit phase;
//!   2. the mutation target is opened and held for the whole operation with a
//!      restrictive share mode (READ only), which by construction denies every
//!      external open that could delete, rename or rewrite the name or its
//!      content while the operation is in flight;
//!   3. containment of every touched path is verified through the
//!      `GetFinalPathNameByHandleW` final path of an *open* handle — resolution
//!      races after canonicalization are caught;
//!   4. the commit itself is a handle-relative kernel operation
//!      (`SetFileInformationByHandle`): the verified object is renamed aside,
//!      the staged temp file is renamed in with fail-if-exists semantics, and
//!      the aside object is deleted through its own handle. Destination
//!      substitution cannot overwrite an unexpected file: the replacing rename
//!      lands on a name that was pinned by the held handle and is vacant only
//!      because the verified object was moved aside by that same handle.
//! * **Crash recovery:** a crash between the aside rename and the temp rename
//!   leaves `<name>.macrovix-old` (the verified previous content) and a vacant
//!   destination. The next mutation to that name refuses with
//!   `UnsafeOperation` until the operator recovers or removes the stale aside
//!   file; nothing is auto-overwritten.
//!
//! Implemented with direct documented kernel32 declarations; no new dependency.
//! Handles are owned by RAII wrappers and released on every path.

#![cfg(windows)]

use crate::ProjectError;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};

type Handle = *mut core::ffi::c_void;

const GENERIC_READ: u32 = 0x8000_0000;
const DELETE: u32 = 0x0001_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const FILE_SHARE_DELETE: u32 = 0x0000_0004;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0002;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0004;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

// SetFileInformationByHandle information classes.
const FILE_RENAME_INFO_CLASS: i32 = 3;
const FILE_DISPOSITION_INFO_CLASS: i32 = 4;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        filename: *const u16,
        desiredaccess: u32,
        sharemode: u32,
        securityattributes: *const core::ffi::c_void,
        creationdisposition: u32,
        flagsandattributes: u32,
        templatefile: Handle,
    ) -> Handle;
    fn GetFileInformationByHandle(file: Handle, info: *mut ByHandleFileInformation) -> i32;
    fn GetFinalPathNameByHandleW(file: Handle, buffer: *mut u16, length: u32, flags: u32) -> u32;
    fn SetFileInformationByHandle(
        file: Handle,
        fileinformationclass: i32,
        fileinformation: *const u8,
        buffersize: u32,
    ) -> i32;
    fn ReplaceFileW(
        replacedfilename: *const u16,
        replacementfilename: *const u16,
        backupfilename: *const u16,
        flags: u32,
        exclude: *mut core::ffi::c_void,
        reserved: *mut core::ffi::c_void,
    ) -> i32;
    fn GetLastError() -> u32;
}

/// Replace an existing same-volume file using Win32 ReplaceFileW. Callers
/// must hold verified ancestor identities, own an exclusive same-directory
/// replacement file, and provide a unique backup path for reconciliation.
pub(crate) fn replace_file_with_backup(
    replaced: &Path,
    replacement: &Path,
    backup: &Path,
) -> Result<(), u32> {
    let replaced: Vec<u16> = replaced.as_os_str().encode_wide().chain(Some(0)).collect();
    let replacement: Vec<u16> = replacement
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let backup: Vec<u16> = backup.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: all paths are owned, NUL-terminated UTF-16 buffers for the
    // duration of the call. The reserved parameters are documented as null.
    let ok = unsafe {
        ReplaceFileW(
            replaced.as_ptr(),
            replacement.as_ptr(),
            backup.as_ptr(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        // SAFETY: GetLastError is valid immediately after the failed API call.
        Err(unsafe { GetLastError() })
    }
}

/// `BY_HANDLE_FILE_INFORMATION` (winbase.h). All fields are 4-byte DWORDs with
/// natural alignment, so the C layout has no padding; `FILETIME` pairs are kept
/// as `[u32; 2]` (low, high) exactly as declared.
#[repr(C)]
struct ByHandleFileInformation {
    dwfileattributes: u32,
    ftcreationtime: [u32; 2],
    ftlastaccesstime: [u32; 2],
    ftlastwritetime: [u32; 2],
    dvolumeserialnumber: u32,
    nfilesizehigh: u32,
    nfilesizelow: u32,
    nnumberoflinks: u32,
    nfileindexhigh: u32,
    nfileindexlow: u32,
}

pub(crate) struct HandleFileInfo {
    pub identity: FileIdentity,
    pub number_of_links: u32,
}

/// Query the identity, reparse attributes and hard-link count from an already
/// opened handle so callers do not race a path-based metadata lookup.
pub(crate) fn handle_file_info(file: &std::fs::File) -> Result<HandleFileInfo, ProjectError> {
    let mut info = ByHandleFileInformation {
        dwfileattributes: 0,
        ftcreationtime: [0; 2],
        ftlastaccesstime: [0; 2],
        ftlastwritetime: [0; 2],
        dvolumeserialnumber: 0,
        nfilesizehigh: 0,
        nfilesizelow: 0,
        nnumberoflinks: 0,
        nfileindexhigh: 0,
        nfileindexlow: 0,
    };
    // SAFETY: the File owns a valid Windows handle and info is the exact
    // BY_HANDLE_FILE_INFORMATION output layout used by the API.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(ProjectError::Io);
    }
    Ok(HandleFileInfo {
        identity: FileIdentity {
            volume_serial: info.dvolumeserialnumber,
            index: ((info.nfileindexhigh as u64) << 32) | u64::from(info.nfileindexlow),
        },
        number_of_links: info.nnumberoflinks,
    })
}

/// `FILE_RENAME_INFO` (winbase.h): the fixed header is written manually into a
/// byte buffer, and the trailing `WCHAR FileName[1]` flexible array is appended
/// at `FILE_NAME_OFFSET` (4-byte union + 4 padding + HANDLE + DWORD length).
const FILE_NAME_OFFSET: usize = 20;

/// Opaque identity of an open file: volume serial number plus file index.
/// Reliable on NTFS (the supported baseline); on filesystems without identity
/// the handle operations still verify containment and pinning, and identity
/// comparison simply always matches for the same opened object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileIdentity {
    volume_serial: u32,
    index: u64,
}

/// An open handle to an existing file or directory whose resolved final path is
/// inside the workspace. The wrapped `std::fs::File` closes the raw handle on
/// drop, on every success and failure path.
pub(crate) struct VerifiedHandle {
    file: std::fs::File,
    identity: FileIdentity,
    final_path: PathBuf,
}

/// An open handle to the workspace root directory, whose identity is re-checked
/// before the commit phase of a mutation.
pub(crate) struct WorkspaceGuard {
    handle: VerifiedHandle,
    canonical_root: PathBuf,
    handle_identity: FileIdentity,
}

impl WorkspaceGuard {
    /// Open the workspace root, verify its resolved final path equals the
    /// canonical root, and capture its identity. The handle uses permissive
    /// sharing so ordinary sibling traffic is unaffected; the identity
    /// re-verification (not pinning) covers the root, because a restrictive
    /// root share would block every legitimate write inside the workspace.
    pub fn open(root_canonical: &Path) -> Result<Self, ProjectError> {
        let handle = VerifiedHandle::open_directory(root_canonical, root_canonical)?;
        let final_path = handle.final_path().to_path_buf();
        // Same directory in both verbatim forms; case-insensitive compare for
        // the DOS-path normalization edge cases.
        if !paths_equivalent(&final_path, root_canonical) {
            return Err(ProjectError::InvalidWorkspace);
        }
        let handle_identity = handle.identity();
        Ok(Self {
            handle,
            canonical_root: root_canonical.to_path_buf(),
            handle_identity,
        })
    }

    pub fn root(&self) -> &Path {
        &self.canonical_root
    }

    /// Re-verify that the root directory object is still the one opened at the
    /// start of the operation.
    pub fn verify_unchanged(&self) -> Result<(), ProjectError> {
        if self.handle.query_identity()? != self.handle_identity {
            return Err(ProjectError::InvalidWorkspace);
        }
        Ok(())
    }
}

impl VerifiedHandle {
    /// Open an existing file pinned for a mutation: GENERIC_READ | DELETE with
    /// READ-only sharing. The restrictive share denies every external open that
    /// needs write or delete access — the name and content of this object
    /// cannot be changed by another process while the handle is held. Refuses
    /// reparse-point targets, targets with protected attributes, and targets
    /// whose resolved final path escapes the workspace.
    pub fn open_pinned(path: &Path, root: &Path) -> Result<Self, ProjectError> {
        if is_reparse_point(path)? {
            return Err(ProjectError::UnsafeOperation);
        }
        check_protected_attributes(path)?;
        Self::open_raw(path, root, GENERIC_READ | DELETE, FILE_SHARE_READ, 0)
    }

    /// Open a directory handle for verification/mutation. Permissive sharing:
    /// pinning a directory would block every legitimate sibling write inside
    /// it, so directories are verified by identity rather than pinned.
    pub fn open_directory(path: &Path, root: &Path) -> Result<Self, ProjectError> {
        if is_reparse_point(path)? {
            return Err(ProjectError::UnsafeOperation);
        }
        Self::open_raw(
            path,
            root,
            GENERIC_READ | DELETE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    }

    /// Open a directory handle **pinned** for the commit phase: READ access
    /// with READ|WRITE sharing. The missing FILE_SHARE_DELETE in the share mode
    /// denies every external open that requests delete/rename access on the
    /// directory itself while the handle is held (ordinary file creation
    /// inside it keeps working), so the commit's `RootDirectory` target stays
    /// the verified directory object. Refuses reparse points and verifies the
    /// resolved final path containment.
    pub fn open_pinned_directory(path: &Path, root: &Path) -> Result<Self, ProjectError> {
        if is_reparse_point(path)? {
            return Err(ProjectError::UnsafeOperation);
        }
        Self::open_raw(
            path,
            root,
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            FILE_FLAG_BACKUP_SEMANTICS,
        )
    }

    /// Open an existing file for the handle-relative commit (temp rename):
    /// DELETE access with READ-only sharing, containment verified.
    pub fn open_for_commit(path: &Path, root: &Path) -> Result<Self, ProjectError> {
        Self::open_raw(path, root, GENERIC_READ | DELETE, FILE_SHARE_READ, 0)
    }

    fn open_raw(
        path: &Path,
        root: &Path,
        desired_access: u32,
        share_mode: u32,
        flags: u32,
    ) -> Result<Self, ProjectError> {
        let mut wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a valid NUL-terminated wide string for the duration
        // of the call; all other parameters are zero/null constants.
        let handle = unsafe {
            CreateFileW(
                wide.as_mut_ptr(),
                desired_access,
                share_mode,
                std::ptr::null(),
                OPEN_EXISTING,
                flags,
                INVALID_HANDLE_VALUE,
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(handle_open_error());
        }
        // SAFETY: `handle` was just created by CreateFileW and is owned by us.
        let file = unsafe { std::fs::File::from_raw_handle(handle) };
        let mut this = Self {
            file,
            identity: FileIdentity {
                volume_serial: 0,
                index: 0,
            },
            final_path: PathBuf::new(),
        };
        this.final_path = this.query_final_path()?;
        verify_containment(&this.final_path, root)?;
        this.identity = this.query_identity()?;
        Ok(this)
    }

    /// The final, resolved path of the open handle (symlinks/junctions
    /// resolved), in verbatim `\\?\` form matching `std::fs::canonicalize`.
    pub fn final_path(&self) -> &Path {
        &self.final_path
    }

    pub fn identity(&self) -> FileIdentity {
        self.identity
    }

    fn query_final_path(&self) -> Result<PathBuf, ProjectError> {
        const BUFFER_LEN: u32 = 1024;
        let mut buffer = vec![0u16; BUFFER_LEN as usize];
        // SAFETY: the buffer is valid for `BUFFER_LEN` u16 elements for the call.
        let length = unsafe {
            GetFinalPathNameByHandleW(
                self.file.as_raw_handle(),
                buffer.as_mut_ptr(),
                BUFFER_LEN,
                0,
            )
        };
        if length == 0 || length > BUFFER_LEN {
            return Err(ProjectError::Io);
        }
        buffer.truncate(length as usize);
        Ok(PathBuf::from(String::from_utf16_lossy(&buffer)))
    }

    fn query_identity(&self) -> Result<FileIdentity, ProjectError> {
        let mut info = ByHandleFileInformation {
            dwfileattributes: 0,
            ftcreationtime: [0; 2],
            ftlastaccesstime: [0; 2],
            ftlastwritetime: [0; 2],
            dvolumeserialnumber: 0,
            nfilesizehigh: 0,
            nfilesizelow: 0,
            nnumberoflinks: 0,
            nfileindexhigh: 0,
            nfileindexlow: 0,
        };
        // SAFETY: `info` is a valid out-parameter of the exact expected layout.
        let ok = unsafe { GetFileInformationByHandle(self.file.as_raw_handle(), &mut info) };
        if ok == 0 {
            return Err(ProjectError::Io);
        }
        Ok(FileIdentity {
            volume_serial: info.dvolumeserialnumber,
            index: ((info.nfileindexhigh as u64) << 32) | u64::from(info.nfileindexlow),
        })
    }

    /// Re-read identity and compare with the captured one.
    pub fn verify_identity_unchanged(&self) -> Result<(), ProjectError> {
        if self.query_identity()? != self.identity {
            return Err(ProjectError::UnsafeOperation);
        }
        Ok(())
    }

    /// Read the entire current content through the verified handle.
    pub fn read_all(&self) -> Result<Vec<u8>, ProjectError> {
        let mut buffer = Vec::new();
        std::io::Read::read_to_end(&mut &self.file, &mut buffer).map_err(|_| ProjectError::Io)?;
        Ok(buffer)
    }

    /// Rename this object through its own handle (FILE_RENAME_INFO) to an
    /// absolute target path. This is the commit primitive: the verified object
    /// is moved, atomically, by the kernel. Ancestor safety is provided by
    /// ancestor pinning (`pin_ancestors`), not by `RootDirectory`:
    /// `SetFileInformationByHandle` refuses non-NULL `RootDirectory` values
    /// with ERROR_INVALID_PARAMETER (verified experimentally; the documented
    /// struct member is honored only by the ntdll information-class API, which
    /// this implementation deliberately does not use).
    pub fn rename_to(&self, target: &Path, replace_if_exists: bool) -> Result<(), ProjectError> {
        let target_wide: Vec<u16> = target.as_os_str().encode_wide().collect();
        let buffer_size = FILE_NAME_OFFSET + (target_wide.len() + 1) * 2;
        // u64 storage guarantees the 8-byte alignment the HANDLE field needs.
        let mut buffer = vec![0u64; buffer_size.div_ceil(8)];
        let base = buffer.as_mut_ptr() as *mut u8;
        // SAFETY: `base` is 8-aligned and the buffer holds at least
        // `buffer_size` bytes: the FILE_RENAME_INFO header (replace flag at 0,
        // RootDirectory at 8, FileNameLength at 16) plus the target path
        // starting at FILE_NAME_OFFSET with a NUL terminator.
        unsafe {
            std::ptr::write_unaligned(base as *mut u32, u32::from(replace_if_exists));
            std::ptr::write_unaligned(base.add(8) as *mut Handle, std::ptr::null_mut());
            std::ptr::write_unaligned(
                base.add(FILE_NAME_OFFSET - 4) as *mut u32,
                target_wide.len() as u32 * 2,
            );
            let name_ptr = base.add(FILE_NAME_OFFSET) as *mut u16;
            for (offset, unit) in target_wide.iter().enumerate() {
                std::ptr::write_unaligned(name_ptr.add(offset), *unit);
            }
        }
        // SAFETY: `buffer` matches the FILE_RENAME_INFO layout for exactly
        // `buffer_size` bytes.
        let ok = unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FILE_RENAME_INFO_CLASS,
                buffer.as_ptr() as *const u8,
                buffer_size as u32,
            )
        };
        if ok == 0 {
            return Err(ProjectError::Io);
        }
        Ok(())
    }

    /// Mark this object for deletion when the handle closes
    /// (FILE_DISPOSITION_INFO). Handle-relative delete of the exact verified
    /// object; directories must be empty (kernel-enforced).
    pub fn delete_on_close(&self) -> Result<(), ProjectError> {
        let delete: u32 = 1;
        // SAFETY: a valid BOOL (u32) buffer for FILE_DISPOSITION_INFO.
        let ok = unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FILE_DISPOSITION_INFO_CLASS,
                delete.to_ne_bytes().as_ptr(),
                4,
            )
        };
        if ok == 0 {
            return Err(ProjectError::Io);
        }
        Ok(())
    }
}

/// Refuse a handle-resolved final path that is outside `root`.
pub(crate) fn verify_containment(final_path: &Path, root: &Path) -> Result<(), ProjectError> {
    if final_path.starts_with(root) {
        Ok(())
    } else {
        Err(ProjectError::InvalidWorkspace)
    }
}

/// Pin every ancestor directory of `path` from the workspace root down to the
/// immediate parent (the object itself is pinned separately by the caller).
///
/// Why: `SetFileInformationByHandle`'s FILE_RENAME_INFO honors only absolute
/// target paths (`RootDirectory` non-NULL is refused with
/// ERROR_INVALID_PARAMETER), so the rename resolves the target through the
/// current namespace. Pinning each ancestor with a handle whose share mode
/// lacks `FILE_SHARE_DELETE` denies every external open that could rename,
/// delete or replace that directory while the operation is in flight — no
/// path component on the resolution chain can be re-pointed between
/// validation and the commit syscall.
///
/// Each handle is containment-verified (final path inside the workspace) and
/// reparse-refused on open; handles are released by RAII when the returned
/// vector is dropped.
pub(crate) fn pin_ancestors(path: &Path, root: &Path) -> Result<Vec<VerifiedHandle>, ProjectError> {
    let mut pins = Vec::new();
    for ancestor in path.ancestors().skip(1) {
        if ancestor == root {
            break;
        }
        if !ancestor.starts_with(root) {
            return Err(ProjectError::InvalidWorkspace);
        }
        pins.push(VerifiedHandle::open_pinned_directory(ancestor, root)?);
    }
    Ok(pins)
}

/// True when the name refers to a reparse point (junction/symlink), detected
/// without following it. The probe handle is closed on every path.
fn is_reparse_point(path: &Path) -> Result<bool, ProjectError> {
    let mut wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let directory = std::fs::symlink_metadata(path)
        .map(|meta| meta.is_dir())
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => ProjectError::NotFound,
            _ => ProjectError::Io,
        })?;
    let flags = FILE_FLAG_OPEN_REPARSE_POINT
        | if directory {
            FILE_FLAG_BACKUP_SEMANTICS
        } else {
            0
        };
    // SAFETY: `wide` is a valid NUL-terminated wide string for the call.
    let handle = unsafe {
        CreateFileW(
            wide.as_mut_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            INVALID_HANDLE_VALUE,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        // Probe failed (some reparse types cannot be opened with
        // OPEN_REPARSE_POINT by an unprivileged caller): fall through to the
        // caller's normal open, whose handle-resolved final path is always
        // containment-verified.
        return Ok(false);
    }
    // SAFETY: the handle we just created is adopted by a File, so RAII closes it
    // on every exit path below.
    let probe = unsafe { std::fs::File::from_raw_handle(handle) };
    let mut info = ByHandleFileInformation {
        dwfileattributes: 0,
        ftcreationtime: [0; 2],
        ftlastaccesstime: [0; 2],
        ftlastwritetime: [0; 2],
        dvolumeserialnumber: 0,
        nfilesizehigh: 0,
        nfilesizelow: 0,
        nnumberoflinks: 0,
        nfileindexhigh: 0,
        nfileindexlow: 0,
    };
    // SAFETY: `info` is a valid out-parameter of the expected layout.
    let ok = unsafe { GetFileInformationByHandle(probe.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(ProjectError::Io);
    }
    Ok(info.dwfileattributes & FILE_ATTRIBUTE_REPARSE_POINT != 0)
}

fn check_protected_attributes(path: &Path) -> Result<(), ProjectError> {
    let metadata = std::fs::metadata(path).map_err(|_| ProjectError::Io)?;
    let readonly = metadata.permissions().readonly();
    #[cfg(windows)]
    let hidden_or_system = {
        use std::os::windows::fs::MetadataExt;
        let attributes = metadata.file_attributes();
        attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
    };
    #[cfg(not(windows))]
    let hidden_or_system = false;
    if readonly || hidden_or_system {
        return Err(ProjectError::UnsafeOperation);
    }
    Ok(())
}

/// Case-insensitive comparison of two verbatim DOS paths (`\\?\C:\...`).
fn paths_equivalent(left: &Path, right: &Path) -> bool {
    let left = left.to_string_lossy();
    let right = right.to_string_lossy();
    left.eq_ignore_ascii_case(&right)
}

/// Recovery metadata for an interrupted replacement transaction. Written to
/// `<name>.macrovix-old.recovery` between the aside rename and the replacement
/// install, so a valid interrupted operation can be distinguished from an
/// unrelated file that merely carries the reserved suffix.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecoveryNotice {
    pub original_name: String,
    pub aside_name: String,
    /// SHA-256 of the aside (previous) content at interruption time.
    pub source_sha256: String,
    /// The caller revision that was verified before the interrupted save.
    pub revision: String,
    pub started_utc: String,
}

/// Read and strictly validate a recovery marker; anything malformed is treated
/// as absent (fail-closed classification as an unrelated file).
pub(crate) fn read_recovery_notice(marker_path: &Path) -> Option<RecoveryNotice> {
    let raw = std::fs::read(marker_path).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Write the recovery marker durably enough for crash classification.
pub(crate) fn write_recovery_notice(
    marker_path: &Path,
    notice: &RecoveryNotice,
) -> Result<(), ProjectError> {
    let json = serde_json::to_vec_pretty(notice).map_err(|_| ProjectError::Io)?;
    std::fs::write(marker_path, json).map_err(|_| ProjectError::Io)
}

fn handle_open_error() -> ProjectError {
    match std::io::Error::last_os_error().kind() {
        std::io::ErrorKind::NotFound => ProjectError::NotFound,
        _ => ProjectError::Io,
    }
}
