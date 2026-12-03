//! 同步 window and quiet background sync.
//!
//! The window runs in its own process — `rundll32 zhuyin_shuangpin.dll,SyncWindow`, launched
//! from the taskbar button's menu — so the sign-in (which waits for the browser) never sits
//! inside the app being typed in. Network calls run on worker threads that post the result
//! back to the window. Token and recovery code are sealed with DPAPI (`sync.dat`).
//!
//! Nobody has to copy the recovery code by hand: the first device makes one quietly; a new
//! device shows a pairing QR code for a phone that already syncs to scan (`zsp_sync::pair`);
//! a device that syncs shows a QR code of the code itself for a new phone (加入新裝置).
//! Typing the code stays possible (查看復原碼 / 改為手動輸入復原碼) for computer-only users.
//!
//! `auto_sync` runs inside each app using the input method: at most every 10 minutes
//! (shared across processes through sync-state.json), on a worker thread, merging into the
//! live engine.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetStockObject, GetSysColorBrush, InvalidateRect,
    ReleaseDC, SelectObject, BLACK_BRUSH, COLOR_BTNFACE, DT_CALCRECT, DT_EXPANDTABS, DT_NOPREFIX, DT_SINGLELINE,
    DT_WORDBREAK, HBRUSH, HDC, HFONT, PAINTSTRUCT, WHITE_BRUSH,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::Ime::{ImmAssociateContextEx, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use zsp_sync::oauth::{self, SignInError};
use zsp_sync::{Client, Error, PairRequest, RecoveryCode, Report};

use super::{dll, dpapi, store, user_dir};
use crate::sync::{self as s, Secrets, State, BASE_URL};
use crate::syncui::{flow, qr_fit, qr_rects, QrFit};

const CLASS: PCWSTR = w!("ZhuyinShuangpinSync");
const WM_DONE: u32 = WM_APP + 1;
const ID_EDIT: i32 = 110;
const ID_COPY: i32 = 111;
const ID_BUTTON: i32 = 101; // .. 105
const BUTTONS: usize = 5;
const EM_SETSEL: u32 = 0x00B1;
const EM_SETREADONLY: u32 = 0x00CF;
/// client width, and the largest QR code side, in 96-dpi pixels
const WIDTH: i32 = 480;
const QR_SIDE: i32 = 200;
/// how often a new device asks whether the code has arrived
const POLL: Duration = Duration::from_secs(2);
/// wait after a failed request before trying again
const RETRY: Duration = Duration::from_secs(5);

// ---- quiet sync inside the apps ----

/// Start a quiet sync on a worker thread if one is due and sync is set up.
pub fn auto_sync() {
    let dir = user_dir();
    if !State::load(&dir).due(s::now()) {
        return;
    }
    let secrets = Secrets::load(&dir, dpapi::unprotect);
    let (Some(token), Some(code)) = (secrets.token.clone(), secrets.code.clone()) else { return };
    if !s::claim_auto_sync(&dir, s::now()) {
        return;
    }
    dll::add_ref(); // keep the DLL loaded while the thread runs
    let spawned = std::thread::Builder::new().name("zsp-sync".into()).spawn(move || {
        let r = s::sync_store(|f: &mut dyn FnMut(&mut crate::store::Store)| f(&mut store()), BASE_URL, &token, &code);
        after_sync(&dir, &r);
        dll::release();
    });
    if spawned.is_err() {
        dll::release();
    }
}

/// Bookkeeping after any sync: remember success; forget a dead session or a wrong code.
fn after_sync(dir: &std::path::Path, r: &Result<Report, Error>) {
    match r {
        Ok(_) => s::record_success(dir, s::now()),
        Err(Error::NotLoggedIn) => {
            let mut sec = Secrets::load(dir, dpapi::unprotect);
            sec.token = None; // keep the code: signing in again resumes
            sec.save(dir, dpapi::protect);
        }
        Err(Error::WrongKey) => {
            let mut sec = Secrets::load(dir, dpapi::unprotect);
            sec.code = None;
            sec.save(dir, dpapi::protect);
        }
        Err(_) => {}
    }
}

/// Open the 同步 window in its own rundll32 process (the one matching this DLL's bitness).
pub fn open() {
    use std::os::windows::process::CommandExt;
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let rundll = root.join("System32").join("rundll32.exe");
    let dll = dll::dll_path();
    if let Err(e) = std::process::Command::new(rundll).raw_arg(format!("\"{}\",SyncWindow", dll.display())).spawn() {
        let text = HSTRING::from(format!("無法打開同步視窗：{e}"));
        unsafe { MessageBoxW(None, &text, w!("注音雙拼"), MB_OK | MB_ICONWARNING) };
    }
}

// ---- the window ----

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    SignedOut,
    SigningIn,
    /// new device: show a pairing QR code until a device with the code answers
    Join,
    /// type the code by hand; `cloud_has_data: false` = unknown, may also start fresh
    EnterCode { cloud_has_data: bool },
    Ready,
}

