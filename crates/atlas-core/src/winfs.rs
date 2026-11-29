// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Thin, safe wrappers over the Win32 file APIs the engine needs.

use crate::util::{filetime_to_unix, wide, wide_path};
use serde::Serialize;
use std::io;
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::*;

pub const ATTR_READONLY: u32 = 0x1;
pub const ATTR_HIDDEN: u32 = 0x2;
pub const ATTR_SYSTEM: u32 = 0x4;
pub const ATTR_DIRECTORY: u32 = 0x10;
pub const ATTR_REPARSE: u32 = 0x400;
pub const ATTR_OFFLINE: u32 = 0x1000;
pub const ATTR_RECALL_ON_OPEN: u32 = 0x4_0000;
pub const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

/// Opening such a file would make a cloud provider download it.
pub fn is_cloud_only(attrs: u32) -> bool {
    attrs & (ATTR_OFFLINE | ATTR_RECALL_ON_OPEN | ATTR_RECALL_ON_DATA_ACCESS) != 0
}

/// Junctions, symbolic links and mount points redirect to another location.
pub fn is_name_surrogate(reparse_tag: u32) -> bool {
    reparse_tag & 0x2000_0000 != 0
}

pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by CreateFileW and is closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn win_err(e: windows::core::Error) -> io::Error {
    let code = e.code().0 as u32;
    // HRESULT_FROM_WIN32 keeps the Win32 code in the low word.
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(e.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct DirEntry {
    pub name: String,
    pub size: u64,
    pub allocated: u64,
    pub modified: i64,
    pub created: i64,
    pub attributes: u32,
    pub reparse_tag: u32,
    pub file_id: u64,
}

impl DirEntry {
    pub fn is_dir(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }
    pub fn is_link(&self) -> bool {
        self.attributes & ATTR_REPARSE != 0 && is_name_surrogate(self.reparse_tag)
    }
}

fn open_for_listing(path: &Path) -> io::Result<Handle> {
    let w = wide_path(path);
    // SAFETY: `w` is NUL terminated and outlives the call.
    let h = unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map_err(win_err)?;
    Ok(Handle(h))
}

/// List one directory with sizes on disk and file ids, using one handle for
/// the whole listing. `buf` is reused between calls.
pub fn list_dir(path: &Path, buf: &mut Vec<u64>, out: &mut Vec<DirEntry>) -> io::Result<()> {
    const ERROR_NO_MORE_FILES: i32 = 18;
    out.clear();
    if buf.len() < 8192 {
        buf.resize(8192, 0); // 64 KiB, 8-byte aligned
    }
    let handle = open_for_listing(path)?;
    let mut class = FileIdBothDirectoryRestartInfo;
    loop {
        // SAFETY: the buffer is writable for the stated length.
        let res = unsafe {
            GetFileInformationByHandleEx(
                handle.0,
                class,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
            )
        };
        if let Err(e) = res {
            let e = win_err(e);
            if e.raw_os_error() == Some(ERROR_NO_MORE_FILES) {
                return Ok(());
            }
            return Err(e);
        }
        class = FileIdBothDirectoryInfo;
        let base = buf.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            // SAFETY: the system fills the buffer with a chain of records, each
            // starting at an 8-byte aligned offset inside the buffer.
            let (entry, next) = unsafe {
                let info = base.add(offset).cast::<FILE_ID_BOTH_DIR_INFO>();
                let len = (*info).FileNameLength as usize / 2;
                let name_ptr = std::ptr::addr_of!((*info).FileName).cast::<u16>();
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(name_ptr, len));
                let attributes = (*info).FileAttributes;
                let entry = DirEntry {
                    name,
                    size: (*info).EndOfFile.max(0) as u64,
                    allocated: (*info).AllocationSize.max(0) as u64,
                    modified: filetime_to_unix((*info).LastWriteTime),
                    created: filetime_to_unix((*info).CreationTime),
                    attributes,
                    reparse_tag: if attributes & ATTR_REPARSE != 0 {
                        (*info).EaSize
                    } else {
                        0
                    },
                    file_id: (*info).FileId as u64,
                };
                (entry, (*info).NextEntryOffset as usize)
            };
            if entry.name != "." && entry.name != ".." {
                out.push(entry);
            }
            if next == 0 {
                break;
            }
            offset += next;
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub root: String,
    pub letter: String,
    pub label: String,
    pub file_system: String,
    /// system | data | removable | network | optical | ram
    pub kind: String,
    pub total: u64,
    pub free: u64,
    pub ready: bool,
}

pub fn list_drives() -> Vec<Drive> {
    let system = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".into())
        .to_uppercase();
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = format!("{}:", (b'A' + i) as char);
        let root = format!("{letter}\\");
        let w = wide(&root);
        let ptr = PCWSTR(w.as_ptr());
        // SAFETY: NUL terminated path.
        let ty = unsafe { GetDriveTypeW(ptr) };
        let kind = match ty {
            2 => "removable",
            4 => "network",
            5 => "optical",
            6 => "ram",
            3 if letter == system => "system",
            3 => "data",
            _ => continue,
        };
        let mut drive = Drive {
            root: root.clone(),
            letter,
            label: String::new(),
            file_system: String::new(),
            kind: kind.into(),
            total: 0,
            free: 0,
            ready: false,
        };
        // A disconnected network drive can block for a long time, so it is only
        // listed. Its space is read when the user scans it.
        if ty != 4 {
            let (mut total, mut free) = (0u64, 0u64);
            // SAFETY: out pointers are valid for writes.
            let space = unsafe {
                GetDiskFreeSpaceExW(ptr, None, Some(&mut total), Some(&mut free))
            };
            if space.is_ok() {
                drive.total = total;
                drive.free = free;
                drive.ready = true;
            }
            let mut name = [0u16; 261];
            let mut fs = [0u16; 261];
            // SAFETY: buffers are valid for their lengths.
            let info = unsafe {
                GetVolumeInformationW(ptr, Some(&mut name), None, None, None, Some(&mut fs))
            };
            if info.is_ok() {
                drive.label = from_nul(&name);
                drive.file_system = from_nul(&fs);
            }
        }
        drives.push(drive);
    }
    drives
}

/// Total and free bytes of the volume holding `path`.
pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    let w = wide_path(path);
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: NUL terminated path, valid out pointers.
    unsafe {
        GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), None, Some(&mut total), Some(&mut free)).ok()?;
    }
    Some((total, free))
}

