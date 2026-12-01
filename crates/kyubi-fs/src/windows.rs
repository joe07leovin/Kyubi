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

pub(super) fn wide(path: &Path) -> io::Result<Vec<u16>> {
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

/// An open plain folder: a handle opened on the folder itself (a reparse point is opened as
/// the link it is, never followed), checked to be a folder that stands for itself, and listed
/// through that handle.
pub(super) struct PlainDir {
    file: std::fs::File,
    /// Entries of the last read of the handle not yet given out.
    pending: std::collections::VecDeque<crate::DirEntry>,
    /// Whether the next read starts the listing again.
    first: bool,
    finished: bool,
}

/// Bytes of one read of a folder's entries (a `u64` buffer, so entries are 8-aligned).
const READ_WORDS: usize = 8 * 1024;

/// Rights every folder handle is opened with: listing, and reading the attribute tag the check
/// below needs (`GetFileInformationByHandleEx` with `FileAttributeTagInfo` fails without it).
fn folder_access() -> u32 {
    use windows_sys::Win32::Storage::FileSystem::{FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES};
    FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES
}

pub(super) fn open(path: &Path) -> io::Result<Option<PlainDir>> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let file = match std::fs::OpenOptions::new()
        .access_mode(folder_access())
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    plain(file)
}

/// What the open handle is: whether it is a folder, and whether it stands for another path (a
/// symbolic link, a junction or mount point).
fn what_is(file: &std::fs::File) -> io::Result<(bool, bool)> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
        FileAttributeTagInfo, GetFileInformationByHandleEx,
    };
    // SAFETY: FILE_ATTRIBUTE_TAG_INFO is two integers, valid when all zero.
    let mut info: FILE_ATTRIBUTE_TAG_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open and owned by `file`; `info` is a valid output of the size given.
    let read = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            std::ptr::addr_of_mut!(info).cast(),
            std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
        crate::stands_for_another_path(
            info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0,
            || Ok(Some(info.ReparseTag)),
        ),
    ))
}

fn listed(file: std::fs::File) -> PlainDir {
    PlainDir {
        file,
        pending: std::collections::VecDeque::new(),
        first: true,
        finished: false,
    }
}

/// `Some` when the open handle is a folder that stands for itself.
fn plain(file: std::fs::File) -> io::Result<Option<PlainDir>> {
    let (folder, link) = what_is(&file)?;
    Ok((folder && !link).then(|| listed(file)))
}

/// How many names the open file has (more than one: a hard link).
fn names_of(file: &std::fs::File) -> io::Result<u32> {
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    // SAFETY: BY_HANDLE_FILE_INFORMATION is plain integers, valid when all zero.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open and owned by `file`; `info` is a valid output.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks)
}

impl PlainDir {
    /// Open `name` relative to this folder's handle (`RootDirectory`), so a parent swapped for a
    /// junction after it was opened is never followed: the name is looked up in the folder the
    /// handle holds. The child itself is opened as the link it may be (`FILE_OPEN_REPARSE_POINT`)
    /// and refused by the tag check.
    pub(super) fn open_child(&self, name: &str) -> io::Result<Option<PlainDir>> {
        use windows_sys::Wdk::Storage::FileSystem::{
            FILE_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
        };
        use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
        match self.open_relative(
            name,
            folder_access() | SYNCHRONIZE,
            FILE_OPEN_REPARSE_POINT | FILE_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT,
        )? {
            Some(file) => plain(file),
            None => Ok(None),
        }
    }