#[derive(Clone, Copy)]
enum Action {
    SignIn,
    CancelSignIn,
    Join,
    ManualEntry,
    MakeNewCode,
    EnterCode,
    SyncNow,
    ToggleCode,
    TogglePairQr,
    Logout,
    DeleteAccount,
}

enum Done {
    /// Ok((token, has cloud data or unknown)); Err(None) = cancelled
    SignIn(Result<(String, Option<bool>), Option<String>>),
    Sync(Result<Report, Error>),
    Delete(Result<(), Error>),
    /// from the pairing thread of the given generation
    Pair(u64, PairEvent),
}

enum PairEvent {
    /// a slot is open: show this QR code
    Qr(String),
    /// requests work again after a failure
    Waiting,
    Failed(Error),
    Paired(RecoveryCode),
}

/// The current pairing; bumping it tells the pairing thread to stop.
static PAIR_GEN: AtomicU64 = AtomicU64::new(0);

/// New device: open a pairing slot, show its QR code, poll until the code arrives.
/// An expired slot (10 minutes) is quietly replaced by a new one with a new QR code.
fn pair_worker(hwnd: isize, token: String, gen: u64) {
    let live = || PAIR_GEN.load(Ordering::SeqCst) == gen;
    // sleep, but give up as soon as the window no longer wants this pairing
    let wait = |d: Duration| {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if !live() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        live()
    };
    let say = |ev| post(hwnd, Done::Pair(gen, ev));
    let client = Client::new(BASE_URL, &token);
    while live() {
        let req = PairRequest::new();
        if let Err(e) = client.pair_open(&req) {
            let fatal = matches!(e, Error::NotLoggedIn);
            say(PairEvent::Failed(e));
            if fatal || !wait(RETRY) {
                return;
            }
            continue;
        }
        say(PairEvent::Qr(req.qr_text()));
        let mut failed = false;
        loop {
            if !wait(POLL) {
                return;
            }
            match client.pair_poll(&req) {
                Ok(None) => {
                    if std::mem::take(&mut failed) {
                        say(PairEvent::Waiting);
                    }
                }
                Ok(Some(code)) => {
                    say(PairEvent::Paired(code));
                    return;
                }
                Err(Error::PairExpired) => break,
                Err(e) => {
                    let fatal = matches!(e, Error::NotLoggedIn);
                    say(PairEvent::Failed(e));
                    if fatal {
                        return;
                    }
                    failed = true;
                }
            }
        }
    }
}

fn stop_pairing() {
    PAIR_GEN.fetch_add(1, Ordering::SeqCst);
}

struct App {
    hwnd: HWND,
    title: HWND,
    body: HWND,
    /// small print under the QR code / code field
    hint: HWND,
    edit: HWND,
    copy: HWND,
    buttons: [HWND; BUTTONS],
    note: HWND,
    ui: HFONT,
    fonts: Vec<HFONT>,
    dpi: u32,
    dir: PathBuf,
    secrets: Secrets,
    phase: Phase,
    busy: bool,
    message: String,
    /// 查看復原碼: the code in the field, with 複製
    show_code: bool,
    /// 加入新裝置: a QR code of the code for a phone to scan; never kept across windows
    show_qr: bool,
    /// the pairing QR code while joining
    pair_qr: Option<String>,
    /// the QR code on screen: text, width, modules
    qr: Option<(String, usize, Vec<bool>)>,
    /// where it is drawn (client pixels) and how big
    qr_at: Option<(i32, i32, QrFit)>,
    /// the next sync result follows a pairing
    just_joined: bool,
    demo: bool,
    /// the phase the controls were last drawn for
    rendered: Option<Phase>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the window state unless it's already borrowed (a nested message).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

fn post(hwnd: isize, done: Done) {
    let p = Box::into_raw(Box::new(done));
    unsafe {
        if PostMessageW(HWND(hwnd as *mut _), WM_DONE, WPARAM(0), LPARAM(p as isize)).is_err() {
            drop(Box::from_raw(p));
        }
    }
}

fn set_text(h: HWND, text: &str) {
    unsafe {
        let _ = SetWindowTextW(h, &HSTRING::from(text));
    }
}

fn show(h: HWND, on: bool) {
    unsafe {
        let _ = ShowWindow(h, if on { SW_SHOW } else { SW_HIDE });
    }
}

fn place(control: HWND, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let _ = MoveWindow(control, x, y, w, h, true);
    }
}

