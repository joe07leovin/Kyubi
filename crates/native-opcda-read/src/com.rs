//! The OPC DA transport through COM (Windows only). Interface identifiers and method orders are
//! from the OPC Foundation's published DA 2.05 interfaces; only the read paths are bound: the
//! write method's vtable slot is an opaque pointer this code never calls.
#![allow(unsafe_code, non_snake_case, clippy::upper_case_acronyms)]
use super::{DaValue, Item, Server, filetime_ms};
use core::ffi::c_void;
use windows_sys::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CLSCTX_REMOTE_SERVER, CLSIDFromProgID, COINIT_MULTITHREADED, COSERVERINFO,
    CoCreateInstanceEx, CoInitializeEx, CoTaskMemFree, MULTI_QI,
};
use windows_sys::Win32::System::Variant::{VARIANT, VariantClear};
use windows_sys::core::{GUID, HRESULT};

const IID_IOPCSERVER: GUID = GUID::from_u128(0x39c13a4d_011e_11d0_9675_0020afd8adb3);
const IID_IOPCITEMMGT: GUID = GUID::from_u128(0x39c13a54_011e_11d0_9675_0020afd8adb3);
const IID_IOPCSYNCIO: GUID = GUID::from_u128(0x39c13a52_011e_11d0_9675_0020afd8adb3);
const IID_IOPCBROWSESERVERADDRESSSPACE: GUID =
    GUID::from_u128(0x39c13a4f_011e_11d0_9675_0020afd8adb3);

type Opaque = *const c_void;

#[repr(C)]
struct Unknown {
    QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    Release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IOPCServer {
    base: Unknown,
    #[allow(clippy::type_complexity)]
    AddGroup: unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        i32,
        u32,
        u32,
        *const i32,
        *const f32,
        u32,
        *mut u32,
        *mut u32,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    GetErrorString: Opaque,
    GetGroupByName: Opaque,
    GetStatus: Opaque,
    RemoveGroup: Opaque,
    CreateGroupEnumerator: Opaque,
}

#[repr(C)]
struct OPCITEMDEF {
    szAccessPath: *const u16,
    szItemID: *const u16,
    bActive: i32,
    hClient: u32,
    dwBlobSize: u32,
    pBlob: *const u8,
    vtRequestedDataType: u16,
    wReserved: u16,
}

#[repr(C)]
struct OPCITEMRESULT {
    hServer: u32,
    vtCanonicalDataType: u16,
    wReserved: u16,
    dwAccessRights: u32,
    dwBlobSize: u32,
    pBlob: *mut u8,
}

#[repr(C)]
struct IOPCItemMgt {
    base: Unknown,
    AddItems: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const OPCITEMDEF,
        *mut *mut OPCITEMRESULT,
        *mut *mut HRESULT,
    ) -> HRESULT,
    ValidateItems: Opaque,
    RemoveItems: Opaque,
    SetActiveState: Opaque,
    SetClientHandles: Opaque,
    SetDatatypes: Opaque,
    CreateEnumerator: Opaque,
}

#[repr(C)]
struct OPCITEMSTATE {
    hClient: u32,
    ftTimeStamp: u64,
    wQuality: u16,
    wReserved: u16,
    vDataValue: VARIANT,
}

#[repr(C)]
struct IOPCSyncIO {
    base: Unknown,
    Read: unsafe extern "system" fn(
        *mut c_void,
        i32,
        u32,
        *const u32,
        *mut *mut OPCITEMSTATE,
        *mut *mut HRESULT,
    ) -> HRESULT,
    /// Never bound: this package does not write.
    Write: Opaque,
}

#[repr(C)]
struct IOPCBrowseServerAddressSpace {
    base: Unknown,
    QueryOrganization: Opaque,
    ChangeBrowsePosition: Opaque,
    BrowseOPCItemIDs: unsafe extern "system" fn(
        *mut c_void,
        i32,
        *const u16,
        u16,
        u32,
        *mut *mut c_void,
    ) -> HRESULT,
    GetItemID: Opaque,
    BrowseAccessPaths: Opaque,
}

#[repr(C)]
struct IEnumString {
    base: Unknown,
    Next: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16, *mut u32) -> HRESULT,
    Skip: Opaque,
    Reset: Opaque,
    Clone: Opaque,
}

/// A COM interface pointer, released on drop.
struct Ptr(*mut c_void);