fn from_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

const ERROR_NOT_SAME_DEVICE: i32 = 17;

pub enum RenameOutcome {
    Done,
    DifferentVolume,
}

/// Rename within a volume. Fails if the destination exists. Never overwrites
/// and never falls back to copying.
pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<RenameOutcome> {
    let a = wide_path(from);
    let b = wide_path(to);
    // SAFETY: both strings are NUL terminated.
    let r = unsafe {
        MoveFileExW(
            PCWSTR(a.as_ptr()),
            PCWSTR(b.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    };
    match r {
        Ok(()) => Ok(RenameOutcome::Done),
        Err(e) => {
            let e = win_err(e);
            if e.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE) {
                Ok(RenameOutcome::DifferentVolume)
            } else {
                Err(e)
            }
        }
    }
}

/// Copy a file, keeping attributes, alternate streams and the modified time,
/// then restore the creation time. Fails if the destination exists.
pub fn copy_preserving(from: &Path, to: &Path) -> io::Result<()> {
    let a = wide_path(from);
    let b = wide_path(to);
    // SAFETY: both strings are NUL terminated.
    unsafe { CopyFileW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), true) }.map_err(win_err)?;
    use std::os::windows::fs::MetadataExt;
    let meta = std::fs::metadata(crate::util::long_path(from))?;
    // Failing to copy the creation time does not invalidate the copy.
    let _ = set_creation_time(to, meta.creation_time());
    Ok(())
}

fn set_creation_time(path: &Path, filetime: u64) -> io::Result<()> {
    let w = wide_path(path);
    // SAFETY: NUL terminated path; handle closed by `Handle`.
    unsafe {
        let h = Handle(
            CreateFileW(
                PCWSTR(w.as_ptr()),
                FILE_WRITE_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map_err(win_err)?,
        );
        let ft = FILETIME {
            dwLowDateTime: filetime as u32,
            dwHighDateTime: (filetime >> 32) as u32,
        };
        SetFileTime(h.0, Some(&ft), None, None).map_err(win_err)
    }
}

/// Lower the calling thread's CPU and disk priority (battery friendly mode).
pub fn enter_background_mode() {
    use windows::Win32::System::Threading::*;
    // SAFETY: the pseudo handle of the current thread is always valid.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

/// Physical memory as (total, available) bytes.
pub fn memory_status() -> (u64, u64) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: dwLength is set as required.
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        (m.ullTotalPhys, m.ullAvailPhys)
    } else {
        (0, 0)
    }
}