fn edit_text(h: HWND) -> String {
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);

impl App {
    fn actions(&self) -> Vec<(&'static str, Action)> {
        match self.phase {
            Phase::SignedOut => vec![("使用 Google 登入…", Action::SignIn)],
            Phase::SigningIn => vec![("取消", Action::CancelSignIn)],
            Phase::Join => vec![("改為手動輸入復原碼", Action::ManualEntry), ("登出", Action::Logout)],
            Phase::EnterCode { cloud_has_data } => {
                let mut v = vec![("確定", Action::EnterCode), ("改用 QR code 加入", Action::Join)];
                if !cloud_has_data {
                    v.push(("產生新的復原碼", Action::MakeNewCode));
                }
                v.push(("登出", Action::Logout));
                v
            }
            Phase::Ready => vec![
                ("立即同步", Action::SyncNow),
                (if self.show_qr { "隱藏 QR code" } else { "加入新裝置" }, Action::TogglePairQr),
                (if self.show_code { "隱藏復原碼" } else { "查看復原碼" }, Action::ToggleCode),
                ("登出", Action::Logout),
                ("刪除帳號…", Action::DeleteAccount),
            ],
        }
    }

    /// Title, body, small print.
    fn texts(&self) -> (&'static str, String, &'static str) {
        match self.phase {
            Phase::SignedOut => (
                "同步學過的詞",
                "登入後，學過的詞可以在這台電腦和你的其他裝置（Mac、iPhone、Android）之間同步。詞庫會先在這台電腦加密，伺服器只存加密過的資料，看不到你打了什麼。\r\n\r\n會打開瀏覽器完成登入。Windows 目前只支援 Google 登入：在 iPhone 用 Apple 登入的帳號是另一個帳號，資料不相通。".into(),
                "",
            ),
            Phase::SigningIn => ("請在瀏覽器完成 Google 登入", "完成後回到這個視窗。".into(), ""),
            Phase::Join => (
                "從其他裝置加入",
                "這個帳號已經在其他裝置設定過同步。在已經同步的手機上打開注音雙拼 → 同步 → 掃描 QR code，這台電腦就會自動加入。".into(),
                "只有電腦？在已經同步的電腦打開同步視窗，按「查看復原碼」，再在這裡按「改為手動輸入復原碼」輸入。",
            ),
            Phase::EnterCode { cloud_has_data: true } => (
                "輸入復原碼",
                "在已經同步的裝置打開同步視窗，按「查看復原碼」，把看到的復原碼輸入在下面（大小寫和空格都沒關係）。".into(),
                "",
            ),
            Phase::EnterCode { cloud_has_data: false } => (
                "輸入復原碼",
                "如果別台裝置已經設定過同步，請輸入它「查看復原碼」顯示的復原碼（大小寫和空格都沒關係）。第一次使用同步就按「產生新的復原碼」。".into(),
                "",
            ),
            Phase::Ready => {
                let when = State::load(&self.dir).last_sync.map_or("還沒同步".to_string(), |t| s::ago(t, s::now()));
                let hint = if self.show_qr {
                    "用手機的注音雙拼 → 同步 → 掃描這個 QR code 即可加入。它含有你的復原碼，請勿截圖或分享給別人。"
                } else if self.show_code {
                    "只有在所有裝置都遺失，或要在其他電腦手動輸入時才需要。"
                } else {
                    ""
                };
                (
                    "同步已開啟",
                    format!("上次同步：{when}\r\n使用輸入法時會自動同步（最多每 10 分鐘一次）。要加入手機或其他電腦，按「加入新裝置」。"),
                    hint,
                )
            }
        }
    }

