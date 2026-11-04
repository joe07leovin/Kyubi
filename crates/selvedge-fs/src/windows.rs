//! Narrow Win32 boundary. Every path is owned, NUL-terminated UTF-16.
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, GetDriveTypeW, GetVolumeInformationByHandleW, GetVolumePathNameW,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains NUL",
        ));
    }
    value.push(0);
    Ok(value)
}

pub(super) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let from_wide = wide(from)?;
    let to_wide = wide(to)?;
    // SAFETY: both buffers remain alive and are NUL-terminated. Copy fallback
    // is intentionally absent, so a cross-volume move fails without deletion.
    let ok = unsafe {
        MoveFileExW(
            from_wide.as_ptr(),
            to_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if matches!(error.raw_os_error(), Some(5 | 32)) {
        // MoveFileEx cannot replace a destination with live reader handles.
        // Rust uses FileRenameInfoEx with POSIX semantics on modern Windows,
        // keeping existing readers on the old file and new opens on the new.
        // No remove-first or cross-volume copy fallback is used. This path
        // has the namespace power-loss limitation recorded in ADR 0021.
        std::fs::rename(from, to)
    } else {
        Err(error)
    }
}

pub(super) fn filesystem(dir: &Path) -> io::Result<String> {
    let path = wide(&dir.canonicalize()?)?;
    let mut root = vec![0u16; 32768];
    // SAFETY: path is terminated; root is writable for the stated length.
    if unsafe { GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: GetVolumePathNameW returned a terminated root in this buffer.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
        // DRIVE_FIXED
        return Ok("remote-or-removable".into());
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)?;
    let mut name = [0u16; 256];
    // SAFETY: handle is owned by file; output is valid for its stated size;
    // unused optional output arguments are documented as nullable.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    Ok(String::from_utf16_lossy(&name[..end]).to_ascii_lowercase())
}
