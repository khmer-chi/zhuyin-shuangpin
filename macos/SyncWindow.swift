// 同步…: sign in with Google, set up the recovery code, and sync learned words (end-to-end
// encrypted, crates/zsp-sync). The Google sign-in runs in Rust (zsp_sync_google_sign_in: the
// default browser + a loopback redirect + PKCE). The session token and the recovery code live
// in the login Keychain; network calls run off the main thread, on a copy of the user
// dictionary, so typing never waits for them (zsp_sync_run merges the result back).
import Cocoa
import Security

private func takeString(_ p: UnsafeMutablePointer<CChar>?) -> String? {
    guard let p else { return nil }
    defer { zsp_string_free(p) }
    return String(cString: p)
}

/// Generic-password items in the login Keychain.
enum SyncKeychain {
    static let service = "dev.zsp.inputmethod.ZhuyinShuangpin.sync"

    private static func query(_ account: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: account]
    }

    static func get(_ account: String) -> String? {
        var q = query(account)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
        return String(data: d, encoding: .utf8)
    }

    static func set(_ account: String, _ value: String?) {
        SecItemDelete(query(account) as CFDictionary)
        guard let value else { return }
        var q = query(account)
        q[kSecValueData as String] = Data(value.utf8)
        q[kSecAttrLabel as String] = "注音雙拼同步"
        SecItemAdd(q as CFDictionary, nil)
    }
}

final class SyncController: NSObject, NSWindowDelegate {
    static let shared = SyncController()
    static let baseURL = "https://sync.zhuyin.taiwan.im"
    /// auto-sync at most this often while the input method is in use
    static let autoInterval: TimeInterval = 10 * 60

    enum Phase: Equatable {
        case signedOut
        case signingIn
        /// first device: a fresh code to write down
        case newCode(String)
        /// type the code another device made (`cloudHasData`: the account already has a copy)
        case enterCode
        case ready
    }

    private(set) var token: String?
    private(set) var code: String?
    private(set) var phase: Phase = .signedOut
    private(set) var busy = false
    private(set) var message: String?
    private(set) var lastSync: Date?
    private var cloudHasData = false
    private var showCode = false
    private var lastAttempt = Date.distantPast
    /// screenshots: fake state, nothing stored or sent
    private(set) var demo = false

    private let defaults = UserDefaults.standard
    private var window: NSWindow?
    private var codeField: NSTextField?
    private lazy var fieldEditor: NSTextView = {
        let t = NSTextView()
        t.isFieldEditor = true
        return t
    }()

    private var loaded = false

    /// Read the stored session the first time it's needed (not in demo mode).
    private func loadStored() {
        guard !loaded, !demo else { return }
        loaded = true
        token = SyncKeychain.get("token")
        code = SyncKeychain.get("code")
        lastSync = defaults.object(forKey: "syncLast") as? Date
        phase = token == nil ? .signedOut : (code == nil ? .enterCode : .ready)
        cloudHasData = true
    }

    /// `--sync-window signin|new|enter|ready`: a fake state for screenshots.
    func startDemo(_ state: String) {
        demo = true
        token = state == "signin" ? nil : "demo"
        code = nil
        switch state {
        case "new": phase = .newCode(takeString(zsp_sync_new_code()) ?? "")
        case "enter": phase = .enterCode; cloudHasData = true
        case "ready":
            code = takeString(zsp_sync_new_code())
            phase = .ready
            lastSync = Date()
            message = describe(1)
        case "progress": phase = .signingIn
        default: phase = .signedOut
        }
    }

    // MARK: window