    /// The QR code to show now, if any.
    fn qr_text(&self) -> Option<String> {
        match self.phase {
            Phase::Join => self.pair_qr.clone(),
            Phase::Ready if self.show_qr => {
                self.secrets.code.as_deref().and_then(|c| RecoveryCode::parse(c).ok()).map(|c| c.qr_text())
            }
            _ => None,
        }
    }

    fn note(&self) -> String {
        if self.busy && self.phase != Phase::SigningIn {
            "正在同步…".into()
        } else if self.phase == Phase::Join && self.message.is_empty() {
            if self.pair_qr.is_some() { "等待另一台裝置掃描…" } else { "正在產生 QR code…" }.into()
        } else {
            self.message.clone()
        }
    }

    /// Update every control for the current state.
    fn render(&mut self) {
        let (title, body, hint) = self.texts();
        set_text(self.title, title);
        set_text(self.body, &body);
        set_text(self.hint, hint);
        let (edit_shown, wanted, editable) = match self.phase {
            Phase::EnterCode { .. } => (true, String::new(), true),
            Phase::Ready if self.show_code => (true, self.secrets.code.clone().unwrap_or_default(), false),
            _ => (false, String::new(), false),
        };
        unsafe {
            SendMessageW(self.edit, EM_SETREADONLY, WPARAM(!editable as usize), LPARAM(0));
        }
        // keep what the user is typing; otherwise show the code (or clear it)
        if !editable || self.rendered != Some(self.phase) {
            set_text(self.edit, &wanted);
        }
        self.rendered = Some(self.phase);
        show(self.edit, edit_shown);
        show(self.copy, edit_shown && !editable);
        let actions = self.actions();
        for (i, b) in self.buttons.iter().enumerate() {
            match actions.get(i) {
                Some((label, a)) => {
                    set_text(*b, label);
                    show(*b, true);
                    let enabled = !self.busy || matches!(a, Action::CancelSignIn);
                    unsafe {
                        let _ = EnableWindow(*b, enabled);
                    }
                }
                None => show(*b, false),
            }
        }
        let note = self.note();
        set_text(self.note, &note);
        let text = self.qr_text();
        if self.qr.as_ref().map(|q| &q.0) != text.as_ref() {
            self.qr = text.and_then(|t| zsp_sync::qr_modules(&t).map(|(w, m)| (t, w, m)));
        }
        self.layout(&body, hint, edit_shown, editable, &actions, &note);
        if editable {
            unsafe {
                let _ = SetFocus(self.edit);
            }
        }
    }

    /// Size of `text` in `font`: wrapped to `width`, or on one line.
    fn measure(&self, text: &str, font: HFONT, width: i32, wrap: bool) -> (i32, i32) {
        if text.is_empty() {
            return (0, 0);
        }
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut r = RECT { left: 0, top: 0, right: width, bottom: 0 };
        let format = if wrap { DT_WORDBREAK | DT_EXPANDTABS } else { DT_SINGLELINE };
        unsafe {
            let dc = GetDC(self.hwnd);
            let old = SelectObject(dc, font);
            DrawTextW(dc, &mut wide, &mut r, DT_CALCRECT | DT_NOPREFIX | format);
            SelectObject(dc, old);
            ReleaseDC(self.hwnd, dc);
        }
        (r.right - r.left, r.bottom - r.top)
    }

    fn button_width(&self, label: &str) -> i32 {
        let sc = |v| scale(v, self.dpi);
        (self.measure(label, self.ui, 0, false).0 + sc(28)).max(sc(72))
    }