impl Ptr {
    unsafe fn vtable<T>(&self) -> &T {
        unsafe { &**(self.0 as *mut *const T) }
    }
    fn query(&self, iid: &GUID) -> Result<Self, u32> {
        let mut out = core::ptr::null_mut();
        let hr = unsafe { (self.vtable::<Unknown>().QueryInterface)(self.0, iid, &mut out) };
        check(hr)?;
        Ok(Self(out))
    }
}

impl Drop for Ptr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.vtable::<Unknown>().Release)(self.0) };
        }
    }
}

// The pointers live on the worker thread that made them (COM's multithreaded apartment).
unsafe impl Send for Ptr {}

fn check(hr: HRESULT) -> Result<(), u32> {
    if hr < 0 { Err(hr as u32) } else { Ok(()) }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn text(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) })
}

/// One server and its group.
pub(super) struct Com {
    browse: Option<Ptr>,
    items: Ptr,
    sync: Ptr,
    _group: Ptr,
    _server: Ptr,
    /// Item ID to the server's handle, for items already added.
    handles: std::collections::BTreeMap<String, Result<u32, u32>>,
}

impl Com {
    pub(super) fn connect(host: &str, prog_id: &str, update_ms: u32) -> Result<Self, u32> {
        unsafe {
            check(CoInitializeEx(
                core::ptr::null(),
                COINIT_MULTITHREADED as u32,
            ))?;
            let mut clsid = GUID::from_u128(0);
            check(CLSIDFromProgID(wide(prog_id).as_ptr(), &mut clsid))?;
            let mut name = wide(host);
            let info = COSERVERINFO {
                dwReserved1: 0,
                pwszName: name.as_mut_ptr(),
                pAuthInfo: core::ptr::null_mut(),
                dwReserved2: 0,
            };
            let mut qi = MULTI_QI {
                pIID: &IID_IOPCSERVER,
                pItf: core::ptr::null_mut(),
                hr: 0,
            };
            let (context, info) = if host.trim().is_empty() {
                (CLSCTX_LOCAL_SERVER, core::ptr::null())
            } else {
                (CLSCTX_REMOTE_SERVER, &info as *const COSERVERINFO)
            };
            check(CoCreateInstanceEx(
                &clsid,
                core::ptr::null_mut(),
                context,
                info,
                1,
                &mut qi,
            ))?;
            check(qi.hr)?;
            let server = Ptr(qi.pItf);
            let mut group = core::ptr::null_mut();
            let (mut handle, mut revised) = (0u32, 0u32);
            let group_name = wide("kyubi");
            check((server.vtable::<IOPCServer>().AddGroup)(
                server.0,
                group_name.as_ptr(),
                1,
                update_ms,
                1,
                core::ptr::null(),
                core::ptr::null(),
                0,
                &mut handle,
                &mut revised,
                &IID_IOPCITEMMGT,
                &mut group,
            ))?;
            let group = Ptr(group);
            let items = group.query(&IID_IOPCITEMMGT)?;
            let sync = group.query(&IID_IOPCSYNCIO)?;
            let browse = server.query(&IID_IOPCBROWSESERVERADDRESSSPACE).ok();
            Ok(Self {
                browse,
                items,
                sync,
                _group: group,
                _server: server,
                handles: std::collections::BTreeMap::new(),
            })
        }
    }

    fn add(&mut self, ids: &[String]) -> Result<(), u32> {
        let missing: Vec<&String> = ids
            .iter()
            .filter(|i| !self.handles.contains_key(*i))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let names: Vec<Vec<u16>> = missing.iter().map(|i| wide(i)).collect();
        let empty = wide("");
        let defs: Vec<OPCITEMDEF> = names
            .iter()
            .enumerate()
            .map(|(n, name)| OPCITEMDEF {
                szAccessPath: empty.as_ptr(),
                szItemID: name.as_ptr(),
                bActive: 1,
                hClient: u32::try_from(n).unwrap_or(0),
                dwBlobSize: 0,
                pBlob: core::ptr::null(),
                vtRequestedDataType: 0,
                wReserved: 0,
            })
            .collect();
        unsafe {
            let (mut results, mut errors) = (core::ptr::null_mut(), core::ptr::null_mut());
            check((self.items.vtable::<IOPCItemMgt>().AddItems)(
                self.items.0,
                u32::try_from(defs.len()).unwrap_or(0),
                defs.as_ptr(),
                &mut results,
                &mut errors,
            ))?;
            for (n, id) in missing.iter().enumerate() {
                let hr = *errors.add(n);
                let r = &*results.add(n);
                self.handles.insert(
                    (*id).clone(),
                    if hr < 0 {
                        Err(hr as u32)
                    } else {
                        Ok(r.hServer)
                    },
                );
                if !r.pBlob.is_null() {
                    CoTaskMemFree(r.pBlob as *const c_void);
                }
            }
            CoTaskMemFree(results as *const c_void);
            CoTaskMemFree(errors as *const c_void);
        }
        Ok(())
    }
}