    func showWindow() {
        loadStored()
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: 300),
                             styleMask: [.titled, .closable], backing: .buffered, defer: false)
            w.title = "注音雙拼同步"
            w.isReleasedWhenClosed = false
            w.delegate = self
            window = w
        }
        rebuild()
        // the input method is a background-only app: become a (Dock-less) regular one to take focus
        NSApp.setActivationPolicy(.accessory)
        window?.center()
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
    }

    func windowWillClose(_ notification: Notification) {
        if phase == .signingIn { zsp_sync_cancel_sign_in() }
        if !demo { NSApp.setActivationPolicy(.prohibited) }
    }

    /// The recovery code field types plain letters even though this process is the input method.
    func windowWillReturnFieldEditor(_ sender: NSWindow, to client: Any?) -> Any? {
        fieldEditor.inputContext?.allowedInputSourceLocales = [NSAllRomanInputSourcesLocaleIdentifier]
        return fieldEditor
    }

    private func label(_ text: String, size: CGFloat = 13, bold: Bool = false, secondary: Bool = false) -> NSTextField {
        let l = NSTextField(wrappingLabelWithString: text)
        l.font = bold ? .boldSystemFont(ofSize: size) : .systemFont(ofSize: size)
        if secondary { l.textColor = .secondaryLabelColor }
        l.preferredMaxLayoutWidth = 392
        return l
    }

    private func button(_ title: String, _ action: Selector, primary: Bool = false) -> NSButton {
        let b = NSButton(title: title, target: self, action: action)
        b.bezelStyle = .rounded
        if primary { b.keyEquivalent = "\r" }
        b.isEnabled = !busy
        return b
    }

    private func row(_ views: [NSView]) -> NSStackView {
        let s = NSStackView(views: views)
        s.orientation = .horizontal
        s.spacing = 8
        return s
    }

    private func codeLabel(_ c: String) -> NSTextField {
        let groups = c.split(separator: "-")
        let rows = stride(from: 0, to: groups.count, by: 4).map { groups[$0..<min($0 + 4, groups.count)].joined(separator: " ") }
        let l = NSTextField(labelWithString: rows.joined(separator: "\n"))
        l.font = .monospacedSystemFont(ofSize: 20, weight: .semibold)
        l.isSelectable = true
        l.alignment = .center
        return l
    }

    private func rebuild() {
        guard let window else { return }
        codeField = nil
        var views: [NSView] = []
        switch phase {
        case .signedOut:
            views.append(label("同步學過的詞", size: 15, bold: true))
            views.append(label("登入後，學過的詞可以在這台 Mac 和你的其他裝置（Windows、iPhone、Android）之間同步。詞庫會先在這台 Mac 用復原碼加密，伺服器只存加密過的資料，看不到你打了什麼。"))
            views.append(button("使用 Google 登入…", #selector(signIn), primary: true))
            views.append(label("會打開瀏覽器完成登入。Mac 目前只支援 Google 登入：在 iPhone 用 Apple 登入的帳號是另一個帳號，資料不相通；要一起同步，請在每台裝置都用同一個 Google 帳號。", size: 11, secondary: true))
        case .signingIn:
            views.append(label("請在瀏覽器完成 Google 登入", size: 15, bold: true))
            let spin = NSProgressIndicator()
            spin.style = .spinning
            spin.controlSize = .small
            spin.startAnimation(nil)
            views.append(row([spin, label("等待瀏覽器回應…", secondary: true)]))
            let cancel = NSButton(title: "取消", target: self, action: #selector(cancelSignIn))
            cancel.bezelStyle = .rounded
            views.append(cancel)
        case .newCode(let c):
            views.append(label("你的復原碼", size: 15, bold: true))
            views.append(codeLabel(c))
            views.append(label("請抄下來或存進密碼管理工具。其他裝置要輸入同一組復原碼才能同步。弄丟復原碼，雲端的資料就救不回來（各裝置上學過的詞不受影響）。"))
            views.append(row([button("我記下了，開始同步", #selector(confirmNewCode), primary: true),
                              button("拷貝", #selector(copyNewCode)),
                              button("我已經有復原碼", #selector(haveCode))]))
        case .enterCode:
            views.append(label("輸入復原碼", size: 15, bold: true))
            views.append(label(cloudHasData
                ? "這個帳號已經在別台裝置設定過同步。請輸入當初記下的復原碼（大小寫和空格都沒關係）。"
                : "輸入在別台裝置記下的復原碼（大小寫和空格都沒關係）。"))
            let f = NSTextField(string: "")
            f.placeholderString = "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"
            f.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
            f.widthAnchor.constraint(equalToConstant: 392).isActive = true
            codeField = f
            views.append(f)
            var buttons = [button("確定", #selector(enterCode), primary: true)]
            if !cloudHasData { buttons.append(button("改為產生新的復原碼", #selector(makeNewCode))) }
            buttons.append(button("登出", #selector(logout)))
            views.append(row(buttons))
        case .ready:
            views.append(label("同步已開啟", size: 15, bold: true))
            let when = lastSync.map { Self.dateFormatter.string(from: $0) } ?? "還沒同步"
            views.append(label("上次同步：\(when)", secondary: true))
            views.append(label("使用輸入法時會自動同步（最多每 10 分鐘一次）。在其他裝置登入同一個 Google 帳號、輸入同一組復原碼即可。", size: 11, secondary: true))
            if showCode, let c = code { views.append(codeLabel(c)) }
            views.append(row([button("立即同步", #selector(syncNow), primary: true),
                              button(showCode ? "隱藏復原碼" : "顯示復原碼", #selector(toggleCode)),
                              button("登出", #selector(logout)),
                              button("刪除帳號…", #selector(deleteAccount))]))
        }
        if busy, phase != .signingIn {
            let spin = NSProgressIndicator()
            spin.style = .spinning
            spin.controlSize = .small
            spin.startAnimation(nil)
            views.append(spin)
        }
        if let m = message { views.append(label(m, size: 12)) }

        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 20, left: 24, bottom: 20, right: 24)
        for v in views where v is NSTextField && (v as! NSTextField).alignment == .center {
            v.widthAnchor.constraint(equalToConstant: 392).isActive = true
        }
        stack.translatesAutoresizingMaskIntoConstraints = false
        let content = NSView()
        content.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            stack.topAnchor.constraint(equalTo: content.topAnchor),
            stack.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            stack.widthAnchor.constraint(equalToConstant: 440),
        ])
        window.contentView = content
        window.setContentSize(content.fittingSize)
        if let codeField { window.makeFirstResponder(codeField) }
    }

    static let dateFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "zh_TW")
        f.dateFormat = "M月d日 HH:mm"
        return f
    }()

    private func update(_ change: () -> Void) {
        change()
        rebuild()
    }

    // MARK: actions

    @objc private func signIn() {
        guard !demo else { return }
        update { phase = .signingIn; message = nil }
        let base = Self.baseURL
        DispatchQueue.global(qos: .userInitiated).async {
            var status: Int32 = 0
            guard let idToken = takeString(zsp_sync_google_sign_in(&status)) else {
                DispatchQueue.main.async { self.signInFailed(status) }
                return
            }
            let token = takeString(zsp_sync_login(base, "google", idToken, &status))
            let has = token.map { zsp_sync_has_data(base, $0) } ?? 0
            DispatchQueue.main.async {
                guard let token else { self.signInFailed(status); return }
                self.signedIn(token: token, hasData: has)
            }
        }
        NSApp.activate(ignoringOtherApps: true)
    }

    private func signInFailed(_ status: Int32) {
        update {
            phase = .signedOut
            message = status == ZSP_SYNC_CANCELLED ? nil : describe(status)
        }
    }

    private func signedIn(token: String, hasData: Int32) {
        self.token = token
        SyncKeychain.set("token", token)
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        if code != nil { // signing in again after the session expired
            update { phase = .ready }
            syncNow()
            return
        }
        update {
            switch hasData {
            case 0: phase = .newCode(takeString(zsp_sync_new_code()) ?? ""); message = nil
            case 1: phase = .enterCode; cloudHasData = true; message = nil
            default: phase = .enterCode; cloudHasData = false; message = describe(hasData) // couldn't tell: offer both
            }
        }
    }

    @objc private func cancelSignIn() {
        zsp_sync_cancel_sign_in()
    }

    @objc private func copyNewCode() {
        guard case .newCode(let c) = phase else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(c, forType: .string)
        update { message = "已拷貝復原碼。" }
    }

    @objc private func confirmNewCode() {
        guard case .newCode(let c) = phase else { return }
        useCode(c)
    }

    @objc private func haveCode() {
        update { phase = .enterCode; cloudHasData = false; message = nil }
    }

    @objc private func makeNewCode() {
        update { phase = .newCode(takeString(zsp_sync_new_code()) ?? ""); message = nil }
    }

    @objc private func enterCode() {
        guard let text = codeField?.stringValue, let c = takeString(zsp_sync_normalize_code(text)) else {
            update { message = describe(ZSP_SYNC_BAD_CODE) }
            return
        }
        useCode(c)
    }

    private func useCode(_ c: String) {
        code = c
        if !demo { SyncKeychain.set("code", c) }
        update { phase = .ready; message = nil }
        syncNow()
    }

    @objc private func toggleCode() {
        update { showCode.toggle() }
    }

    @objc func syncNow() {
        sync(quiet: false)
    }

    /// Called whenever the input method is activated: a quiet sync if the last one was long enough ago.
    func autoSyncIfDue() {
        loadStored()
        guard token != nil, code != nil, !demo, Date().timeIntervalSince(lastAttempt) >= Self.autoInterval else { return }
        sync(quiet: true)
    }

    private func sync(quiet: Bool) {
        guard let token, let code, !busy, !demo else { return }
        busy = true
        lastAttempt = Date()
        if !quiet { message = nil }
        if window?.isVisible == true { rebuild() }
        let base = Self.baseURL
        DispatchQueue.global(qos: quiet ? .utility : .userInitiated).async {
            let r = zsp_sync_run(base, token, code)
            DispatchQueue.main.async { self.finished(r, quiet: quiet) }
        }
    }

    private func finished(_ r: Int32, quiet: Bool) {
        busy = false
        if r >= 0 {
            lastSync = Date()
            defaults.set(lastSync, forKey: "syncLast")
            if !quiet || r & 1 != 0 { message = describe(r) }
        } else {
            if r == ZSP_SYNC_NOT_LOGGED_IN { forgetSession(); phase = .signedOut } // keep the code: signing in resumes
            if r == ZSP_SYNC_WRONG_CODE {
                code = nil
                SyncKeychain.set("code", nil)
                phase = .enterCode
                cloudHasData = true
            }
            if !quiet || r == ZSP_SYNC_NOT_LOGGED_IN || r == ZSP_SYNC_WRONG_CODE || r == ZSP_SYNC_PAYMENT_REQUIRED {
                message = describe(r)
            }
            if quiet { NSLog("ZhuyinShuangpin: auto-sync %d", r) }
        }
        if window?.isVisible == true { rebuild() }
    }

    @objc private func logout() {
        if let token, !demo {
            let base = Self.baseURL
            DispatchQueue.global().async { _ = zsp_sync_logout(base, token) } // fine if it fails
        }
        forgetSession()
        code = nil
        SyncKeychain.set("code", nil)
        update { phase = .signedOut; showCode = false; message = "已登出。這台 Mac 學過的詞還在。" }
    }

    @objc private func deleteAccount() {
        guard let window, let token else { return }
        let alert = NSAlert()
        alert.messageText = "刪除帳號？"
        alert.informativeText = "雲端的詞庫會一併刪除，無法復原。各裝置上學過的詞不受影響。"
        alert.alertStyle = .warning
        alert.addButton(withTitle: "刪除帳號和雲端資料").hasDestructiveAction = true
        alert.addButton(withTitle: "取消")
        alert.beginSheetModal(for: window) { response in
            guard response == .alertFirstButtonReturn else { return }
            self.update { self.busy = true }
            let base = Self.baseURL, demo = self.demo
            DispatchQueue.global().async {
                let r = demo ? 0 : zsp_sync_delete_account(base, token)
                DispatchQueue.main.async {
                    self.busy = false
                    guard r == 0 || r == ZSP_SYNC_NOT_LOGGED_IN else { self.update { self.message = self.describe(r) }; return }
                    self.forgetSession()
                    self.code = nil
                    SyncKeychain.set("code", nil)
                    self.update {
                        self.phase = .signedOut
                        self.showCode = false
                        self.message = "帳號和雲端資料已刪除。這台 Mac 學過的詞還在。"
                    }
                }
            }
        }
    }

    private func forgetSession() {
        token = nil
        lastSync = nil
        if demo { return }
        SyncKeychain.set("token", nil)
        defaults.removeObject(forKey: "syncLast")
    }

    func describe(_ r: Int32) -> String {
        switch r {
        case 0: return "已同步，沒有新的詞。"
        case 1: return "已同步：下載了新的詞。"
        case 2: return "已同步：上傳了這台 Mac 的新詞。"
        case 3: return "已同步：下載也上傳了新的詞。"
        case ZSP_SYNC_NOT_LOGGED_IN: return "登入已過期，請重新登入。"
        case ZSP_SYNC_WRONG_CODE: return "雲端的資料是用另一組復原碼加密的。請輸入第一次設定同步時記下的復原碼。"
        case ZSP_SYNC_BAD_CODE: return "復原碼不正確，請檢查有沒有打錯。"
        case ZSP_SYNC_NETWORK: return "連不上伺服器，請檢查網路。"
        case ZSP_SYNC_SERVER: return "同步伺服器發生錯誤，請稍後再試。"
        case ZSP_SYNC_PAYMENT_REQUIRED: return "這個帳號需要訂閱才能同步。"
        case ZSP_SYNC_NO_CLIENT_SECRET: return "這個版本沒有設定 Google 登入（缺少桌面用戶端密鑰），請改用正式版。"
        case ZSP_SYNC_TIMED_OUT: return "登入逾時，請再試一次。"
        default: return "同步沒有完成（\(r)）。"
        }
    }
}
