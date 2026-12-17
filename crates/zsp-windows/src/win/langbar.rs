//! 中/英 button in the taskbar (input-mode language bar item) with the 鍵位方案 menu.

use std::cell::RefCell;
use std::ffi::c_void;

use windows::core::{implement, ComObject, IUnknown, Interface, Result, BSTR, GUID, HSTRING, PCWSTR};
use windows::Win32::System::Ole::{CONNECT_E_ADVISELIMIT, CONNECT_E_CANNOTCONNECT};
use windows::Win32::Foundation::{BOOL, COLORREF, E_INVALIDARG, HANDLE, HWND, POINT, RECT, TRUE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::TextServices::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::dll::CLSID_TEXT_SERVICE;
use super::service::{toggle_mode, TextService};
use super::{candwin, store, utf16};
use crate::store::SCHEMES;

const SINK_COOKIE: u32 = 1;
const MENU_TOGGLE: u32 = 100;
const MENU_TONE_DIGITS: u32 = 101;
const MENU_SYNC: u32 = 102;
const MENU_PAIRS: u32 = 103;
const SYNC_LABEL: &str = "同步…";
const TONE_DIGITS_LABEL: &str = "數字鍵打聲調（Shift＋數字選字）";
const PAIRS_LABEL: &str = "成對括號（打「自動補上」）";

#[implement(ITfLangBarItemButton, ITfSource)]
pub struct LangBarButton {
    svc: ComObject<TextService>,
    sink: RefCell<Option<ITfLangBarItemSink>>,
}

impl LangBarButton {
    pub fn new(svc: ComObject<TextService>) -> Self {
        LangBarButton { svc, sink: RefCell::new(None) }
    }

    /// Tell the taskbar to redraw (mode changed).
    pub fn notify(&self) {
        let sink = self.sink.try_borrow().ok().and_then(|s| s.clone());
        if let Some(sink) = sink {
            unsafe {
                let _ = sink.OnUpdate(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP);
            }
        }
    }

    fn label(&self) -> &'static str {
        if self.svc.english() {
            "英"
        } else {
            "中"
        }
    }

    fn menu_select(&self, id: u32) -> Result<()> {
        if id == MENU_TOGGLE {
            return toggle_mode(&self.svc, None, false);
        }
        if id == MENU_SYNC {
            super::syncwin::open();
            return Ok(());
        }
        if id == MENU_TONE_DIGITS {
            let mut s = store();
            let on = !s.tone_digits;
            s.set_tone_digits(on);
            return Ok(());
        }
        if id == MENU_PAIRS {
            let mut s = store();
            let on = !s.pairs;
            s.set_pairs(on);
            return Ok(());
        }
        if let Some((scheme, _)) = (id as usize).checked_sub(1).and_then(|i| SCHEMES.get(i)) {
            store().set_scheme(scheme);
        }
        Ok(())
    }

    /// Right-click menu on the taskbar button (Windows 8+ calls OnClick, not InitMenu).
    fn popup_menu(&self, pt: &POINT) -> Result<()> {
        let (current, tone_digits, pairs) = {
            let s = store();
            (s.scheme_id.clone(), s.tone_digits, s.pairs)
        };
        unsafe {
            let menu = CreatePopupMenu()?;
            for (i, (id, name)) in SCHEMES.iter().enumerate() {
                let check = if *id == current { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, MF_STRING | check, i + 1, &HSTRING::from(*name))?;
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
            let check = if tone_digits { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(menu, MF_STRING | check, MENU_TONE_DIGITS as usize, &HSTRING::from(TONE_DIGITS_LABEL))?;
            let check = if pairs { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(menu, MF_STRING | check, MENU_PAIRS as usize, &HSTRING::from(PAIRS_LABEL))?;
            AppendMenuW(menu, MF_STRING, MENU_SYNC as usize, &HSTRING::from(SYNC_LABEL))?;
            AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
            AppendMenuW(menu, MF_STRING, MENU_TOGGLE as usize, &HSTRING::from("中／英切換（Shift）"))?;
            let owner = candwin::owner();
            let _ = SetForegroundWindow(owner);
            let cmd = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0,
                pt.x,
                pt.y,
                owner,
                None,
            );
            let _ = DestroyMenu(menu);
            if cmd.0 > 0 {
                self.menu_select(cmd.0 as u32)?;
            }
        }
        Ok(())
    }
}

impl ITfLangBarItem_Impl for LangBarButton_Impl {
    fn GetInfo(&self, info: *mut TF_LANGBARITEMINFO) -> Result<()> {
        if info.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let mut description = [0u16; 32];
        for (d, s) in description.iter_mut().zip("注音雙拼".encode_utf16()) {
            *d = s;
        }
        unsafe {
            *info = TF_LANGBARITEMINFO {
                clsidService: CLSID_TEXT_SERVICE,
                guidItem: GUID_LBI_INPUTMODE,
                dwStyle: TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_SHOWNINTRAY,
                ulSort: 0,
                szDescription: description,
            };
        }
        Ok(())
    }

    fn GetStatus(&self) -> Result<u32> {
        Ok(0)
    }

    fn Show(&self, _show: BOOL) -> Result<()> {
        Ok(())
    }

    fn GetTooltipString(&self) -> Result<BSTR> {
        Ok(BSTR::from(format!("注音雙拼：{}（Shift 切換，右鍵選鍵位）", if self.svc.english() { "英文" } else { "中文" })))
    }
}

impl ITfLangBarItemButton_Impl for LangBarButton_Impl {
    fn OnClick(&self, click: TfLBIClick, pt: &POINT, _area: *const RECT) -> Result<()> {
        if click == TF_LBI_CLK_LEFT {
            toggle_mode(&self.svc, None, false)
        } else {
            self.popup_menu(pt)
        }
    }

    /// Menu for the classic floating language bar.
    fn InitMenu(&self, menu: Option<&ITfMenu>) -> Result<()> {
        let menu = menu.ok_or(E_INVALIDARG)?;
        let (current, tone_digits, pairs) = {
            let s = store();
            (s.scheme_id.clone(), s.tone_digits, s.pairs)
        };
        unsafe {
            menu.AddMenuItem(
                MENU_TONE_DIGITS,
                if tone_digits { TF_LBMENUF_CHECKED } else { 0 },
                HBITMAP::default(),
                HBITMAP::default(),
                &utf16(TONE_DIGITS_LABEL),
                std::ptr::null_mut(),
            )?;
            menu.AddMenuItem(
                MENU_PAIRS,
                if pairs { TF_LBMENUF_CHECKED } else { 0 },
                HBITMAP::default(),
                HBITMAP::default(),
                &utf16(PAIRS_LABEL),
                std::ptr::null_mut(),
            )?;
            menu.AddMenuItem(MENU_SYNC, 0, HBITMAP::default(), HBITMAP::default(), &utf16(SYNC_LABEL), std::ptr::null_mut())?;
            menu.AddMenuItem(0, TF_LBMENUF_SEPARATOR, HBITMAP::default(), HBITMAP::default(), &[], std::ptr::null_mut())?;
            for (i, (id, name)) in SCHEMES.iter().enumerate() {
                let flags = if *id == current { TF_LBMENUF_CHECKED } else { 0 };
                menu.AddMenuItem(
                    (i + 1) as u32,
                    flags,
                    HBITMAP::default(),
                    HBITMAP::default(),
                    &utf16(name),
                    std::ptr::null_mut(),
                )?;
            }
            menu.AddMenuItem(0, TF_LBMENUF_SEPARATOR, HBITMAP::default(), HBITMAP::default(), &[], std::ptr::null_mut())?;
            menu.AddMenuItem(
                MENU_TOGGLE,
                0,
                HBITMAP::default(),
                HBITMAP::default(),
                &utf16("中／英切換（Shift）"),
                std::ptr::null_mut(),
            )?;
        }
        Ok(())
    }

    fn OnMenuSelect(&self, id: u32) -> Result<()> {
        self.menu_select(id)
    }

    fn GetIcon(&self) -> Result<HICON> {
        mode_icon(self.label())
    }

    fn GetText(&self) -> Result<BSTR> {
        Ok(BSTR::from(self.label()))
    }
}

impl ITfSource_Impl for LangBarButton_Impl {
    fn AdviseSink(&self, riid: *const GUID, punk: Option<&IUnknown>) -> Result<u32> {
        if riid.is_null() || unsafe { *riid } != ITfLangBarItemSink::IID {
            return Err(CONNECT_E_CANNOTCONNECT.into());
        }
        let mut sink = self.sink.try_borrow_mut().map_err(|_| CONNECT_E_CANNOTCONNECT)?;
        if sink.is_some() {
            return Err(CONNECT_E_ADVISELIMIT.into());
        }
        *sink = Some(punk.ok_or(E_INVALIDARG)?.cast()?);
        Ok(SINK_COOKIE)
    }

    fn UnadviseSink(&self, cookie: u32) -> Result<()> {
        if cookie != SINK_COOKIE {
            return Err(CONNECT_E_CANNOTCONNECT.into());
        }
        if let Ok(mut sink) = self.sink.try_borrow_mut() {
            *sink = None;
        }
        Ok(())
    }
}

/// A small square icon with 中 or 英 (the caller destroys it).
fn mode_icon(text: &str) -> Result<HICON> {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let screen = GetDC(HWND::default());
        let dc = CreateCompatibleDC(screen);
        ReleaseDC(HWND::default(), screen);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0)?;
        let old = SelectObject(dc, color);
        // white glyph on black, then turned into coverage below
        let font = CreateFontW(-(size * 7 / 8), 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 4, 0, &HSTRING::from("Microsoft JhengHei UI"));
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut rect = RECT { left: 0, top: 0, right: size, bottom: size };
        DrawTextW(dc, &mut utf16(text), &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        let _ = GdiFlush();

        // rounded blue square, glyph blended in white; premultiplied BGRA
        let n = size as usize;
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), n * n);
        let radius = size as f32 / 5.0;
        let (br, bg, bb) = (0x2Fu32, 0x6Bu32, 0xD8u32);
        for y in 0..n {
            for x in 0..n {
                let p = &mut pixels[y * n + x];
                let glyph = (*p & 0xFF).max((*p >> 8) & 0xFF).max((*p >> 16) & 0xFF);
                let inside = inside_rounded(x as f32 + 0.5, y as f32 + 0.5, size as f32, radius);
                *p = if inside {
                    let mix = |c: u32| (c * (255 - glyph) + 255 * glyph) / 255;
                    0xFF00_0000 | (mix(br) << 16) | (mix(bg) << 8) | mix(bb)
                } else {
                    0
                };
            }
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old);
        let _ = DeleteObject(font);
        let _ = DeleteDC(dc);
        let mask = CreateBitmap(size, size, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color });
        let _ = DeleteObject(mask);
        let _ = DeleteObject(color);
        icon
    }
}

fn inside_rounded(x: f32, y: f32, size: f32, r: f32) -> bool {
    let cx = x.clamp(r, size - r);
    let cy = y.clamp(r, size - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}
