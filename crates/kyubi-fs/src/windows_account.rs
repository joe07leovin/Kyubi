//! Win32 boundary for giving a file to another account (see `account.rs`).
use crate::windows::wide;
use std::io;
use std::path::Path;
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION,
};

/// The SID (as bytes) of the account called `name`.
pub(super) fn resolve_account(name: &str) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::{LookupAccountNameW, SID_NAME_USE};
    if name.is_empty() || name.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not an account name",
        ));
    }
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let (mut sid_len, mut domain_len) = (0_u32, 0_u32);
    let mut kind: SID_NAME_USE = 0;
    // SAFETY: the sizing probe passes null buffers with zero lengths and writes only the lengths.
    unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut sid_len,
            std::ptr::null_mut(),
            &mut domain_len,
            &mut kind,
        )
    };
    if sid_len == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut sid = vec![0_u8; sid_len as usize];
    let mut domain = vec![0_u16; domain_len.max(1) as usize];
    // SAFETY: both buffers are writable for the lengths given, the name is terminated.
    let ok = unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            name.as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut sid_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut kind,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    sid.truncate(sid_len as usize);
    Ok(sid)
}

/// Let the process assign another owner (an elevated token holds the right, switched off).
fn enable_restore() -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{
            AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
            SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token = std::ptr::null_mut();
    // SAFETY: token is a valid out pointer; the process pseudo-handle is borrowed.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let name: Vec<u16> = "SeRestorePrivilege".encode_utf16().chain(Some(0)).collect();
    let mut privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: Default::default(),
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: the name is terminated and the LUID slot is writable.
    let looked = unsafe {
        LookupPrivilegeValueW(
            std::ptr::null(),
            name.as_ptr(),
            &mut privileges.Privileges[0].Luid,
        )
    };
    let result = if looked == 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: token is open with the adjust right; privileges is a complete structure.
        let adjusted = unsafe {
            AdjustTokenPrivileges(
                token,
                0,
                &privileges,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        // ERROR_NOT_ALL_ASSIGNED (1300) comes back as success with a last error.
        if adjusted == 0 || io::Error::last_os_error().raw_os_error() == Some(1300) {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the process cannot assign another owner (run elevated)",
            ))
        } else {
            Ok(())
        }
    };
    // SAFETY: token is the unique handle returned by OpenProcessToken.
    unsafe { CloseHandle(token) };
    result
}

/// What is written: owner `sid`, and a protected DACL.
const GIVEN: OBJECT_SECURITY_INFORMATION =
    OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;

/// Owner `sid`, and the protected DACL of the data folder: Administrators, SYSTEM and `sid`.
pub(super) fn give_to(path: &Path, sid: &[u8]) -> io::Result<()> {
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
    // Best effort: giving a file to oneself needs no privilege; to another account it does, and
    // the call below then says so.
    let _ = enable_restore();
    let directory = std::fs::symlink_metadata(path)?.is_dir();
    let wide_path = wide(path)?;
    with_protected_acl(sid, directory, |owner, acl| {
        // SAFETY: the path is terminated; the SID and ACL stay alive for the call; the owner and
        // a protected DACL replace what the file had.
        unsafe {
            SetNamedSecurityInfoW(
                wide_path.as_ptr(),
                SE_FILE_OBJECT,
                GIVEN,
                owner,
                std::ptr::null_mut(),
                acl,
                std::ptr::null(),
            )
        }
    })
}

/// [`give_to`] through an open handle (opened with `WRITE_OWNER` and `WRITE_DAC`): the object
/// the handle holds is the one changed, whatever its path now names.
pub(super) fn give_handle(file: &std::fs::File, sid: &[u8], directory: bool) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
    with_protected_acl(sid, directory, |owner, acl| {
        // SAFETY: the handle is open and owned by `file`; the SID and ACL stay alive for the
        // call.
        unsafe {
            SetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                GIVEN,
                owner,
                std::ptr::null_mut(),
                acl,
                std::ptr::null(),
            )
        }
    })
}

/// Let an elevated process hand objects to another account (best effort, as in [`give_to`]).
pub(super) fn may_give() {
    let _ = enable_restore();
}