    /// The entry `name` of this folder, opened through this folder's handle as the link it may
    /// be, with the rights to hand it over (owner and access list) and, for a folder, to list it.
    /// A link, or a file with more than one name (a hard link), is never handed over.
    pub(super) fn open_to_give(&self, name: &str) -> io::Result<crate::give_tree::Opened> {
        use crate::give_tree::Opened;
        use windows_sys::Wdk::Storage::FileSystem::{
            FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
        };
        use windows_sys::Win32::Storage::FileSystem::{
            READ_CONTROL, SYNCHRONIZE, WRITE_DAC, WRITE_OWNER,
        };
        let Some(file) = self.open_relative(
            name,
            folder_access() | READ_CONTROL | WRITE_DAC | WRITE_OWNER | SYNCHRONIZE,
            FILE_OPEN_REPARSE_POINT | FILE_OPEN_FOR_BACKUP_INTENT | FILE_SYNCHRONOUS_IO_NONALERT,
        )?
        else {
            return Ok(Opened::Missing);
        };
        let (folder, link) = what_is(&file)?;
        Ok(if link {
            Opened::Link
        } else if folder {
            Opened::Dir(crate::PlainDir::from_inner(listed(file)))
        } else if names_of(&file)? != 1 {
            Opened::Link
        } else {
            Opened::File(file)
        })
    }

    pub(super) fn handle(&self) -> &std::fs::File {
        &self.file
    }

    fn open_relative(
        &self,
        name: &str,
        access: u32,
        options: u32,
    ) -> io::Result<Option<std::fs::File>> {
        use windows_sys::Wdk::Storage::FileSystem::FILE_OPEN;
        open_at(&self.file, name, access, FILE_OPEN, options)
    }

    pub(super) fn into_handle(self) -> std::fs::File {
        self.file
    }

    /// Read the next run of entries from the handle into `pending`.
    fn fill(&mut self) -> io::Result<()> {
        fill(self)
    }
}

/// Open `name` in the folder `dir` holds (`RootDirectory`), never through a path, with the
/// create `disposition` given. `None` when there is no such entry (or, with
/// `FILE_DIRECTORY_FILE`, it is not a folder).
fn open_at(
    dir: &std::fs::File,
    name: &str,
    access: u32,
    disposition: u32,
    options: u32,
) -> io::Result<Option<std::fs::File>> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Wdk::{Foundation::OBJECT_ATTRIBUTES, Storage::FileSystem::NtCreateFile};
    use windows_sys::Win32::{
        Foundation::{
            OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, STATUS_NOT_A_DIRECTORY,
            STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_PATH_NOT_FOUND, STATUS_SUCCESS,
            UNICODE_STRING,
        },
        Storage::FileSystem::{
            FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        },
        System::IO::IO_STATUS_BLOCK,
    };
    let mut units: Vec<u16> = name.encode_utf16().collect();
    let bytes = units
        .len()
        .checked_mul(2)
        .and_then(|n| u16::try_from(n).ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "folder name too long"))?;
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: units.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: dir.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: std::ptr::null(),
        SecurityQualityOfService: std::ptr::null(),
    };
    let mut handle = std::ptr::null_mut();
    let mut status_block = IO_STATUS_BLOCK::default();
    // SAFETY: every pointer is to a live local; `RootDirectory` is the open handle owned by
    // `dir`, which outlives the call; the name buffer holds `Length` bytes.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut status_block,
            std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            disposition,
            options,
            std::ptr::null(),
            0,
        )
    };
    if status != STATUS_SUCCESS {
        if [
            STATUS_OBJECT_NAME_NOT_FOUND,
            STATUS_OBJECT_PATH_NOT_FOUND,
            STATUS_NOT_A_DIRECTORY,
        ]
        .contains(&status)
        {
            return Ok(None);
        }
        // SAFETY: a plain conversion of a status code, no pointers.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    // SAFETY: NtCreateFile succeeded, so `handle` is a new open handle that nothing else owns.
    Ok(Some(unsafe { std::fs::File::from_raw_handle(handle) }))
}