unsafe fn value(v: &mut VARIANT) -> DaValue {
    let inner = unsafe { &v.Anonymous.Anonymous };
    let vt = inner.vt;
    let u = &inner.Anonymous;
    let out = unsafe {
        match vt {
            11 => DaValue::Bool(u.boolVal != 0),
            16 => DaValue::Signed(vt, i64::from(u.cVal)),
            2 => DaValue::Signed(vt, i64::from(u.iVal)),
            3 => DaValue::Signed(vt, i64::from(u.lVal)),
            20 => DaValue::Signed(vt, u.llVal),
            17 => DaValue::Unsigned(vt, u64::from(u.bVal)),
            18 => DaValue::Unsigned(vt, u64::from(u.uiVal)),
            19 => DaValue::Unsigned(vt, u64::from(u.ulVal)),
            21 => DaValue::Unsigned(vt, u.ullVal),
            4 => DaValue::F32(u.fltVal),
            5 => DaValue::F64(u.dblVal),
            8 => DaValue::Text(text(u.bstrVal)),
            other => DaValue::Empty(other),
        }
    };
    unsafe { VariantClear(v) };
    out
}

impl Server for Com {
    fn browse(&mut self, limit: usize) -> Result<Vec<String>, u32> {
        let Some(browse) = &self.browse else {
            // E_NOINTERFACE: the server cannot be browsed; declared items stand alone.
            return Err(0x8000_4002);
        };
        let mut out = Vec::new();
        unsafe {
            let mut list = core::ptr::null_mut();
            let all = wide("");
            // OPC_FLAT = 3: every item ID, whatever the tree.
            check((browse
                .vtable::<IOPCBrowseServerAddressSpace>()
                .BrowseOPCItemIDs)(
                browse.0, 3, all.as_ptr(), 0, 0, &mut list
            ))?;
            let list = Ptr(list);
            loop {
                let mut one = core::ptr::null_mut();
                let mut fetched = 0u32;
                let hr = (list.vtable::<IEnumString>().Next)(list.0, 1, &mut one, &mut fetched);
                if hr != 0 || fetched == 0 {
                    break;
                }
                out.push(text(one));
                CoTaskMemFree(one as *const c_void);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    fn read(&mut self, ids: &[String]) -> Result<Vec<Result<Item, u32>>, u32> {
        self.add(ids)?;
        let handles: Vec<Result<u32, u32>> = ids
            .iter()
            .map(|i| self.handles.get(i).copied().unwrap_or(Err(0xC004_0007)))
            .collect();
        let good: Vec<u32> = handles.iter().filter_map(|h| h.ok()).collect();
        let mut values = Vec::new();
        if !good.is_empty() {
            unsafe {
                let (mut states, mut errors) = (core::ptr::null_mut(), core::ptr::null_mut());
                // OPC_DS_CACHE = 1: the value the group keeps updated.
                check((self.sync.vtable::<IOPCSyncIO>().Read)(
                    self.sync.0,
                    1,
                    u32::try_from(good.len()).unwrap_or(0),
                    good.as_ptr(),
                    &mut states,
                    &mut errors,
                ))?;
                for n in 0..good.len() {
                    let hr = *errors.add(n);
                    let state = &mut *states.add(n);
                    let v = value(&mut state.vDataValue);
                    values.push(if hr < 0 {
                        Err(hr as u32)
                    } else {
                        Ok(Item {
                            value: v,
                            quality: state.wQuality,
                            time_ms: filetime_ms(state.ftTimeStamp),
                        })
                    });
                }
                CoTaskMemFree(states as *const c_void);
                CoTaskMemFree(errors as *const c_void);
            }
        }
        let mut values = values.into_iter();
        Ok(handles
            .into_iter()
            .map(|h| match h {
                Ok(_) => values.next().unwrap_or(Err(0x8000_FFFF)),
                Err(hr) => Err(hr),
            })
            .collect())
    }
}