    /// Stack the visible controls top to bottom and fit the window around them.
    fn layout(&mut self, body: &str, hint: &str, edit_shown: bool, editable: bool, actions: &[(&str, Action)], note: &str) {
        let dpi = self.dpi;
        let sc = |v| scale(v, dpi);
        let (left, inner) = (sc(24), sc(WIDTH - 48));
        let mut y = sc(18);
        place(self.title, left, y, inner, sc(28));
        y += sc(34);
        let h = self.measure(body, self.ui, inner, true).1;
        place(self.body, left, y, inner, h);
        y += h + sc(14);

        let old_qr = self.qr_at.take();
        if let Some((_, width, _)) = &self.qr {
            let fit = qr_fit(*width, sc(QR_SIDE));
            self.qr_at = Some((left + (inner - fit.side) / 2, y, fit));
            y += fit.side + sc(10);
        } else if self.phase == Phase::Join {
            y += sc(QR_SIDE) + sc(10); // keep the room while the QR code is on its way
        }

        show(self.hint, !hint.is_empty());
        if !hint.is_empty() {
            let h = self.measure(hint, self.ui, inner, true).1;
            place(self.hint, left, y, inner, h);
            y += h + sc(12);
        }

        if edit_shown {
            let copy = if editable { 0 } else { self.button_width("複製") };
            let field = if editable { inner } else { inner - copy - sc(8) };
            place(self.edit, left, y, field, sc(30));
            if !editable {
                set_text(self.copy, "複製");
                place(self.copy, left + field + sc(8), y, copy, sc(30));
            }
            y += sc(30) + sc(12);
        }

        let widths: Vec<i32> = actions.iter().map(|(label, _)| self.button_width(label)).collect();
        let spots = flow(&widths, inner, sc(8));
        for (i, (&(x, row), &w)) in spots.iter().zip(&widths).enumerate() {
            place(self.buttons[i], left + x, y + row as i32 * sc(40), w, sc(32));
        }
        y += spots.last().map_or(0, |s| s.1 as i32 + 1) * sc(40) + sc(4);

        let line = self.measure("國", self.ui, inner, true).1;
        let h = self.measure(note, self.ui, inner, true).1.max(line);
        place(self.note, left, y, inner, h);
        y += h + sc(16);

        unsafe {
            let mut rect = RECT { left: 0, top: 0, right: sc(WIDTH), bottom: y };
            let _ = AdjustWindowRectExForDpi(&mut rect, STYLE, false, WINDOW_EX_STYLE(0), dpi);
            let _ = SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if old_qr != self.qr_at || self.qr.is_some() {
                let _ = InvalidateRect(self.hwnd, None, true);
            }
        }
    }

    /// Draw the QR code: black on white, whole pixels per module.
    fn paint(&self, dc: HDC) {
        let (Some((x, y, fit)), Some((_, width, modules))) = (self.qr_at, &self.qr) else { return };
        unsafe {
            let white = HBRUSH(GetStockObject(WHITE_BRUSH).0);
            let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
            FillRect(dc, &RECT { left: x, top: y, right: x + fit.side, bottom: y + fit.side }, white);
            for (rx, ry, rw, rh) in qr_rects(*width, modules, fit.module) {
                FillRect(dc, &RECT { left: x + rx, top: y + ry, right: x + rx + rw, bottom: y + ry + rh }, black);
            }
        }
    }

    fn update(&mut self, f: impl FnOnce(&mut App)) {
        f(self);
        self.render();
    }

    /// Switch phase: starts or stops pairing, hides the code, clears the message.
    fn go(&mut self, phase: Phase) {
        let was = self.phase;
        self.phase = phase;
        self.message.clear();
        if phase != Phase::Ready {
            self.show_code = false;
            self.show_qr = false;
        }
        if was == Phase::Join && phase != Phase::Join {
            stop_pairing();
            self.pair_qr = None;
        }
        if phase == Phase::Join && was != Phase::Join {
            self.start_pairing();
        }
    }

