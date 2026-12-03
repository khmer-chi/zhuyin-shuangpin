# 注音雙拼 for Windows

A Text Services Framework (TSF) input method for Windows 10/11, written in Rust
(`crates/zsp-windows`, an in-proc COM DLL). It uses the same engine as the macOS
version and behaves the same way.

> Status: cross-compiled on macOS, **not yet run on a real Windows PC**. Expect
> rough edges; please report what you see.

## Keys

| Key | Action |
| --- | --- |
| letters | 雙拼 input |
| Shift+1 … Shift+5 | tone (一聲 … 輕聲) |
| 1 – 9 | pick a candidate on the current page |
| ← → | previous / next candidate |
| ↑ ↓ | previous / next page |
| Tab / Shift+Tab | move to the next / previous word in a sentence |
| Space / Enter | commit |
| Shift+Enter | commit the raw letters |
| Esc / Backspace | cancel / delete |
| Alt+1 … 9 | forget a learned word |
| tap Shift | 中 / 英 |
| Caps Lock | lowercase English (Shift for uppercase) |
| `` ` `` | symbol mode (大千 keyboard → 注音符號) |
| `, . ? ! : ; ( ) [ ] { } \ < > ~` | full-width punctuation |

The taskbar shows a **中/英** button: left click switches mode, right click
picks the key scheme (自然碼 / 小鶴 / 微軟雙拼 / 大千式注音雙拼) or opens **同步…**.

## Sync (optional)

同步… opens a small window (its own process: `rundll32 zhuyin_shuangpin.dll,SyncWindow`).
Sign in with Google in your default browser. On the first device the recovery
code is made and saved quietly (查看復原碼 shows it). On another device the
window shows a QR code: scan it with a phone that already syncs (注音雙拼 →
同步 → 掃描 QR code) and the code arrives end-to-end encrypted; typing it
(改為手動輸入復原碼) is the fallback, e.g. when the other device is a PC.
加入新裝置 shows the code as a QR code for a new phone to scan. After
that the input method syncs quietly at most every 10 minutes while you type;
the window also has 立即同步, 登出 and 刪除帳號. Learned words are encrypted
on the PC before upload. Only Google sign-in is offered on Windows: an
account made with Sign in with Apple on an iPhone is a different account.

The build needs the Google desktop client secret (see the main README:
`secrets/google-desktop-client-secret` or `ZSP_GOOGLE_DESKTOP_SECRET`).
`rundll32 <path>\zhuyin_shuangpin.dll,SyncWindow demo:join` (or `signin`,
`enter`, `ready`, `pair`) shows the window with fake data, nothing stored or sent.

## Files

| Where | What |
| --- | --- |
| `C:\Program Files\ZhuyinShuangpin\x64\` (or `arm64\`) | 64-bit DLL |
| `C:\Program Files\ZhuyinShuangpin\x86\` | 32-bit DLL for 32-bit apps |
| `C:\Program Files\ZhuyinShuangpin\data\` | `dict.bin`, `lm.bin` |
| `%APPDATA%\ZhuyinShuangpin\settings.json` | `{"scheme": "ziranma"}` |
| `%APPDATA%\ZhuyinShuangpin\user.json` | learned words |
| `%APPDATA%\ZhuyinShuangpin\sync.dat` | sync session + recovery code, DPAPI-encrypted |
| `%APPDATA%\ZhuyinShuangpin\sync-state.json` | last sync time |

## Build (on macOS or Linux)

```sh
cargo install cargo-xwin
rustup target add x86_64-pc-windows-msvc i686-pc-windows-msvc aarch64-pc-windows-msvc
cargo run -p zsp-cli --release -- --build-data data/generated   # dict.bin + lm.bin, if not built yet
windows/package.sh                               # → target/windows-package/
```

`cargo test -p zsp-windows` runs the key-handling tests on any OS.

## Install on Windows

1. Copy `target/windows-package` to the PC.
2. Open PowerShell **as administrator** in that folder and run
   `powershell -ExecutionPolicy Bypass -File .\install.ps1`.
   It copies the files to `C:\Program Files\ZhuyinShuangpin`, registers both
   DLLs with `regsvr32`, and adds 注音雙拼 to 中文(台灣) in your language list.
3. Press **Win+Space** and pick 注音雙拼. Apps that were already open need a
   restart to load it.

If it does not show up: Settings → Time & language → Language & region →
中文(台灣) → Language options → Add a keyboard → 注音雙拼.

Uninstall: `powershell -ExecutionPolicy Bypass -File .\install.ps1 -Uninstall`
(your learned words in `%APPDATA%\ZhuyinShuangpin` are kept).

`installer.iss` is an Inno Setup script stub for a setup .exe.

## Known limitations

- No underline on the composition yet (no display-attribute provider); the
  focused word in a sentence is not highlighted.
- Candidates cannot be clicked with the mouse.
- Each app keeps its own copy of the learned words in memory; they are saved
  after every commit and re-read when an app switches to the input method, so
  two apps typing at the same time can overwrite each other's newest words.
- Store / sandboxed (AppContainer) apps may not be allowed to read
  `%APPDATA%`; there it falls back to defaults and may not save learned words.
- On Windows on ARM, x64 apps running under emulation need an ARM64X build,
  which is not made yet; native ARM64 and 32-bit apps work.
- Sync (window, DPAPI, quiet background sync inside apps) only compiles so far;
  it has not been run on Windows. Sandboxed apps may not reach the network or
  DPAPI, so they just skip the quiet sync.
- Alt+digit (forget) depends on TSF passing Alt key combinations to the input
  method, which is not verified.
