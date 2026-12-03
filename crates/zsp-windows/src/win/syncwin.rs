//! 同步 window and quiet background sync.
//!
//! The window runs in its own process — `rundll32 zhuyin_shuangpin.dll,SyncWindow`, launched
//! from the taskbar button's menu — so the sign-in (which waits for the browser) never sits
//! inside the app being typed in. Network calls run on worker threads that post the result
//! back to the window. Token and recovery code are sealed with DPAPI (`sync.dat`).
//!
//! `auto_sync` runs inside each app using the input method: at most every 10 minutes
//! (shared across processes through sync-state.json), on a worker thread, merging into the
//! live engine.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateFontW, DeleteObject, GetSysColorBrush, COLOR_BTNFACE, HFONT};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::Ime::{ImmAssociateContextEx, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use zsp_sync::oauth::{self, SignInError};
use zsp_sync::{Client, Error, RecoveryCode, Report};

use super::{dll, dpapi, store, user_dir};
use crate::sync::{self as s, Secrets, State, BASE_URL};

const CLASS: PCWSTR = w!("ZhuyinShuangpinSync");
const WM_DONE: u32 = WM_APP + 1;
const ID_EDIT: i32 = 110;
const ID_BUTTON: i32 = 101; // .. 104
const EM_SETSEL: u32 = 0x00B1;
const EM_SETREADONLY: u32 = 0x00CF;
const WIDTH: i32 = 480;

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

#[derive(Clone, PartialEq)]
enum Phase {
    SignedOut,
    SigningIn,
    NewCode(String),
    EnterCode { cloud_has_data: bool },
    Ready,
}

#[derive(Clone, Copy)]
enum Action {
    SignIn,
    CancelSignIn,
    ConfirmNewCode,
    CopyCode,
    HaveCode,
    MakeNewCode,
    EnterCode,
    SyncNow,
    ToggleCode,
    Logout,
    DeleteAccount,
}

enum Done {
    /// Ok((token, has cloud data or unknown)); Err(None) = cancelled
    SignIn(Result<(String, Option<bool>), Option<String>>),
    Sync(Result<Report, Error>),
    Delete(Result<(), Error>),
}

