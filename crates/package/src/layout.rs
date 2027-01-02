//! A strict check of the ZIP container, made before any library reads it. Only
//! the plain layout Studio writes is accepted: no prefix, comment, extra field,
//! data descriptor, encryption or ZIP64, entries back to back in directory
//! order, and local headers that agree with the directory.
//!
//! This is needed because a ZIP library keeps one of two entries that share a
//! name without saying so, and does not compare the two kinds of header.

use crate::PackageError;
use crate::rules::{MAX_CONTENT_BYTES, check_path};
use std::collections::HashSet;

pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const CHECKSUMS: &str = "checksums.json";
pub(crate) const SIGNATURE: &str = "signature.json";

pub(crate) const MAX_ARCHIVE_BYTES: usize = 300 * 1024 * 1024;
pub(crate) const MAX_SIGNATURE_BYTES: usize = 16 * 1024;
const MAX_ENTRIES: usize = 2000 + 3;
const MAX_FILE_BYTES: u32 = 64 * 1024 * 1024;
/// Unpacked bytes allowed for each archive byte, once past the floor.
const MAX_RATIO: u64 = 100;
const RATIO_FLOOR: u64 = 1024 * 1024;

const END: u32 = 0x0605_4b50;
const DIRECTORY: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;
const UTF8_FLAG: u16 = 0x0800;

pub(crate) struct Entry {
    pub name: String,
    pub size: u32,
}

/// Little-endian fields of one record. Running off the end is a bad archive.
struct Fields<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Fields<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], PackageError> {
        let end = self.at.checked_add(count);
        let taken = end.and_then(|end| self.bytes.get(self.at..end));
        let taken = taken.ok_or(PackageError::InvalidArchive)?;
        self.at += count;
        Ok(taken)
    }

    fn u16(&mut self) -> Result<u16, PackageError> {
        let raw = self.take(2)?;
        Ok(u16::from_le_bytes([raw[0], raw[1]]))
    }

    fn u32(&mut self) -> Result<u32, PackageError> {
        let raw = self.take(4)?;
        Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }
}

fn require(condition: bool) -> Result<(), PackageError> {
    if condition {
        Ok(())
    } else {
        Err(PackageError::InvalidArchive)
    }
}

pub(crate) fn exceeds_ratio(unpacked: u64, archive_bytes: usize) -> bool {
    unpacked > RATIO_FLOOR.max(MAX_RATIO * archive_bytes as u64)
}

/// The entries of a well-formed archive, in order.
pub(crate) fn check(bytes: &[u8]) -> Result<Vec<Entry>, PackageError> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(PackageError::TooLarge);
    }
    let end_at = bytes.len().checked_sub(22);
    let end_at = end_at.ok_or(PackageError::InvalidArchive)?;
    let mut end = Fields { bytes, at: end_at };
    require(end.u32()? == END && end.u16()? == 0 && end.u16()? == 0)?;
    let (here, count) = (end.u16()?, end.u16()?);
    let (size, start) = (end.u32()? as usize, end.u32()? as usize);
    require(here == count && end.u16()? == 0 && start.checked_add(size) == Some(end_at))?;
    if usize::from(count) > MAX_ENTRIES {
        return Err(PackageError::TooLarge);
    }

    let mut directory = Fields {
        bytes: &bytes[..end_at],
        at: start,
    };
    let mut local = Fields {
        bytes: &bytes[..start],
        at: 0,
    };
    let mut entries = Vec::new();
    let mut names = HashSet::new();
    let mut unpacked = 0_u64;
    for _ in 0..count {
        require(directory.u32()? == DIRECTORY)?;
        directory.take(4)?; // versions
        let (flags, method) = (directory.u16()?, directory.u16()?);
        directory.take(4)?; // time and date
        let (crc, packed, size) = (directory.u32()?, directory.u32()?, directory.u32()?);
        let (name_length, extra, comment) = (directory.u16()?, directory.u16()?, directory.u16()?);
        let disk = directory.u16()?;
        directory.take(2)?; // internal attributes
        let attributes = directory.u32()?;
        let offset = directory.u32()?;
        let name = directory.take(usize::from(name_length))?;

        require(flags & !UTF8_FLAG == 0 && matches!(method, 0 | 8))?;
        require(extra == 0 && comment == 0 && disk == 0)?;
        // Neither a folder, a Windows reparse point nor a Unix link or device.
        require(attributes & 0x0410 == 0 && matches!(attributes >> 28, 0 | 0x8))?;
        require(offset as usize == local.at && local.u32()? == LOCAL)?;
        local.take(2)?; // version
        require(local.u16()? == flags && local.u16()? == method)?;
        local.take(4)?;
        require(local.u32()? == crc && local.u32()? == packed && local.u32()? == size)?;
        require(local.u16()? == name_length && local.u16()? == 0)?;
        require(local.take(usize::from(name_length))? == name)?;
        local.take(packed as usize)?;

        let name = std::str::from_utf8(name).map_err(|_| PackageError::InvalidPath)?;
        let limit = match name {
            MANIFEST => 64 * 1024,
            CHECKSUMS => 1024 * 1024,
            SIGNATURE => MAX_SIGNATURE_BYTES as u32,
            _ => {
                check_path(name)?;
                MAX_FILE_BYTES
            }
        };
        if size > limit {
            return Err(PackageError::TooLarge);
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(PackageError::Duplicate);
        }
        unpacked += u64::from(size);
        entries.push(Entry {
            name: name.to_string(),
            size,
        });
    }
    require(directory.at == end_at && local.at == start)?;
    // The three documents sit beside the content, within their own limits.
    if unpacked > MAX_CONTENT_BYTES + 2 * 1024 * 1024 || exceeds_ratio(unpacked, bytes.len()) {
        return Err(PackageError::ContentTooLarge);
    }
    Ok(entries)
}
