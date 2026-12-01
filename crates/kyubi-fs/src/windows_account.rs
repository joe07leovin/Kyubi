//! Win32 boundary for giving a file to another account (see `account.rs`).
use crate::windows::wide;
use std::io;
use std::path::Path;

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

/// Owner `sid`, and the protected DACL of the data folder: Administrators, SYSTEM and `sid`.
pub(super) fn give_to(path: &Path, sid: &[u8]) -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Authorization::{
            ConvertStringSidToSidW, EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT,
            SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
            TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
        },
        Security::{
            DACL_SECURITY_INFORMATION, NO_INHERITANCE, OWNER_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        },
        Storage::FileSystem::FILE_ALL_ACCESS,
    };
    // Best effort: giving a file to oneself needs no privilege; to another account it does, and
    // the call below then says so.
    let _ = enable_restore();
    let directory = std::fs::symlink_metadata(path)?.is_dir();
    let wide_path = wide(path)?;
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
        // SAFETY: the path is terminated; the SID and ACL stay alive; the owner and a protected
        // DACL replace what the file had.
        let status = unsafe {
            SetNamedSecurityInfoW(
                wide_path.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION
                    | DACL_SECURITY_INFORMATION
                    | PROTECTED_DACL_SECURITY_INFORMATION,
                owned.as_mut_ptr().cast(),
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
    };
    // SAFETY: both SIDs were allocated by ConvertStringSidToSidW.
    unsafe {
        LocalFree(admins.cast());
        LocalFree(system.cast());
    }
    result
}

/// Whether the file's owner is `sid` and its DACL is protected with three entries.
pub(super) fn owned_by(path: &Path, sid: &[u8]) -> io::Result<bool> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT},
        Security::{
            DACL_SECURITY_INFORMATION, EqualSid, GetSecurityDescriptorControl,
            OWNER_SECURITY_INFORMATION, SE_DACL_PROTECTED,
        },
    };
    let wide_path = wide(path)?;
    let mut owner = std::ptr::null_mut();
    let mut acl = std::ptr::null_mut();
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: all out pointers are valid; the descriptor owns the returned pointers until freed.
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide_path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut acl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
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