struct App {
    hwnd: HWND,
    title: HWND,
    body: HWND,
    edit: HWND,
    buttons: [HWND; 4],
    note: HWND,
    fonts: Vec<HFONT>,
    dir: PathBuf,
    secrets: Secrets,
    phase: Phase,
    busy: bool,
    message: String,
    show_code: bool,
    demo: bool,
    /// the phase the controls were last drawn for
    rendered: Option<std::mem::Discriminant<Phase>>,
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

fn edit_text(h: HWND) -> String {
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

impl App {
    fn actions(&self) -> Vec<(&'static str, Action)> {
        match &self.phase {
            Phase::SignedOut => vec![("使用 Google 登入…", Action::SignIn)],
            Phase::SigningIn => vec![("取消", Action::CancelSignIn)],
            Phase::NewCode(_) => vec![
                ("我記下了，開始同步", Action::ConfirmNewCode),
                ("拷貝", Action::CopyCode),
                ("我已經有復原碼", Action::HaveCode),
            ],
            Phase::EnterCode { cloud_has_data } => {
                let mut v = vec![("確定", Action::EnterCode)];
                if !cloud_has_data {
                    v.push(("改為產生新的復原碼", Action::MakeNewCode));
                }
                v.push(("登出", Action::Logout));
                v
            }
            Phase::Ready => vec![
                ("立即同步", Action::SyncNow),
                (if self.show_code { "隱藏復原碼" } else { "顯示復原碼" }, Action::ToggleCode),
                ("登出", Action::Logout),
                ("刪除帳號…", Action::DeleteAccount),
            ],
        }
    }

    fn texts(&self) -> (&'static str, String) {
        match &self.phase {
            Phase::SignedOut => (
                "同步學過的詞",
                "登入後，學過的詞可以在這台電腦和你的其他裝置（Mac、iPhone、Android）之間同步。詞庫會先在這台電腦用復原碼加密，伺服器只存加密過的資料，看不到你打了什麼。\r\n\r\n會打開瀏覽器完成登入。Windows 目前只支援 Google 登入：在 iPhone 用 Apple 登入的帳號是另一個帳號，資料不相通。".into(),
            ),
            Phase::SigningIn => ("請在瀏覽器完成 Google 登入", "完成後回到這個視窗。".into()),
            Phase::NewCode(_) => (
                "你的復原碼",
                "請抄下來或存進密碼管理工具。其他裝置要輸入同一組復原碼才能同步。弄丟復原碼，雲端的資料就救不回來（各裝置上學過的詞不受影響）。".into(),
            ),
            Phase::EnterCode { cloud_has_data: true } => {
                ("輸入復原碼", "這個帳號已經在別台裝置設定過同步。請輸入當初記下的復原碼（大小寫和空格都沒關係）。".into())
            }
            Phase::EnterCode { cloud_has_data: false } => {
                ("輸入復原碼", "輸入在別台裝置記下的復原碼（大小寫和空格都沒關係）。".into())
            }
            Phase::Ready => {
                let when = State::load(&self.dir).last_sync.map_or("還沒同步".to_string(), |t| s::ago(t, s::now()));
                (
                    "同步已開啟",
                    format!("上次同步：{when}\r\n\r\n使用輸入法時會自動同步（最多每 10 分鐘一次）。在其他裝置登入同一個 Google 帳號、輸入同一組復原碼即可。"),
                )
            }
        }
    }

    /// Update every control for the current state.
    fn render(&mut self) {
        let (title, body) = self.texts();
        set_text(self.title, title);
        set_text(self.body, &body);
        let (edit_shown, wanted, editable) = match &self.phase {
            Phase::NewCode(c) => (true, c.clone(), false),
            Phase::EnterCode { .. } => (true, String::new(), true),
            Phase::Ready if self.show_code => (true, self.secrets.code.clone().unwrap_or_default(), false),
            _ => (false, String::new(), false),
        };
        unsafe {
            SendMessageW(self.edit, EM_SETREADONLY, WPARAM(!editable as usize), LPARAM(0));
        }
        // keep what the user is typing; otherwise show the code (or clear it)
        let entering = std::mem::discriminant(&self.phase);
        if !editable || self.rendered != Some(entering) {
            set_text(self.edit, &wanted);
        }
        self.rendered = Some(entering);
        show(self.edit, edit_shown);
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
        let note = if self.busy && self.phase != Phase::SigningIn { "正在同步…" } else { &self.message };
        set_text(self.note, note);
        if editable {
            unsafe {
                let _ = SetFocus(self.edit);
            }
        }
    }

    fn update(&mut self, f: impl FnOnce(&mut App)) {
        f(self);
        self.render();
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

    fn use_code(&mut self, code: String) {
        self.secrets.code = Some(code);
        self.save_secrets();
        self.phase = Phase::Ready;
        self.message.clear();
        self.start_sync();
        self.render();
    }

    fn forget(&mut self, message: &str) {
        self.secrets = Secrets::default();
        self.save_secrets();
        self.phase = Phase::SignedOut;
        self.show_code = false;
        self.message = message.into();
    }

    fn done(&mut self, d: Done) {
        self.busy = false;
        match d {
            Done::SignIn(Err(msg)) => {
                self.phase = Phase::SignedOut;
                self.message = msg.unwrap_or_default();
            }
            Done::SignIn(Ok((token, has))) => {
                self.secrets.token = Some(token);
                self.save_secrets();
                self.message.clear();
                if self.secrets.code.is_some() {
                    // signed in again after the session expired
                    self.phase = Phase::Ready;
                    self.start_sync();
                } else {
                    self.phase = match has {
                        Some(false) => Phase::NewCode(RecoveryCode::generate().to_display()),
                        Some(true) => Phase::EnterCode { cloud_has_data: true },
                        None => {
                            self.message = "無法確認雲端有沒有資料；如果別台裝置設定過，請輸入它的復原碼。".into();
                            Phase::EnterCode { cloud_has_data: false }
                        }
                    };
                }
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
            }
            Done::Sync(r) => {
                self.secrets = if self.demo { self.secrets.clone() } else { Secrets::load(&self.dir, dpapi::unprotect) };
                match r {
                    Ok(report) => self.message = s::describe_report(&report).into(),
                    Err(e) => {
                        self.message = s::describe(&e);
                        match e {
                            Error::NotLoggedIn => self.phase = Phase::SignedOut,
                            Error::WrongKey => self.phase = Phase::EnterCode { cloud_has_data: true },
                            _ => {}
                        }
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

    fn act(&mut self, a: Action) {
        match a {
            Action::SignIn => {
                self.update(|app| {
                    app.phase = Phase::SigningIn;
                    app.busy = true;
                    app.message.clear();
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
            Action::ConfirmNewCode => {
                if let Phase::NewCode(c) = self.phase.clone() {
                    self.use_code(c);
                }
            }
            Action::CopyCode => unsafe {
                SendMessageW(self.edit, EM_SETSEL, WPARAM(0), LPARAM(-1));
                SendMessageW(self.edit, WM_COPY, WPARAM(0), LPARAM(0));
                self.update(|app| app.message = "已拷貝復原碼。".into());
            },
            Action::HaveCode => self.update(|app| {
                app.phase = Phase::EnterCode { cloud_has_data: false };
                app.message.clear();
            }),
            Action::MakeNewCode => self.update(|app| {
                app.phase = Phase::NewCode(RecoveryCode::generate().to_display());
                app.message.clear();
            }),
            Action::EnterCode => match RecoveryCode::parse(&edit_text(self.edit)) {
                Ok(c) => self.use_code(c.to_display()),
                Err(e) => self.update(|app| app.message = s::describe(&e)),
            },
            Action::SyncNow => self.start_sync(),
            Action::ToggleCode => self.update(|app| app.show_code = !app.show_code),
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

unsafe fn create_controls(hwnd: HWND) -> App {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let font = |pt: i32, weight: i32, face: PCWSTR| CreateFontW(-scale(pt * 4 / 3, dpi), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face);
    let ui = font(10, 400, w!("Microsoft JhengHei UI"));
    let bold = font(13, 700, w!("Microsoft JhengHei UI"));
    let mono = font(12, 400, w!("Consolas"));
    let inst = dll::instance();
    let child = |class: PCWSTR, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE, id: i32, x: i32, y: i32, w: i32, h: i32, f: HFONT| {
        let c = CreateWindowExW(
            ex,
            class,
            w!(""),
            WS_CHILD | WS_VISIBLE | style,
            scale(x, dpi),
            scale(y, dpi),
            scale(w, dpi),
            scale(h, dpi),
            hwnd,
            HMENU(id as isize as *mut _),
            inst,
            None,
        )
        .unwrap_or_default();
        SendMessageW(c, WM_SETFONT, WPARAM(f.0 as usize), LPARAM(1));
        c
    };
    let inner = WIDTH - 48;
    let title = child(w!("STATIC"), WINDOW_STYLE(0), WINDOW_EX_STYLE(0), 0, 24, 18, inner, 28, bold);
    let body = child(w!("STATIC"), WINDOW_STYLE(0), WINDOW_EX_STYLE(0), 0, 24, 52, inner, 104, ui);
    let edit = child(
        w!("EDIT"),
        WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        WS_EX_CLIENTEDGE,
        ID_EDIT,
        24,
        162,
        inner,
        30,
        mono,
    );
    // the code is Latin letters: keep the IME (this one included) off in the field
    let _ = ImmAssociateContextEx(edit, HIMC::default(), 0);
    let widths = [150, 96, 130, 96];
    let mut x = 24;
    let mut buttons = [HWND::default(); 4];
    for (i, w) in widths.iter().enumerate() {
        let style = if i == 0 { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
        buttons[i] = child(
            w!("BUTTON"),
            WS_TABSTOP | WINDOW_STYLE(style as u32),
            WINDOW_EX_STYLE(0),
            ID_BUTTON + i as i32,
            x,
            206,
            *w,
            32,
            ui,
        );
        x += w + 8;
    }
    let note = child(w!("STATIC"), WINDOW_STYLE(0), WINDOW_EX_STYLE(0), 0, 24, 250, inner, 44, ui);
    App {
        hwnd,
        title,
        body,
        edit,
        buttons,
        note,
        fonts: vec![ui, bold, mono],
        dir: user_dir(),
        secrets: Secrets::default(),
        phase: Phase::SignedOut,
        busy: false,
        message: String::new(),
        show_code: false,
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
            let index = if id == IDOK.0 { Some(0) } else { (id - ID_BUTTON >= 0 && id - ID_BUTTON < 4).then(|| (id - ID_BUTTON) as usize) };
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
        WM_DONE => {
            let done = Box::from_raw(lparam.0 as *mut Done);
            with_app(|app| app.done(*done));
            LRESULT(0)
        }
        WM_CLOSE => {
            if with_app(|app| app.phase == Phase::SigningIn).unwrap_or(false) {
                oauth::cancel();
            }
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

/// rundll32 entry point: `rundll32 zhuyin_shuangpin.dll,SyncWindow [demo:signin|new|enter|ready]`.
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
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let Ok(hwnd) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS,
        w!("注音雙拼同步"),
        style,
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
    // client area WIDTH x 310 at this window's DPI, centred on its screen
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut rect = windows::Win32::Foundation::RECT { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(310, dpi) };
    let _ = windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rect, style, false, WINDOW_EX_STYLE(0), dpi);
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let _ = SetWindowPos(hwnd, None, (sw - w) / 2, (sh - h) / 3, w, h, SWP_NOZORDER);

    let mut app = create_controls(hwnd);
    if let Some(state) = arg.trim().strip_prefix("demo:") {
        app.demo = true;
        app.secrets.token = (state != "signin").then(|| "demo".into());
        app.phase = match state {
            "new" => Phase::NewCode(RecoveryCode::generate().to_display()),
            "enter" => Phase::EnterCode { cloud_has_data: true },
            "ready" => {
                app.secrets.code = Some(RecoveryCode::generate().to_display());
                app.message = "已同步：下載了新的詞。".into();
                Phase::Ready
            }
            _ => Phase::SignedOut,
        };
    } else {
        app.secrets = Secrets::load(&app.dir, dpapi::unprotect);
        app.phase = match (&app.secrets.token, &app.secrets.code) {
            (None, _) => Phase::SignedOut,
            (Some(_), None) => Phase::EnterCode { cloud_has_data: true },
            (Some(_), Some(_)) => Phase::Ready,
        };
    }
    app.render();
    APP.with(|a| *a.borrow_mut() = Some(app));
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
    if let Some(app) = APP.with(|a| a.borrow_mut().take()) {
        for f in app.fonts {
            let _ = DeleteObject(f);
        }
    }
}