/// Build the protected DACL (Administrators, SYSTEM and `sid`, full access) and call `set` with
/// the owner SID and that DACL; `set` returns a Win32 status.
fn with_protected_acl(
    sid: &[u8],
    directory: bool,
    set: impl FnOnce(*mut core::ffi::c_void, *const windows_sys::Win32::Security::ACL) -> u32,
) -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Authorization::{
            ConvertStringSidToSidW, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SET_ACCESS,
            SetEntriesInAclW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
        },
        Security::{NO_INHERITANCE, SUB_CONTAINERS_AND_OBJECTS_INHERIT},
        Storage::FileSystem::FILE_ALL_ACCESS,
    };
    let mut owned = sid.to_vec();
    let mut admins = std::ptr::null_mut();
    let mut system = std::ptr::null_mut();
    let first: Vec<u16> = "BA".encode_utf16().chain(Some(0)).collect();
    let second: Vec<u16> = "SY".encode_utf16().chain(Some(0)).collect();
    // SAFETY: the strings are terminated; the API allocates the SIDs, freed below.
    let converted = unsafe {
        ConvertStringSidToSidW(first.as_ptr(), &mut admins) != 0
            && ConvertStringSidToSidW(second.as_ptr(), &mut system) != 0
    };
    if !converted {
        let error = io::Error::last_os_error();
        // SAFETY: each is null or allocated by ConvertStringSidToSidW.
        unsafe {
            LocalFree(admins.cast());
            LocalFree(system.cast());
        }
        return Err(error);
    }
    let entry = |sid: *mut core::ffi::c_void| EXPLICIT_ACCESS_W {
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
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid.cast(),
        },
    };
    let entries = [
        entry(admins),
        entry(system),
        entry(owned.as_mut_ptr().cast()),
    ];
    let mut acl = std::ptr::null_mut();
    // SAFETY: the three SIDs stay alive for the call; no old ACL; the API allocates acl.
    let status = unsafe { SetEntriesInAclW(3, entries.as_ptr(), std::ptr::null(), &mut acl) };
    let result = if status != 0 {
        Err(io::Error::from_raw_os_error(status as i32))
    } else {
        let status = set(owned.as_mut_ptr().cast(), acl);
        // SAFETY: acl was allocated by SetEntriesInAclW and is no longer in use.
        unsafe { LocalFree(acl.cast()) };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    };
    // SAFETY: both SIDs were allocated by ConvertStringSidToSidW.
    unsafe {
        LocalFree(admins.cast());
        LocalFree(system.cast());
    }
    result
}

/// What is read back: the owner and the DACL.
const READ: OBJECT_SECURITY_INFORMATION = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;

/// Whether the file's owner is `sid` and its DACL is protected with three entries.
pub(super) fn owned_by(path: &Path, sid: &[u8]) -> io::Result<bool> {
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    let wide_path = wide(path)?;
    held_by(sid, |owner, acl, descriptor| {
        // SAFETY: all out pointers are valid; the descriptor owns the returned pointers until
        // freed.
        unsafe {
            GetNamedSecurityInfoW(
                wide_path.as_ptr(),
                SE_FILE_OBJECT,
                READ,
                owner,
                std::ptr::null_mut(),
                acl,
                std::ptr::null_mut(),
                descriptor,
            )
        }
    })
}

/// [`owned_by`] through an open handle (opened with `READ_CONTROL`).
pub(super) fn handle_owned_by(file: &std::fs::File, sid: &[u8]) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    held_by(sid, |owner, acl, descriptor| {
        // SAFETY: the handle is open and owned by `file`; all out pointers are valid.
        unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                READ,
                owner,
                std::ptr::null_mut(),
                acl,
                std::ptr::null_mut(),
                descriptor,
            )
        }
    })
}

/// Read the owner and DACL with `read` (a Win32 status back) and check them against `sid`.
fn held_by(
    sid: &[u8],
    read: impl FnOnce(
        *mut windows_sys::Win32::Security::PSID,
        *mut *mut windows_sys::Win32::Security::ACL,
        *mut windows_sys::Win32::Security::PSECURITY_DESCRIPTOR,
    ) -> u32,
) -> io::Result<bool> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{EqualSid, GetSecurityDescriptorControl, SE_DACL_PROTECTED},
    };
    let mut owner = std::ptr::null_mut();
    let mut acl = std::ptr::null_mut();
    let mut descriptor = std::ptr::null_mut();
    let status = read(&mut owner, &mut acl, &mut descriptor);
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let (mut control, mut revision) = (0, 0);
    // SAFETY: descriptor and acl are alive until LocalFree; sid is a complete SID copy.
    let (same, count, got) = unsafe {
        (
            EqualSid(owner, sid.as_ptr().cast_mut().cast()) != 0,
            if acl.is_null() { 0 } else { (*acl).AceCount },
            GetSecurityDescriptorControl(descriptor, &mut control, &mut revision),
        )
    };
    // SAFETY: descriptor was allocated by GetNamedSecurityInfoW.
    unsafe { LocalFree(descriptor) };
    Ok(same && got != 0 && count == 3 && control & SE_DACL_PROTECTED != 0)
}
