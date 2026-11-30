//! Handle-based filesystem identity verification for mutation operations.
//!
//! Path canonicalization neutralizes symlinks at resolution time, but the window
//! between resolution and the actual operation is a race: a path component can be
//! re-pointed after it is resolved. This module verifies containment and identity
//! through open Windows file handles during the operation itself:
//!
//! * the *final path* reported by `GetFinalPathNameByHandleW` for the opened
//!   handle must remain inside the workspace root — a junction/symlink swap that
//!   escapes containment is refused even if it happened after resolution;
//! * the *identity* (volume serial + file index) of the opened handle is captured
//!   and can be re-verified against a fresh open of the same path just before the
//!   replacing rename — a name re-pointed mid-operation is refused.
//!
//! Implemented with direct documented kernel32 declarations; no new dependency.

#![cfg(windows)]

use crate::ProjectError;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};

type Handle = *mut core::ffi::c_void;

const GENERIC_READ: u32 = 0x8000_0000;
const DELETE: u32 = 0x0001_0000;
// READ|WRITE|DELETE sharing matches the sharing std::fs uses, so external
// tools can still replace or delete the name mid-operation — which is exactly
// the race the identity re-check before the replacing rename exists to catch.
const FILE_SHARE_READ_WRITE_DELETE: u32 = 0x0000_0007;
const OPEN_EXISTING: u32 = 3;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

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
}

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

/// Opaque identity of an open file: volume serial number plus file index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileIdentity {
    volume_serial: u32,
    index: u64,
}

/// An open handle to an existing file, whose final path was verified on open.
/// The wrapped `std::fs::File` closes the raw handle on drop.
pub(crate) struct VerifiedHandle {
    file: std::fs::File,
}

impl VerifiedHandle {
    /// Open an existing file for reading (with DELETE retained for the mutation
    /// phase), then verify that the handle's resolved final path stays inside
    /// `root`.
    pub fn open_existing(path: &Path, root: &Path) -> Result<Self, ProjectError> {
        let mut wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a valid NUL-terminated wide string for the duration of
        // the call; all other parameters are zero/null constants.
        let handle = unsafe {
            CreateFileW(
                wide.as_mut_ptr(),
                GENERIC_READ | DELETE,
                FILE_SHARE_READ_WRITE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                INVALID_HANDLE_VALUE,
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(handle_open_error());
        }
        // SAFETY: `handle` was just created by CreateFileW and is owned by us.
        let file = unsafe { std::fs::File::from_raw_handle(handle) };
        let this = Self { file };
        verify_containment(&this.final_path()?, root)?;
        Ok(this)
    }

    /// The final, resolved path of the open handle (symlinks/junctions resolved),
    /// in verbatim `\\?\` form matching `std::fs::canonicalize` output.
    pub fn final_path(&self) -> Result<PathBuf, ProjectError> {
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

    /// The opaque identity of the open file (volume serial + file index).
    pub fn identity(&self) -> Result<FileIdentity, ProjectError> {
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

    /// Read the entire current content through the verified handle.
    pub fn read_all(&self) -> Result<Vec<u8>, ProjectError> {
        let mut buffer = Vec::new();
        std::io::Read::read_to_end(&mut &self.file, &mut buffer).map_err(|_| ProjectError::Io)?;
        Ok(buffer)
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

fn handle_open_error() -> ProjectError {
    match std::io::Error::last_os_error().kind() {
        std::io::ErrorKind::NotFound => ProjectError::NotFound,
        _ => ProjectError::Io,
    }
}