fn fill(this: &mut PlainDir) -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::ERROR_NO_MORE_FILES,
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO,
            FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, GetFileInformationByHandleEx,
        },
    };
    let mut buffer = vec![0u64; READ_WORDS];
    let bytes = buffer.len() * std::mem::size_of::<u64>();
    let class = if std::mem::take(&mut this.first) {
        FileIdBothDirectoryRestartInfo
    } else {
        FileIdBothDirectoryInfo
    };
    // SAFETY: the handle is open and owned by `this.file`; the buffer is valid for `bytes`.
    let read = unsafe {
        GetFileInformationByHandleEx(
            this.file.as_raw_handle(),
            class,
            buffer.as_mut_ptr().cast(),
            bytes as u32,
        )
    };
    if read == 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == i32::try_from(ERROR_NO_MORE_FILES).ok() {
            this.finished = true;
            return Ok(());
        }
        return Err(e);
    }
    let base = buffer.as_ptr().cast::<u8>();
    let name_at = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    let mut at = 0usize;
    loop {
        if at + name_at > bytes {
            return Err(io::Error::other("a folder listing is cut short"));
        }
        // SAFETY: `at` is where the previous entry said the next one begins, inside the
        // buffer (checked above); the struct is plain integers, read without alignment.
        let info: FILE_ID_BOTH_DIR_INFO = unsafe { std::ptr::read_unaligned(base.add(at).cast()) };
        let length = info.FileNameLength as usize;
        if at + name_at + length > bytes {
            return Err(io::Error::other("a folder listing is cut short"));
        }
        let mut units = vec![0u16; length / 2];
        // SAFETY: the name's `length` bytes are inside the buffer (checked above) and `units`
        // holds `length / 2` units; the regions do not overlap.
        unsafe {
            std::ptr::copy_nonoverlapping(
                base.add(at + name_at),
                units.as_mut_ptr().cast::<u8>(),
                length / 2 * 2,
            );
        }
        if let Ok(name) = String::from_utf16(&units)
            && name != "."
            && name != ".."
        {
            let flagged = info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            // For a reparse point the entry's extended-attribute size is its tag.
            let surrogate = crate::stands_for_another_path(flagged, || Ok(Some(info.EaSize)));
            let kind = if surrogate {
                crate::EntryKind::Other
            } else if info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                crate::EntryKind::Dir
            } else {
                crate::EntryKind::File
            };
            // FILETIME counts 100 ns from 1601; the Unix epoch is 11_644_473_600 s later.
            let modified_ms = (info.LastWriteTime / 10_000) - 11_644_473_600_000;
            this.pending.push_back(crate::DirEntry {
                name,
                kind,
                len: u64::try_from(info.EndOfFile).unwrap_or_default(),
                modified_ms,
            });
        }
        if info.NextEntryOffset == 0 {
            break;
        }
        at += info.NextEntryOffset as usize;
    }
    Ok(())
}

/// Rights a held folder is opened with: listing it, making, renaming and removing its entries,
/// and handing it over (owner and access list).
fn hold_access() -> u32 {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_DELETE_CHILD, FILE_TRAVERSE, READ_CONTROL,
        SYNCHRONIZE, WRITE_DAC, WRITE_OWNER,
    };
    folder_access()
        | FILE_ADD_FILE
        | FILE_ADD_SUBDIRECTORY
        | FILE_TRAVERSE
        | FILE_DELETE_CHILD
        | READ_CONTROL
        | WRITE_DAC
        | WRITE_OWNER
        | SYNCHRONIZE
}

/// Options of every open in a held folder: the entry itself is opened, never what a reparse
/// point stands for; the handle is synchronous (std's positional reads and writes need that);
/// an Administrator's enabled backup and restore privileges apply.
fn held_options() -> u32 {
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
    };
    FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_FOR_BACKUP_INTENT
}

/// The trusted folder at `path`, opened as the entry it is with the rights a held folder needs.
pub(super) fn open_to_hold_path(path: &Path) -> io::Result<crate::give_tree::Opened> {
    use crate::give_tree::Opened;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let file = match std::fs::OpenOptions::new()
        .access_mode(hold_access())
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Opened::Missing),
        Err(e) => return Err(e),
    };
    held_kind(file)
}

fn held_kind(file: std::fs::File) -> io::Result<crate::give_tree::Opened> {
    use crate::give_tree::Opened;
    let (folder, link) = what_is(&file)?;
    Ok(if link {
        Opened::Link
    } else if folder {
        Opened::Dir(crate::PlainDir::from_inner(listed(file)))
    } else if names_of(&file)? != 1 {
        Opened::Link
    } else {
        Opened::File(file)
    })
}

