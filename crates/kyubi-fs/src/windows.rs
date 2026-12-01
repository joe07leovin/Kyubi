//! Narrow Win32 boundary. Every path is owned, NUL-terminated UTF-16.
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, GetDriveTypeW,
    GetVolumeInformationByHandleW, GetVolumePathNameW, MOVEFILE_REPLACE_EXISTING,
    MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    // Win32 APIs do not all opt into long paths merely because Rust file I/O
    // does. Resolve relative components before adding the extended-length prefix;
    // unlike canonicalize this also works for a not-yet-published destination.
    let absolute = std::path::absolute(path)?;
    let mut value: Vec<u16> = absolute.as_os_str().encode_wide().collect();
    if value.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains NUL",
        ));
    }
    let extended: Vec<u16> = r"\\?\".encode_utf16().collect();
    let device: Vec<u16> = r"\\.\".encode_utf16().collect();
    if !value.starts_with(&extended) && !value.starts_with(&device) {
        let unc: Vec<u16> = r"\\".encode_utf16().collect();
        value = if value.starts_with(&unc) {
            r"\\?\UNC\"
                .encode_utf16()
                .chain(value.into_iter().skip(unc.len()))
                .collect()
        } else {
            extended.into_iter().chain(value).collect()
        };
    }
    value.push(0);
    Ok(value)
}

pub(super) fn reparse_tag(path: &Path) -> io::Result<Option<u32>> {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FindClose, FindFirstFileW, WIN32_FIND_DATAW,
        },
    };
    let path = wide(path)?;
    // SAFETY: WIN32_FIND_DATAW is plain integers and arrays, valid when all zero.
    let mut found: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    // SAFETY: the path is owned and NUL terminated; `found` is a valid output.
    let handle = unsafe { FindFirstFileW(path.as_ptr(), &mut found) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle came from a successful FindFirstFileW and is closed once.
    unsafe { FindClose(handle) };
    Ok((found.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0).then_some(found.dwReserved0))
}

pub(super) fn volume_bytes(path: &Path) -> io::Result<super::VolumeBytes> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path = wide(path)?;
    let (mut available, mut total, mut free) = (0, 0, 0);
    // SAFETY: the path is owned and NUL terminated; all outputs are valid u64 pointers.
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, &mut total, &mut free) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(super::VolumeBytes {
        total,
        free,
        available,
    })
}

pub(super) fn owner_only(path: &Path) -> io::Result<()> {
    restrict_access(path, false)
}
pub(super) fn private_directory(path: &Path) -> io::Result<()> {
    restrict_access(path, true)
}
fn restrict_access(path: &Path, directory: bool) -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::Authorization::{
            EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW,
            SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
        },
        Security::{
            DACL_SECURITY_INFORMATION, GetTokenInformation, NO_INHERITANCE,
            PROTECTED_DACL_SECURITY_INFORMATION, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::FILE_ALL_ACCESS,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let path = wide(path)?;
    let mut token = std::ptr::null_mut();
    // SAFETY: token is a valid out pointer; the process pseudo-handle is borrowed.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let result = (|| {
        let mut size = 0;
        // SAFETY: the null sizing probe writes only to size.
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0u64; (size as usize).div_ceil(std::mem::size_of::<u64>())];
        // SAFETY: storage is aligned for TOKEN_USER and has at least size bytes.
        if unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                storage.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the successful call returned TOKEN_USER; its SID points into storage.
        let sid = unsafe { (*(storage.as_ptr().cast::<TOKEN_USER>())).User.Sid };
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: FILE_ALL_ACCESS,
            grfAccessMode: SET_ACCESS,
            grfInheritance: if directory {
                SUB_CONTAINERS_AND_OBJECTS_INHERIT
            } else {
                NO_INHERITANCE
            },
            Trustee: TRUSTEE_W {
                pMultipleTrustee: std::ptr::null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_USER,
                ptstrName: sid.cast(),
            },
        };
        let mut acl = std::ptr::null_mut();
        // SAFETY: entry's SID remains alive, old ACL is absent; API allocates acl.
        let status = unsafe { SetEntriesInAclW(1, &entry, std::ptr::null(), &mut acl) };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        // SAFETY: path is terminated; SID and allocated ACL remain alive. Replaces
        // inherited/explicit grants with this one user; ownership is unchanged.
        let status = unsafe {
            SetNamedSecurityInfoW(
                path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                acl,
                std::ptr::null(),
            )
        };
        // SAFETY: acl was allocated by SetEntriesInAclW and is no longer in use.
        unsafe { LocalFree(acl.cast()) };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    })();
    // SAFETY: token is the unique handle returned by OpenProcessToken.
    unsafe { CloseHandle(token) };
    result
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

