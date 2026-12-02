//! DLL entry points and the class factory.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering::SeqCst};

use windows::core::{implement, Interface, IUnknown, Result, GUID, HRESULT};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, HINSTANCE, HMODULE, S_FALSE, S_OK, TRUE,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

use super::service::TextService;

/// CLSID of the text service.
pub const CLSID_TEXT_SERVICE: GUID = GUID::from_u128(0x6eceef17_1dcf_4624_9bba_edde87ca8ed8);
/// Language profile (zh-TW) of the text service.
pub const GUID_PROFILE: GUID = GUID::from_u128(0x89030a7f_fb50_43b9_aef0_2516e6576ee1);

static MODULE: AtomicIsize = AtomicIsize::new(0);
/// Live objects + LockServer locks; the DLL can unload at 0.
static REFS: AtomicI32 = AtomicI32::new(0);

pub fn module() -> HMODULE {
    HMODULE(MODULE.load(SeqCst) as *mut c_void)
}

pub fn instance() -> HINSTANCE {
    HINSTANCE(module().0)
}

pub fn add_ref() {
    REFS.fetch_add(1, SeqCst);
}

pub fn release() {
    REFS.fetch_sub(1, SeqCst);
}

/// Full path of this DLL.
pub fn dll_path() -> PathBuf {
    let mut buf = vec![0u16; 32768];
    let n = unsafe { GetModuleFileNameW(module(), &mut buf) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
}

#[no_mangle]
extern "system" fn DllMain(module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(module.0 as isize, SeqCst);
    }
    TRUE
}

/// # Safety
/// Called by COM with valid pointers.
#[no_mangle]
unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if clsid.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    if *clsid != CLSID_TEXT_SERVICE {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    factory.query(iid, out)
}

#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    if REFS.load(SeqCst) <= 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[no_mangle]
extern "system" fn DllRegisterServer() -> HRESULT {
    match super::register::register() {
        Ok(()) => S_OK,
        Err(e) => {
            super::register::unregister();
            e.code()
        }
    }
}

#[no_mangle]
extern "system" fn DllUnregisterServer() -> HRESULT {
    super::register::unregister();
    S_OK
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Option<&IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let unknown: IUnknown = TextService::new().into();
        unsafe { unknown.query(iid, out) }.ok()
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            add_ref()
        } else {
            release()
        }
        Ok(())
    }
}