    fn start_pairing(&mut self) {
        let gen = PAIR_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        self.pair_qr = None;
        if self.demo {
            self.pair_qr = Some(PairRequest::new().qr_text());
            return;
        }
        let Some(token) = self.secrets.token.clone() else { return };
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || pair_worker(hwnd, token, gen));
    }

    fn save_secrets(&self) {
        if !self.demo {
            self.secrets.save(&self.dir, dpapi::protect);
        }
    }

    fn start_sync(&mut self) {
        let (Some(token), Some(code)) = (self.secrets.token.clone(), self.secrets.code.clone()) else { return };
        if self.busy {
            return;
        }
        self.busy = true;
        self.message.clear();
        self.render();
        if self.demo {
            post(self.hwnd.0 as isize, Done::Sync(Ok(Report { downloaded: true, uploaded: false })));
            return;
        }
        let (hwnd, dir) = (self.hwnd.0 as isize, self.dir.clone());
        std::thread::spawn(move || {
            let r = s::sync_file(&dir, BASE_URL, &token, &code);
            after_sync(&dir, &r);
            post(hwnd, Done::Sync(r));
        });
    }

    /// Keep the code (typed, paired or new) and sync right away.
    fn use_code(&mut self, code: String) {
        self.secrets.code = Some(code);
        self.save_secrets();
        self.go(Phase::Ready);
        self.start_sync();
        self.render();
    }

    fn forget(&mut self, message: &str) {
        self.secrets = Secrets::default();
        self.save_secrets();
        self.go(Phase::SignedOut);
        self.message = message.into();
    }

    fn paired(&mut self, gen: u64, ev: PairEvent) {
        if gen != PAIR_GEN.load(Ordering::SeqCst) || self.phase != Phase::Join {
            return; // a pairing the window gave up on
        }
        match ev {
            PairEvent::Qr(text) => self.pair_qr = Some(text),
            PairEvent::Waiting => self.message.clear(),
            PairEvent::Failed(Error::NotLoggedIn) => {
                self.secrets.token = None;
                self.save_secrets();
                self.go(Phase::SignedOut);
                self.message = s::describe(&Error::NotLoggedIn);
            }
            PairEvent::Failed(e) => self.message = s::describe(&e),
            PairEvent::Paired(code) => {
                self.just_joined = true;
                self.use_code(code.to_display());
                return;
            }
        }
        self.render();
    }

    fn done(&mut self, d: Done) {
        if let Done::Pair(gen, ev) = d {
            self.paired(gen, ev);
            return;
        }
        self.busy = false;
        match d {
            Done::Pair(..) => {}
            Done::SignIn(Err(msg)) => {
                self.go(Phase::SignedOut);
                self.message = msg.unwrap_or_default();
            }
            Done::SignIn(Ok((token, has))) => {
                self.secrets.token = Some(token);
                self.save_secrets();
                if self.secrets.code.is_some() {
                    // signed in again after the session expired
                    self.go(Phase::Ready);
                    self.start_sync();
                } else {
                    match has {
                        // first device: make the code quietly; 查看復原碼 shows it later
                        Some(false) => self.use_code(RecoveryCode::generate().to_display()),
                        Some(true) => self.go(Phase::Join),
                        None => {
                            self.go(Phase::EnterCode { cloud_has_data: false });
                            self.message = "無法確認雲端有沒有資料；如果別台裝置設定過，請輸入它的復原碼。".into();
                        }
                    }
                }
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
            }
            Done::Sync(r) => {
                self.secrets = if self.demo { self.secrets.clone() } else { Secrets::load(&self.dir, dpapi::unprotect) };
                let joined = std::mem::take(&mut self.just_joined);
                match r {
                    Ok(report) => {
                        let text = s::describe_report(&report);
                        self.message = if joined { format!("加入成功！{text}") } else { text.into() };
                    }
                    Err(e) => {
                        match e {
                            Error::NotLoggedIn => self.go(Phase::SignedOut),
                            Error::WrongKey => self.go(Phase::Join),
                            _ => {}
                        }
                        self.message = s::describe(&e);
                    }
                }
            }
            Done::Delete(Ok(())) | Done::Delete(Err(Error::NotLoggedIn)) => {
                self.forget("帳號和雲端資料已刪除。這台電腦學過的詞還在。");
            }
            Done::Delete(Err(e)) => self.message = s::describe(&e),
        }
        self.render();
    }

    fn copy_code(&mut self) {
        unsafe {
            SendMessageW(self.edit, EM_SETSEL, WPARAM(0), LPARAM(-1));
            SendMessageW(self.edit, WM_COPY, WPARAM(0), LPARAM(0));
        }
        self.update(|app| app.message = "已複製復原碼。".into());
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::SignIn => {
                self.update(|app| {
                    app.go(Phase::SigningIn);
                    app.busy = true;
                });
                if self.demo {
                    return;
                }
                let hwnd = self.hwnd.0 as isize;
                std::thread::spawn(move || {
                    let r = match oauth::sign_in(&oauth::Config::google(), oauth::open_browser) {
                        Ok(id_token) => match Client::login(BASE_URL, "google", &id_token) {
                            Ok(token) => {
                                let has = Client::new(BASE_URL, &token).has_data().ok();
                                Ok((token, has))
                            }
                            Err(e) => Err(Some(s::describe(&e))),
                        },
                        Err(SignInError::Cancelled) => Err(None),
                        Err(e) => Err(Some(format!("{e}。"))),
                    };
                    post(hwnd, Done::SignIn(r));
                });
            }
            Action::CancelSignIn => {
                oauth::cancel();
                if self.demo {
                    self.done(Done::SignIn(Err(None)));
                }
            }
            Action::Join => self.update(|app| app.go(Phase::Join)),
            Action::ManualEntry => self.update(|app| app.go(Phase::EnterCode { cloud_has_data: true })),
            Action::MakeNewCode => self.use_code(RecoveryCode::generate().to_display()),
            Action::EnterCode => match RecoveryCode::parse(&edit_text(self.edit)) {
                Ok(c) => self.use_code(c.to_display()),
                Err(e) => self.update(|app| app.message = s::describe(&e)),
            },
            Action::SyncNow => self.start_sync(),
            Action::ToggleCode => self.update(|app| {
                app.show_code = !app.show_code;
                app.show_qr = false;
                app.message.clear();
            }),
            Action::TogglePairQr => self.update(|app| {
                app.show_qr = !app.show_qr;
                app.show_code = false;
                app.message.clear();
            }),
            Action::Logout => {
                if let (Some(token), false) = (self.secrets.token.clone(), self.demo) {
                    std::thread::spawn(move || {
                        let _ = Client::new(BASE_URL, &token).logout(); // fine if it fails
                    });
                }
                self.update(|app| app.forget("已登出。這台電腦學過的詞還在。"));
            }
            Action::DeleteAccount => {} // handled in wndproc: needs a modal confirmation first
        }
    }

    fn delete_account(&mut self) {
        let Some(token) = self.secrets.token.clone() else { return };
        self.update(|app| app.busy = true);
        let hwnd = self.hwnd.0 as isize;
        if self.demo {
            post(hwnd, Done::Delete(Ok(())));
            return;
        }
        std::thread::spawn(move || post(hwnd, Done::Delete(Client::new(BASE_URL, &token).delete_account())));
    }
}

