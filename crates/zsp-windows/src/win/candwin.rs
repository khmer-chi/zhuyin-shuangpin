//! Candidate window: a borderless, non-activating popup under the composition,
//! one row `1 中  2 鐘  …  1/3`, white background, DPI aware.

use std::cell::RefCell;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{dll, utf16};

const CLASS: PCWSTR = w!("ZhuyinShuangpinCandidates");
const BACKGROUND: u32 = 0x00FF_FFFF;
const BORDER: u32 = 0x00C8_C8C8;
const HIGHLIGHT: u32 = 0x00F5_D6B4; // light blue (BGR)
const TEXT: u32 = 0x0020_2020;
const DIM: u32 = 0x0080_8080;

#[derive(Default)]
struct Content {
    hwnd: HWND,
    items: Vec<String>,
    highlight: usize,
    page: (usize, usize),
}

thread_local! {
    static WIN: RefCell<Content> = RefCell::new(Content::default());
}

fn scale(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

unsafe fn font(dpi: u32) -> HFONT {
    CreateFontW(-scale(18, dpi), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, w!("Microsoft JhengHei UI"))
}

/// Label strings: ("1", "中"), … and the page indicator.
fn labels(c: &Content) -> (Vec<(String, String)>, String) {
    let items = c.items.iter().enumerate().map(|(i, w)| (format!("{}", i + 1), w.clone())).collect();
    let page = if c.page.1 > 1 { format!("{}/{}", c.page.0, c.page.1) } else { String::new() };
    (items, page)
}

unsafe fn text_width(dc: HDC, s: &str) -> i32 {
    let mut size = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &utf16(s), &mut size);
    size.cx
}

/// Layout: x positions of each item and the total size.
unsafe fn layout(dc: HDC, c: &Content, dpi: u32) -> (Vec<(i32, i32, i32)>, i32, SIZE) {
    let pad = scale(6, dpi);
    let gap = scale(4, dpi);
    let (items, page) = labels(c);
    let mut x = pad;
    let mut spans = Vec::new();
    for (num, word) in &items {
        let num_w = text_width(dc, num);
        let w = num_w + gap + text_width(dc, word) + 2 * gap;
        spans.push((x, w, num_w));
        x += w + gap;
    }
    let page_x = x + gap;
    if !page.is_empty() {
        x = page_x + text_width(dc, &page) + pad;
    } else {
        x += pad - gap;
    }
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(dc, &mut tm);
    (spans, page_x, SIZE { cx: x, cy: tm.tmHeight + 2 * pad })
}

/// A hidden window used as the owner of popup menus.
pub fn owner() -> HWND {
    ensure()
}

fn ensure() -> HWND {
    let existing = WIN.with(|w| w.borrow().hwnd);
    if !existing.is_invalid() {
        return existing;
    }
    unsafe {
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(wndproc),
            hInstance: dll::instance(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // fails harmlessly when another thread already registered it
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            dll::instance(),
            None,
        )
        .unwrap_or_default();
        WIN.with(|w| w.borrow_mut().hwnd = hwnd);
        hwnd
    }
}

/// Show candidates under `caret` (screen coordinates of the composition).
pub fn show(items: &[String], highlight: usize, page: (usize, usize), caret: RECT) {
    let hwnd = ensure();
    if hwnd.is_invalid() {
        return;
    }
    let updated = WIN.with(|w| {
        let Ok(mut c) = w.try_borrow_mut() else { return false };
        c.items = items.to_vec();
        c.highlight = highlight;
        c.page = page;
        true
    });
    if !updated {
        return;
    }
    unsafe {
        let dpi = match GetDpiForWindow(hwnd) {
            0 => 96,
            d => d,
        };
        let dc = GetDC(hwnd);
        let f = font(dpi);
        let old = SelectObject(dc, f);
        let size = WIN.with(|w| w.try_borrow().map(|c| layout(dc, &c, dpi).2).unwrap_or_default());
        SelectObject(dc, old);
        let _ = DeleteObject(f);
        ReleaseDC(hwnd, dc);

        // no position from the application: use the mouse pointer
        let mut anchor = caret;
        if anchor.left == 0 && anchor.top == 0 && anchor.right == 0 && anchor.bottom == 0 {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            anchor = RECT { left: pt.x, top: pt.y, right: pt.x, bottom: pt.y + scale(20, dpi) };
        }
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let monitor = MonitorFromPoint(POINT { x: anchor.left, y: anchor.bottom }, MONITOR_DEFAULTTONEAREST);
        let work = if GetMonitorInfoW(monitor, &mut info).as_bool() { info.rcWork } else { anchor };
        let gap = scale(2, dpi);
        let mut x = anchor.left;
        let mut y = anchor.bottom + gap;
        if y + size.cy > work.bottom {
            y = anchor.top - size.cy - gap;
        }
        x = x.min(work.right - size.cx).max(work.left);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, size.cx, size.cy, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(hwnd, None, true);
    }
}

pub fn hide() {
    let hwnd = WIN.with(|w| w.try_borrow().map(|c| c.hwnd).unwrap_or_default());
    if !hwnd.is_invalid() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn destroy() {
    let hwnd = WIN.with(|w| w.try_borrow_mut().map(|mut c| std::mem::take(&mut c.hwnd)).unwrap_or_default());
    if !hwnd.is_invalid() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let dpi = match GetDpiForWindow(hwnd) {
        0 => 96,
        d => d,
    };
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let fill = |rc: &RECT, color: u32| {
        let brush = CreateSolidBrush(COLORREF(color));
        FillRect(dc, rc, brush);
        let _ = DeleteObject(brush);
    };
    fill(&client, BACKGROUND);
    let border = CreateSolidBrush(COLORREF(BORDER));
    FrameRect(dc, &client, border);
    let _ = DeleteObject(border);

    let f = font(dpi);
    let old = SelectObject(dc, f);
    SetBkMode(dc, TRANSPARENT);
    WIN.with(|w| {
        let Ok(c) = w.try_borrow() else { return };
        let (spans, page_x, size) = layout(dc, &c, dpi);
        let (items, page) = labels(&c);
        let pad = scale(6, dpi);
        let gap = scale(4, dpi);
        for (i, ((num, word), (x, w, num_w))) in items.iter().zip(spans).enumerate() {
            if i == c.highlight {
                let rc = RECT { left: x - gap / 2, top: gap / 2, right: x + w, bottom: size.cy - gap / 2 };
                fill(&rc, HIGHLIGHT);
            }
            SetTextColor(dc, COLORREF(DIM));
            let _ = TextOutW(dc, x, pad, &utf16(num));
            SetTextColor(dc, COLORREF(TEXT));
            let _ = TextOutW(dc, x + num_w + gap, pad, &utf16(word));
        }
        if !page.is_empty() {
            SetTextColor(dc, COLORREF(DIM));
            let _ = TextOutW(dc, page_x, pad, &utf16(&page));
        }
    });
    SelectObject(dc, old);
    let _ = DeleteObject(f);
    let _ = EndPaint(hwnd, &ps);
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
