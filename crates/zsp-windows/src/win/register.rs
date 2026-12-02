//! regsvr32: COM registration, the zh-TW language profile and TSF categories.

use windows::core::{Result, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::TRUE;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, ITfCategoryMgr, ITfInputProcessorProfileMgr,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, GUID_TFCAT_TIP_KEYBOARD,
};

use super::dll::{dll_path, CLSID_TEXT_SERVICE, GUID_PROFILE};
use super::utf16;

const LANGID_ZH_TW: u16 = 0x0404;
const NAME: &str = "注音雙拼";
const CATEGORIES: [GUID; 3] =
    [GUID_TFCAT_TIP_KEYBOARD, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT];

fn clsid_key() -> String {
    format!("Software\\Classes\\CLSID\\{{{CLSID_TEXT_SERVICE:?}}}")
}

fn set_string(path: &str, name: Option<&str>, value: &str) -> Result<()> {
    unsafe {
        let mut key = HKEY::default();
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(path),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
        .ok()?;
        let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let bytes = std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2);
        let name = name.map(HSTRING::from);
        let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
        let result = RegSetValueExW(key, name, 0, REG_SZ, Some(bytes)).ok();
        let _ = RegCloseKey(key);
        result
    }
}

pub fn register() -> Result<()> {
    let dll = dll_path();
    let key = clsid_key();
    set_string(&key, None, NAME)?;
    set_string(&format!("{key}\\InprocServer32"), None, &dll.to_string_lossy())?;
    set_string(&format!("{key}\\InprocServer32"), Some("ThreadingModel"), "Apartment")?;

    // zhuyin.ico next to the DLL or one folder up (no icon if missing)
    let icon = dll
        .ancestors()
        .skip(1)
        .take(2)
        .map(|d| d.join("zhuyin.ico"))
        .find(|p| p.exists())
        .map_or_else(Vec::new, |p| utf16(&p.to_string_lossy()));
    unsafe {
        let profiles: ITfInputProcessorProfileMgr =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        profiles.RegisterProfile(
            &CLSID_TEXT_SERVICE,
            LANGID_ZH_TW,
            &GUID_PROFILE,
            &utf16(NAME),
            &icon,
            0,
            HKL::default(),
            0,
            TRUE,
            0,
        )?;
        let categories: ITfCategoryMgr = CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
        for cat in &CATEGORIES {
            categories.RegisterCategory(&CLSID_TEXT_SERVICE, cat, &CLSID_TEXT_SERVICE)?;
        }
    }
    Ok(())
}

/// Undo `register`, ignoring parts that are already gone.
pub fn unregister() {
    unsafe {
        if let Ok(categories) =
            CoCreateInstance::<_, ITfCategoryMgr>(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)
        {
            for cat in &CATEGORIES {
                let _ = categories.UnregisterCategory(&CLSID_TEXT_SERVICE, cat, &CLSID_TEXT_SERVICE);
            }
        }
        if let Ok(profiles) = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            let _ = profiles.UnregisterProfile(&CLSID_TEXT_SERVICE, LANGID_ZH_TW, &GUID_PROFILE, 0);
        }
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(clsid_key()));
    }
}