fn scale(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

/// Create the controls; `App::layout` places them.
unsafe fn create_controls(hwnd: HWND) -> App {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let font = |pt: i32, weight: i32, face: PCWSTR| CreateFontW(-scale(pt * 4 / 3, dpi), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face);
    let ui = font(10, 400, w!("Microsoft JhengHei UI"));
    let bold = font(13, 700, w!("Microsoft JhengHei UI"));
    let mono = font(12, 400, w!("Consolas"));
    let inst = dll::instance();
    let child = |class: PCWSTR, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, id: i32, f: HFONT| {
        let c = CreateWindowExW(
            ex,
            class,
            w!(""),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            hwnd,
            HMENU(id as isize as *mut _),
            inst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(c, WM_SETFONT, WPARAM(f.0 as usize), LPARAM(1));
        c
    };
    let label = |f: HFONT| child(w!("STATIC"), WINDOW_STYLE(0), WINDOW_EX_STYLE(0), 0, f);
    let title = label(bold);
    let body = label(ui);
    let hint = label(ui);
    let edit = child(w!("EDIT"), WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32), WS_EX_CLIENTEDGE, ID_EDIT, mono);
    // the code is Latin letters: keep the IME (this one included) off in the field
    let _ = ImmAssociateContextEx(edit, HIMC::default(), 0);
    let copy = child(w!("BUTTON"), WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32), WINDOW_EX_STYLE(0), ID_COPY, ui);
    let mut buttons = [HWND::default(); BUTTONS];
    for (i, b) in buttons.iter_mut().enumerate() {
        let style = if i == 0 { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
        *b = child(w!("BUTTON"), WS_TABSTOP | WINDOW_STYLE(style as u32), WINDOW_EX_STYLE(0), ID_BUTTON + i as i32, ui);
    }
    let note = label(ui);
    App {
        hwnd,
        title,
        body,
        hint,
        edit,
        copy,
        buttons,
        note,
        ui,
        fonts: vec![ui, bold, mono],
        dpi,
        dir: user_dir(),
        secrets: Secrets::default(),
        phase: Phase::SignedOut,
        busy: false,
        message: String::new(),
        show_code: false,
        show_qr: false,
        pair_qr: None,
        qr: None,
        qr_at: None,
        just_joined: false,
        demo: false,
        rendered: None,
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            if id == IDCANCEL.0 {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            if id == ID_COPY {
                with_app(|app| app.copy_code());
                return LRESULT(0);
            }
            let index = if id == IDOK.0 {
                Some(0)
            } else {
                (ID_BUTTON..ID_BUTTON + BUTTONS as i32).contains(&id).then(|| (id - ID_BUTTON) as usize)
            };
            let Some(index) = index else { return DefWindowProcW(hwnd, msg, wparam, lparam) };
            let action = with_app(|app| if app.busy && app.phase != Phase::SigningIn { None } else { app.actions().get(index).map(|a| a.1) }).flatten();
            match action {
                Some(Action::DeleteAccount) => {
                    let answer = MessageBoxW(
                        hwnd,
                        w!("雲端的詞庫會一併刪除，無法復原。各裝置上學過的詞不受影響。\r\n\r\n確定要刪除帳號嗎？"),
                        w!("刪除帳號"),
                        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                    );
                    if answer == IDYES {
                        with_app(|app| app.delete_account());
                    }
                }
                Some(a) => {
                    with_app(|app| app.act(a));
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            with_app(|app| app.paint(dc));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DONE => {
            let done = Box::from_raw(lparam.0 as *mut Done);
            with_app(|app| app.done(*done));
            LRESULT(0)
        }
        WM_CLOSE => {
            if with_app(|app| app.phase == Phase::SigningIn).unwrap_or(false) {
                oauth::cancel();
            }
            stop_pairing();
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// rundll32 entry point: `rundll32 zhuyin_shuangpin.dll,SyncWindow [demo:signin|join|enter|ready|pair]`.
/// "demo:" shows a fake state for checking the layout (nothing is stored or sent).
///
/// # Safety
/// Called by rundll32 with a valid (possibly empty) command line.
#[no_mangle]
pub unsafe extern "system" fn SyncWindowW(_parent: HWND, _inst: HINSTANCE, cmdline: PCWSTR, _show: i32) {
    let arg = if cmdline.is_null() { String::new() } else { cmdline.to_string().unwrap_or_default() };
    // one window at a time
    if let Ok(existing) = FindWindowW(CLASS, None) {
        if !existing.is_invalid() {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            return;
        }
    }
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: dll::instance(),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
        lpszClassName: CLASS,
        ..Default::default()
    };
    RegisterClassExW(&class);
    let Ok(hwnd) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS,
        w!("注音雙拼同步"),
        STYLE,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        100,
        100,
        None,
        None,
        dll::instance(),
        None,
    ) else {
        return;
    };

    let mut app = create_controls(hwnd);
    if let Some(state) = arg.trim().strip_prefix("demo:") {
        app.demo = true;
        app.secrets.token = (state != "signin").then(|| "demo".into());
        match state {
            "join" => app.go(Phase::Join),
            "enter" => app.go(Phase::EnterCode { cloud_has_data: true }),
            "ready" | "pair" => {
                app.secrets.code = Some(RecoveryCode::generate().to_display());
                app.go(Phase::Ready);
                app.show_qr = state == "pair";
                app.message = "已同步：下載了新的詞。".into();
            }
            _ => app.go(Phase::SignedOut),
        }
    } else {
        app.secrets = Secrets::load(&app.dir, dpapi::unprotect);
        let phase = match (&app.secrets.token, &app.secrets.code) {
            (None, _) => Phase::SignedOut,
            (Some(_), None) => Phase::Join,
            (Some(_), Some(_)) => Phase::Ready,
        };
        app.go(phase);
    }
    app.render(); // sizes the window for its content
    APP.with(|a| *a.borrow_mut() = Some(app));

    // centred on its screen
    let mut rect = RECT::default();
    let _ = GetWindowRect(hwnd, &mut rect);
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let _ = SetWindowPos(hwnd, None, (sw - w) / 2, ((sh - h) / 3).max(0), 0, 0, SWP_NOSIZE | SWP_NOZORDER);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        if IsDialogMessageW(hwnd, &msg).as_bool() {
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    stop_pairing();
    if let Some(app) = APP.with(|a| a.borrow_mut().take()) {
        for f in app.fonts {
            let _ = DeleteObject(f);
        }
    }
}