impl PlainDir {
    /// The entry `name`, opened through this folder's handle as the entry it is, with the rights
    /// a held folder needs.
    pub(super) fn open_to_hold(&self, name: &str) -> io::Result<crate::give_tree::Opened> {
        use windows_sys::Wdk::Storage::FileSystem::FILE_OPEN;
        match open_at(&self.file, name, hold_access(), FILE_OPEN, held_options())? {
            Some(file) => held_kind(file),
            None => Ok(crate::give_tree::Opened::Missing),
        }
    }
}

/// The folder itself again, listed from its start (a second handle to the same open folder).
pub(super) fn again(dir: &std::fs::File) -> io::Result<PlainDir> {
    Ok(listed(dir.try_clone()?))
}

pub(super) fn make_child(dir: &std::fs::File, name: &str) -> io::Result<()> {
    use windows_sys::Wdk::Storage::FileSystem::{FILE_CREATE, FILE_DIRECTORY_FILE};
    open_at(
        dir,
        name,
        hold_access(),
        FILE_CREATE,
        FILE_DIRECTORY_FILE | held_options(),
    )?
    .map(drop)
    .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Make `name`, failing if anything (a link too) is there; the handle may hand the file over.
pub(super) fn create_file(dir: &std::fs::File, name: &str) -> io::Result<std::fs::File> {
    use windows_sys::Wdk::Storage::FileSystem::{FILE_CREATE, FILE_NON_DIRECTORY_FILE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_GENERIC_READ, FILE_GENERIC_WRITE, WRITE_DAC, WRITE_OWNER,
    };
    open_at(
        dir,
        name,
        FILE_GENERIC_READ | FILE_GENERIC_WRITE | WRITE_DAC | WRITE_OWNER,
        FILE_CREATE,
        FILE_NON_DIRECTORY_FILE | held_options(),
    )?
    .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Open the plain file `name`: a link, a file with a second name, or a folder is refused,
/// checked on the object that was opened.
pub(super) fn open_file(dir: &std::fs::File, name: &str, write: bool) -> io::Result<std::fs::File> {
    use windows_sys::Wdk::Storage::FileSystem::FILE_OPEN;
    use windows_sys::Win32::Storage::FileSystem::{FILE_GENERIC_READ, FILE_GENERIC_WRITE};
    let access = if write {
        FILE_GENERIC_READ | FILE_GENERIC_WRITE
    } else {
        FILE_GENERIC_READ
    };
    let file = open_at(dir, name, access, FILE_OPEN, held_options())?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let (folder, link) = what_is(&file)?;
    if link || names_of(&file)? != 1 {
        return Err(crate::held_dir::refused(name, true));
    }
    if folder {
        return Err(crate::held_dir::refused(name, false));
    }
    Ok(file)
}

/// An entry opened to be renamed or removed: the entry itself, never what it stands for.
fn open_to_change(dir: &std::fs::File, name: &str) -> io::Result<std::fs::File> {
    use windows_sys::Wdk::Storage::FileSystem::FILE_OPEN;
    use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_READ_ATTRIBUTES, SYNCHRONIZE};
    open_at(
        dir,
        name,
        DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        FILE_OPEN,
        held_options(),
    )?
    .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// `FILE_RENAME_FLAG_REPLACE_IF_EXISTS` and `FILE_RENAME_FLAG_POSIX_SEMANTICS` (winbase.h; the
/// constants live in a windows-sys feature this crate does not otherwise need).
const RENAME_REPLACE: u32 = 0x1;
const RENAME_POSIX: u32 = 0x2;

/// Whether the file system refused an extended information class it does not know.
fn not_known(e: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED};
    [ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED]
        .iter()
        .any(|code| e.raw_os_error() == i32::try_from(*code).ok())
}

/// Rename within the folder, the new name looked up in the folder the handle holds
/// (`RootDirectory`, which only the native call takes). POSIX semantics first (a reader holding
/// the old file keeps it), as std does; a file system without them takes the plain replace.
pub(super) fn rename_in(dir: &std::fs::File, from: &str, to: &str) -> io::Result<()> {
    rename_at(dir, from, to, true)
}

/// Rename within the folder, refused when anything (a link too) is at `to`.
pub(super) fn rename_new(dir: &std::fs::File, from: &str, to: &str) -> io::Result<()> {
    rename_at(dir, from, to, false)
}

fn rename_at(dir: &std::fs::File, from: &str, to: &str, replace: bool) -> io::Result<()> {
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_RENAME_INFORMATION, FileRenameInformation, FileRenameInformationEx,
        NtSetInformationFile,
    };
    use windows_sys::Win32::Foundation::{
        RtlNtStatusToDosError, STATUS_INVALID_INFO_CLASS, STATUS_INVALID_PARAMETER,
        STATUS_NOT_SUPPORTED, STATUS_SUCCESS,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    let file = open_to_change(dir, from)?;
    let units: Vec<u16> = to.encode_utf16().collect();
    let name_at = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let bytes = units.len() * 2;
    let total = (name_at + bytes).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
    let length = u32::try_from(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "name too long"))?;
    let set = |ex: bool| -> i32 {
        let mut buffer = vec![0u64; total.div_ceil(8)];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        // SAFETY: the buffer is 8-aligned and at least `total` bytes, which holds the header and
        // the name; the fields written are plain integers and a handle.
        unsafe {
            if ex {
                (*info).Anonymous.Flags = if replace {
                    RENAME_REPLACE | RENAME_POSIX
                } else {
                    RENAME_POSIX
                };
            } else {
                (*info).Anonymous.ReplaceIfExists = replace;
            }
            (*info).RootDirectory = dir.as_raw_handle();
            (*info).FileNameLength = length;
            std::ptr::copy_nonoverlapping(
                units.as_ptr().cast::<u8>(),
                buffer.as_mut_ptr().cast::<u8>().add(name_at),
                bytes,
            );
        }
        let class = if ex {
            FileRenameInformationEx
        } else {
            FileRenameInformation
        };
        let mut status_block = IO_STATUS_BLOCK::default();
        // SAFETY: the handle is open with DELETE access; the buffer is valid for `total` bytes;
        // `RootDirectory` is the open handle owned by `dir`, which outlives the call.
        unsafe {
            NtSetInformationFile(
                file.as_raw_handle(),
                &mut status_block,
                buffer.as_ptr().cast(),
                total as u32,
                class,
            )
        }
    };
    let mut status = set(true);
    if [
        STATUS_INVALID_INFO_CLASS,
        STATUS_INVALID_PARAMETER,
        STATUS_NOT_SUPPORTED,
    ]
    .contains(&status)
    {
        status = set(false);
    }
    if status == STATUS_SUCCESS {
        Ok(())
    } else {
        // SAFETY: a plain conversion of a status code, no pointers.
        let code = unsafe { RtlNtStatusToDosError(status) };
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

/// `FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE` (winbase.h).
const DISPOSITION_IGNORE_READONLY: u32 = 0x10;

/// Remove the entry `name` (a link is removed itself, never what it names): POSIX semantics
/// first (the name is gone at once), the plain delete on a file system without them.
pub(super) fn remove_in(dir: &std::fs::File, name: &str) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO,
        FILE_DISPOSITION_INFO_EX, FileDispositionInfo, FileDispositionInfoEx,
        SetFileInformationByHandle,
    };
    let file = open_to_change(dir, name)?;
    let ex = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | DISPOSITION_IGNORE_READONLY,
    };
    // SAFETY: the handle is open with DELETE access; `ex` is a valid input of the size given.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfoEx,
            std::ptr::addr_of!(ex).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    if ok != 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if !not_known(&e) {
        return Err(e);
    }
    let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: as above, with the plain disposition.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            std::ptr::addr_of!(plain).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// A folder's entries are made durable by the file system's own journal (ADR 0021, as
/// `crate::sync_dir`): nothing to flush through the folder's handle.
pub(super) fn sync(_dir: &std::fs::File) -> io::Result<()> {
    Ok(())
}

impl Iterator for PlainDir {
    type Item = io::Result<crate::DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(entry) = self.pending.pop_front() {
                return Some(Ok(entry));
            }
            if self.finished {
                return None;
            }
            if let Err(e) = self.fill() {
                self.finished = true;
                return Some(Err(e));
            }
        }
    }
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