/// A package file held open for reading so that nobody can write it while held (no write
/// sharing), with its volume and file id. Delete sharing is allowed so the owner can still
/// remove or replace an installed package folder (and a process-wide cache never pins folders
/// for the life of the process); a removed or replaced file has no name or another file id,
/// so `holds` turns false and the file is verified again.
#[derive(Debug)]
pub(super) struct Held {
    _file: std::fs::File,
    id: (u64, [u8; 16]),
}
impl Held {
    pub(super) fn take(path: &Path) -> io::Result<Self> {
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
        // No FILE_SHARE_WRITE: an open for writing fails while this handle lives, and one
        // already open makes this open fail. A rename or delete is allowed and detected.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        let id = file_id(&file)?;
        Ok(Self { _file: file, id })
    }
    pub(super) fn holds(&self, path: &Path) -> bool {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        std::fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .and_then(|probe| file_id(&probe))
            .is_ok_and(|id| id == self.id)
    }
    /// Whether file (an open handle) is the file this evidence was taken of.
    pub(super) fn is(&self, file: &std::fs::File) -> bool {
        file_id(file).is_ok_and(|id| id == self.id)
    }
}
fn file_id(file: &std::fs::File) -> io::Result<(u64, [u8; 16])> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the handle is owned by file; info is a writable FILE_ID_INFO of the stated size.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            std::ptr::addr_of_mut!(info).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((info.VolumeSerialNumber, info.FileId.Identifier))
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod private_file_tests {
    use super::*;
    #[test]
    fn private_file_has_one_protected_owner_ace_and_keeps_its_contents() {
        use windows_sys::Win32::{
            Foundation::LocalFree,
            Security::{
                ACCESS_ALLOWED_ACE,
                Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT},
                DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetSecurityDescriptorControl,
                OWNER_SECURITY_INFORMATION, SE_DACL_PROTECTED,
            },
            Storage::FileSystem::FILE_ALL_ACCESS,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-key");
        std::fs::write(&path, b"disposable fixture").unwrap();
        owner_only(&path).unwrap();
        let path_wide = wide(&path).unwrap();
        let mut owner = std::ptr::null_mut();
        let mut acl = std::ptr::null_mut();
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: all out pointers are valid; API allocates the descriptor that
        // owns the returned owner/ACL pointers until LocalFree below.
        let status = unsafe {
            GetNamedSecurityInfoW(
                path_wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | OWNER_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut acl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(status, 0);
        let mut ace = std::ptr::null_mut();
        let mut control = 0;
        let mut revision = 0;
        // SAFETY: descriptor/ACL were returned by GetNamedSecurityInfoW and remain alive.
        let (count, got_ace, got_control) = unsafe {
            (
                (*acl).AceCount,
                GetAce(acl, 0, &mut ace),
                GetSecurityDescriptorControl(descriptor, &mut control, &mut revision),
            )
        };
        assert_ne!(got_ace, 0);
        assert_ne!(got_control, 0);
        // SAFETY: the ACL has an allowed ACE created by owner_only. Its SID
        // starts at SidStart and is owned by descriptor until LocalFree.
        let (mask, is_owner) = unsafe {
            let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
            (
                (*allowed).Mask,
                EqualSid(owner, std::ptr::addr_of_mut!((*allowed).SidStart).cast()),
            )
        };
        // SAFETY: descriptor was allocated by GetNamedSecurityInfoW.
        unsafe { LocalFree(descriptor) };
        assert_eq!(count, 1);
        assert_eq!(mask, FILE_ALL_ACCESS);
        assert_ne!(is_owner, 0);
        assert_ne!(control & SE_DACL_PROTECTED, 0);
        assert_eq!(std::fs::read(&path).unwrap(), b"disposable fixture");
    }
}
