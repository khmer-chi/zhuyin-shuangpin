// 同步…: sign in with Google, get the recovery code onto this Mac, and sync learned words
// (end-to-end encrypted, crates/zsp-sync). The Google sign-in runs in Rust
// (zsp_sync_google_sign_in: the default browser + a loopback redirect + PKCE). The session
// token and the recovery code live in the login Keychain; network calls run off the main
// thread, on a copy of the user dictionary, so typing never waits for them (zsp_sync_run
// merges the result back).
//
// Nobody has to write the recovery code down: the first device makes one silently; a new
// device takes it from iCloud Keychain (shared with the iPhone app) or from another device
// by QR code (pairing), and typing it stays as a fallback.
import Cocoa
import Security
import UserNotifications

private func takeString(_ p: UnsafeMutablePointer<CChar>?) -> String? {
    guard let p else { return nil }
    defer { zsp_string_free(p) }
    return String(cString: p)
}

/// Generic-password items in the login Keychain (this Mac only).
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

/// The recovery code in iCloud Keychain, shared with the iPhone app (and other Macs on the
/// same Apple ID): a synchronizable item in the team's shared access group. Needs the
/// `keychain-access-groups` entitlement, which only the Developer ID build has (package.sh
/// embeds the provisioning profile); elsewhere every call fails with errSecMissingEntitlement
/// and sync falls back to pairing.
enum SharedCode {
    static let service = "im.taiwan.zhuyin.sync.code"
    static let account = "code"
    static let group = "2JNWA862PG.im.taiwan.zhuyin.shared"

    private static func query() -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: account,
         kSecAttrAccessGroup as String: group,
         kSecAttrSynchronizable as String: true,
         kSecUseDataProtectionKeychain as String: true]
    }

    /// The stored code (normalized), or nil with the status (errSecItemNotFound, errSecMissingEntitlement, …).
    static func read() -> (String?, OSStatus) {
        var q = query()
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        let s = SecItemCopyMatching(q as CFDictionary, &out)
        guard s == errSecSuccess, let d = out as? Data, let text = String(data: d, encoding: .utf8) else {
            return (nil, s == errSecSuccess ? errSecDecode : s)
        }
        return (takeString(zsp_sync_normalize_code(text)), s)
    }

    /// Store `code` (no-op if it's already there). Returns the status of the last call.
    @discardableResult
    static func write(_ code: String) -> OSStatus {
        let (current, readStatus) = read()
        if current == code { return errSecSuccess }
        if readStatus == errSecMissingEntitlement { return readStatus }
        let data = Data(code.utf8)
        let s = SecItemUpdate(query() as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        guard s == errSecItemNotFound else { return s }
        var q = query()
        q[kSecValueData as String] = data
        q[kSecAttrLabel as String] = "注音雙拼同步復原碼"
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        return SecItemAdd(q as CFDictionary, nil)
    }
}

/// A QR code drawn module by module: black on white with a 4-module quiet zone, whole points
/// per module so it stays crisp, the same in dark mode.
final class QRView: NSView {
    private let dark: [Bool]
    private let count: Int
    private let module: CGFloat

    /// `side`: the largest size it may take (points).
    init?(text: String, side: CGFloat) {
        var w: Int32 = 0
        guard let m = takeString(zsp_qr_modules(text, &w)), w > 0 else { return nil }
        count = Int(w)
        dark = m.map { $0 == "1" }
        module = max(2, (side / CGFloat(count + 8)).rounded(.down))
        let size = module * CGFloat(count + 8)
        super.init(frame: NSRect(x: 0, y: 0, width: size, height: size))
        setAccessibilityElement(true)
        setAccessibilityRole(.image)
        setAccessibilityLabel("QR code")
    }

    required init?(coder: NSCoder) { fatalError() }

    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { frame.size }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.white.setFill()
        bounds.fill()
        NSColor.black.setFill()
        for i in dark.indices where dark[i] {
            NSRect(x: CGFloat(4 + i % count) * module, y: CGFloat(4 + i / count) * module,
                   width: module, height: module).fill()
        }
    }
}

/// New device: open a pairing slot, show its QR code, and poll until a device that has the
/// code answers it (zsp_sync_pair_*). Runs on a background thread; callbacks come on the main
/// thread and stop once `stop()` is called. An expired slot (10 min) is silently replaced.
final class PairingSession {
    private let base: String
    private let token: String
    private let interval: TimeInterval
    private let lock = NSLock()
    private var stopped = false
    /// the QR text to show (again, after a new slot)
    var onQR: (String) -> Void = { _ in }
    /// 0 when all is well again, < 0 a problem that it keeps retrying (network)
    var onStatus: (Int32) -> Void = { _ in }
    /// the other device's recovery code; the session is over
    var onCode: (String) -> Void = { _ in }
    /// a problem retrying won't fix (signed out, …); the session is over
    var onFail: (Int32) -> Void = { _ in }

    init(base: String, token: String, interval: TimeInterval = 2) {
        self.base = base
        self.token = token
        self.interval = interval
    }

    var isStopped: Bool { lock.lock(); defer { lock.unlock() }; return stopped }

    func stop() { lock.lock(); stopped = true; lock.unlock() }

    func start() {
        Thread.detachNewThread { [self] in run() }
    }

    private func main(_ f: @escaping () -> Void) {
        DispatchQueue.main.async { [self] in if !isStopped { f() } }
    }

    /// Sleep in short steps so stop() takes effect quickly.
    private func pause(_ seconds: TimeInterval) {
        let end = Date().addingTimeInterval(seconds)
        while !isStopped, Date() < end { Thread.sleep(forTimeInterval: 0.1) }
    }

    private static func fatal(_ r: Int32) -> Bool {
        r == ZSP_SYNC_NOT_LOGGED_IN || r == ZSP_SYNC_BAD_ARGS || r == ZSP_SYNC_PAYMENT_REQUIRED
    }

    private func run() {
        var state: String?
        var failing = false
        while !isStopped {
            if state == nil {
                guard let s = takeString(zsp_pair_new()), let qr = takeString(zsp_pair_qr_text(s)) else {
                    main { self.onFail(ZSP_SYNC_BAD_ARGS) }
                    return
                }
                let r = zsp_sync_pair_open(base, token, s)
                if r != 0 {
                    if Self.fatal(r) { main { self.onFail(r) }; return }
                    failing = true
                    main { self.onStatus(r) }
                    pause(max(interval, 5))
                    continue
                }
                state = s
                main { self.onQR(qr) }
            }
            pause(interval)
            guard !isStopped, let s = state else { break }
            var st: Int32 = 0
            if let code = takeString(zsp_sync_pair_poll(base, token, s, &st)) {
                // the session ends here; the code is delivered even if stop() races with it
                lock.lock(); let wasStopped = stopped; stopped = true; lock.unlock()
                if !wasStopped { DispatchQueue.main.async { self.onCode(code) } }
                return
            }
            if st == 0 || st == ZSP_SYNC_PAIR_EXPIRED {
                if failing { failing = false; main { self.onStatus(0) } }
                if st == ZSP_SYNC_PAIR_EXPIRED { state = nil }
            } else if Self.fatal(st) {
                main { self.onFail(st) }
                return
            } else {
                failing = true
                main { self.onStatus(st) }
            }
        }
    }
}

final class SyncController: NSObject, NSWindowDelegate {
    static let shared = SyncController()
    /// ZSP_SYNC_URL: a local test server (sync/: npx wrangler dev)
    static let baseURL = ProcessInfo.processInfo.environment["ZSP_SYNC_URL"] ?? "https://sync.zhuyin.taiwan.im"
    /// auto-sync at most this often while the input method is in use
    static let autoInterval: TimeInterval = 10 * 60
    static let firstDeviceBanner = "這是這個帳號的第一台裝置，什麼都不用抄。之後要加入其他裝置，照下面「加入新裝置」做就好。"

    enum Phase: Equatable {
        case signedOut
        case signingIn
        /// new device: looking for the code in iCloud Keychain / trying it
        case joining
        /// new device: showing a pairing QR code for a device that has the code
        case pairing
        /// type the code another device shows (`cloudHasData`: the account already has a copy)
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
    /// ready screen: the recovery code / its QR code are on screen (until the window closes)
    private var showCode = false
    private var showQR = false
    /// ready screen: how this device just got its code
    private var banner: String?
    private var lastAttempt = Date.distantPast
    /// pairing: the running session and the QR text it shows
    private var pairing: PairingSession?
    private var pairQR: String?
    /// startJoin's background check is running
    private var joinRunning = false
    /// iCloud Keychain already holds this device's code (written once per run)
    private var sharedSaved = false
    /// screenshots: fake state, nothing stored or sent
    private(set) var demo = false
    /// An automatic sync found the session expired: the menu says so until the next sign-in
    /// (kept across restarts; the system notification goes out once).
    private(set) var needsLogin: Bool {
        get { UserDefaults.standard.bool(forKey: "syncNeedsLogin") }
        set { UserDefaults.standard.set(newValue, forKey: "syncNeedsLogin") }
    }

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
        // signed in without a code: look for it again (iCloud Keychain, then pairing) when the window opens
        phase = token == nil ? .signedOut : (code == nil ? .joining : .ready)
        cloudHasData = true
    }

    /// `--sync-window <state>`: a fake state for screenshots.
    func startDemo(_ state: String) {
        demo = true
        token = state == "signin" ? nil : "demo"
        code = nil
        cloudHasData = true
        switch state {
        case "joining": phase = .joining
        case "pair":
            phase = .pairing
            pairQR = takeString(zsp_pair_new()).flatMap { takeString(zsp_pair_qr_text($0)) }
        case "pair-wait": phase = .pairing
        case "enter", "manual": phase = .enterCode
        case "new", "ready", "showcode", "showqr", "joined":
            code = takeString(zsp_sync_new_code())
            phase = .ready
            lastSync = Date()
            message = state == "ready" ? describe(1) : nil
            showCode = state == "showcode"
            showQR = state == "showqr"
            if state == "joined" { banner = "已從其他裝置取得復原碼，這台 Mac 開始同步了。" }
            if state == "new" { banner = Self.firstDeviceBanner }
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
        if !demo {
            if phase == .joining, !joinRunning { startJoin() }
            if phase == .pairing, pairing == nil { startPairing() }
        }
    }

    func windowWillClose(_ notification: Notification) {
        if phase == .signingIn { zsp_sync_cancel_sign_in() }
        stopPairing()
        // the code and its QR code don't stay on screen for the next time
        showCode = false
        showQR = false
        banner = nil
        if !demo, let window { AppWindows.closing(window) }
    }

    /// The recovery code field types plain letters even though this process is the input method.
    func windowWillReturnFieldEditor(_ sender: NSWindow, to client: Any?) -> Any? {
        fieldEditor.inputContext?.allowedInputSourceLocales = [NSAllRomanInputSourcesLocaleIdentifier]
        return fieldEditor
    }

    private static let width: CGFloat = 392

    private func label(_ text: String, size: CGFloat = 13, bold: Bool = false, secondary: Bool = false) -> NSTextField {
        let l = NSTextField(wrappingLabelWithString: text)
        l.font = bold ? .boldSystemFont(ofSize: size) : .systemFont(ofSize: size)
        if secondary { l.textColor = .secondaryLabelColor }
        l.preferredMaxLayoutWidth = Self.width
        return l
    }

    private func button(_ title: String, _ action: Selector, primary: Bool = false) -> NSButton {
        let b = NSButton(title: title, target: self, action: action)
        b.bezelStyle = .rounded
        if primary { b.keyEquivalent = "\r" }
        b.isEnabled = !busy
        return b
    }

    private func link(_ title: String, _ action: Selector) -> NSButton {
        let b = NSButton(title: title, target: self, action: action)
        b.isBordered = false
        b.attributedTitle = NSAttributedString(string: title, attributes: [
            .foregroundColor: NSColor.linkColor, .font: NSFont.systemFont(ofSize: 12)])
        return b
    }

    private func row(_ views: [NSView]) -> NSStackView {
        let s = NSStackView(views: views)
        s.orientation = .horizontal
        s.spacing = 8
        return s
    }

    private func spinner() -> NSProgressIndicator {
        let spin = NSProgressIndicator()
        spin.style = .spinning
        spin.controlSize = .small
        spin.startAnimation(nil)
        return spin
    }

    private func separator() -> NSView {
        let b = NSBox()
        b.boxType = .separator
        b.widthAnchor.constraint(equalToConstant: Self.width).isActive = true
        return b
    }

    /// `view` centered across the content width.
    private func centered(_ view: NSView) -> NSView {
        let c = NSView()
        let size = view.frame.width > 0 ? view.frame.size : view.fittingSize
        view.translatesAutoresizingMaskIntoConstraints = false
        c.addSubview(view)
        NSLayoutConstraint.activate([
            c.widthAnchor.constraint(equalToConstant: Self.width),
            view.centerXAnchor.constraint(equalTo: c.centerXAnchor),
            view.topAnchor.constraint(equalTo: c.topAnchor),
            view.bottomAnchor.constraint(equalTo: c.bottomAnchor),
            view.widthAnchor.constraint(equalToConstant: size.width),
            view.heightAnchor.constraint(equalToConstant: size.height),
        ])
        return c
    }

    private func codeLabel(_ c: String) -> NSTextField {
        let groups = c.split(separator: "-")
        let rows = stride(from: 0, to: groups.count, by: 4).map { groups[$0..<min($0 + 4, groups.count)].joined(separator: " ") }
        let l = NSTextField(labelWithString: rows.joined(separator: "\n"))
        l.font = .monospacedSystemFont(ofSize: 20, weight: .semibold)
        l.isSelectable = true
        l.alignment = .center
        l.widthAnchor.constraint(equalToConstant: Self.width).isActive = true
        return l
    }

    private func rebuild() {
        guard let window else { return }
        codeField = nil
        var views: [NSView] = []
        /// below the message, apart from everything else
        var footer: [NSView] = []
        switch phase {
        case .signedOut:
            views.append(label("同步學過的詞", size: 15, bold: true))
            views.append(label("登入後，學過的詞可以在這台 Mac 和你的其他裝置（Windows、iPhone、Android）之間同步。詞庫會先在這台 Mac 加密，伺服器只存加密過的資料，看不到你打了什麼。"))
            views.append(button("使用 Google 登入…", #selector(signIn), primary: true))
            views.append(label("會打開瀏覽器完成登入。Mac 目前只支援 Google 登入：在 iPhone 用 Apple 登入的帳號是另一個帳號，資料不相通；要一起同步，請在每台裝置都用同一個 Google 帳號。", size: 11, secondary: true))
        case .signingIn:
            views.append(label("請在瀏覽器完成 Google 登入", size: 15, bold: true))
            views.append(row([spinner(), label("等待瀏覽器回應…", secondary: true)]))
            let cancel = NSButton(title: "取消", target: self, action: #selector(cancelSignIn))
            cancel.bezelStyle = .rounded
            views.append(cancel)
        case .joining:
            views.append(label("正在設定同步", size: 15, bold: true))
            views.append(row([spinner(), label("正在尋找這個帳號的復原碼…", secondary: true)]))
        case .pairing:
            views.append(label("從其他裝置加入", size: 15, bold: true))
            views.append(label("這個帳號已經在其他裝置同步過。在已經同步的手機上打開注音雙拼 → 同步 →「掃描 QR code」，對準下面的圖。"))
            if let qr = pairQR, let v = QRView(text: qr, side: 240) {
                views.append(centered(v))
            } else {
                let box = NSView(frame: NSRect(x: 0, y: 0, width: 240, height: 240))
                let spin = spinner()
                spin.translatesAutoresizingMaskIntoConstraints = false
                box.addSubview(spin)
                NSLayoutConstraint.activate([spin.centerXAnchor.constraint(equalTo: box.centerXAnchor),
                                             spin.centerYAnchor.constraint(equalTo: box.centerYAnchor)])
                views.append(centered(box))
            }
            views.append(centered(row([spinner(), label("等待另一台裝置…", size: 12, secondary: true)])))
            views.append(label("另一台是電腦？在那台電腦的同步視窗點「查看復原碼」，再按下面的「改為手動輸入復原碼」照著輸入。", size: 11, secondary: true))
            views.append(row([button("改為手動輸入復原碼", #selector(manualEntry)), button("登出", #selector(logout))]))
        case .enterCode:
            views.append(label("輸入復原碼", size: 15, bold: true))
            views.append(label(cloudHasData
                ? "在已經同步的電腦上打開同步視窗 → 查看復原碼，把它輸入或貼到這裡（大小寫和空格都沒關係）。"
                : "輸入其他裝置的復原碼（大小寫和空格都沒關係）。"))
            let f = NSTextField(string: "")
            f.placeholderString = "XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"
            f.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
            f.widthAnchor.constraint(equalToConstant: Self.width).isActive = true
            codeField = f
            views.append(f)
            var buttons = [button("確定", #selector(enterCode), primary: true)]
            buttons.append(button("改用 QR code", #selector(usePairing)))
            if !cloudHasData { buttons.append(button("這是第一台裝置", #selector(makeNewCode))) }
            buttons.append(button("登出", #selector(logout)))
            views.append(row(buttons))
        case .ready:
            views.append(label("同步已開啟", size: 15, bold: true))
            if let banner { views.append(label(banner)) }
            let when = lastSync.map { Self.dateFormatter.string(from: $0) } ?? "還沒同步"
            views.append(label("上次同步：\(when)\n使用輸入法時會自動同步，最多每 10 分鐘一次。", size: 12, secondary: true))
            views.append(row([button("立即同步", #selector(syncNow), primary: true),
                              button("登出", #selector(logout))]))
            views.append(separator())
            views.append(label("加入新裝置", bold: true))
            views.append(label("在新裝置登入同一個 Google 帳號，打開同步：\n・手機：打開注音雙拼 → 同步 →「掃描 QR code」，掃描這裡顯示的 QR code。\n・電腦：點「改為手動輸入復原碼」，輸入下面「查看復原碼」顯示的內容。", size: 12, secondary: true))
            if showQR, let c = code, let text = takeString(zsp_code_qr_text(c)), let v = QRView(text: text, side: 220) {
                views.append(centered(v))
                let warn = label("這個 QR code 含有你的復原碼，請不要截圖或傳給別人。", size: 11)
                warn.textColor = .systemOrange
                views.append(warn)
                views.append(button("隱藏 QR code", #selector(toggleQR)))
            } else {
                views.append(button("顯示 QR code 給手機掃描", #selector(toggleQR)))
            }
            views.append(separator())
            views.append(label("復原碼", bold: true))
            views.append(label("只有在所有裝置都遺失，或要在另一台電腦手動輸入時才需要。", size: 12, secondary: true))
            if showCode, let c = code {
                views.append(codeLabel(c))
                views.append(row([button("拷貝", #selector(copyCode)), button("隱藏", #selector(toggleCode))]))
            } else {
                views.append(button("查看復原碼", #selector(toggleCode)))
            }
            footer.append(separator())
            footer.append(row([label("不再使用同步、要刪除雲端資料時：", size: 11, secondary: true), button("刪除帳號…", #selector(deleteAccount))]))
        }
        if busy, phase != .signingIn, phase != .joining { views.append(spinner()) }
        if let m = message { views.append(label(m, size: 12)) }
        views += footer

        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 20, left: 24, bottom: 20, right: 24)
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
        // keep the top edge in place when the content grows or shrinks
        let top = window.frame.maxY
        window.contentView = content
        window.setContentSize(content.fittingSize)
        if window.isVisible { window.setFrameTopLeftPoint(NSPoint(x: window.frame.minX, y: top)) }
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

    // MARK: sign-in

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
        needsLogin = false
        SyncKeychain.set("token", token)
        NSApp.activate(ignoringOtherApps: true)
        window?.makeKeyAndOrderFront(nil)
        if code != nil { // signing in again after the session expired
            update { phase = .ready }
            syncNow()
            return
        }
        switch hasData {
        case 0: startFirstDevice()
        case 1: cloudHasData = true; startJoin()
        default: update { phase = .enterCode; cloudHasData = false; message = describe(hasData) } // couldn't tell: offer both
        }
    }

    @objc private func cancelSignIn() {
        zsp_sync_cancel_sign_in()
    }

    // MARK: getting the code

    /// The account has no cloud copy yet: take a code without asking (the one in iCloud
    /// Keychain if there is one, so the iPhone needs nothing either) and start syncing.
    private func startFirstDevice() {
        let c = SharedCode.read().0 ?? takeString(zsp_sync_new_code()) ?? ""
        useCode(c, banner: Self.firstDeviceBanner)
    }

    /// New device: try the code in iCloud Keychain, else pair with another device.
    private func startJoin() {
        guard let token, !demo, !joinRunning else { return }
        joinRunning = true
        update { phase = .joining; message = nil }
        let base = Self.baseURL
        DispatchQueue.global(qos: .userInitiated).async {
            let (shared, status) = SharedCode.read()
            if status != errSecSuccess, status != errSecItemNotFound {
                NSLog("ZhuyinShuangpin: iCloud Keychain unavailable (%d)", status)
            }
            let r = shared.map { zsp_sync_run(base, token, $0) }
            DispatchQueue.main.async {
                self.joinRunning = false
                guard self.phase == .joining, self.token == token else { return }
                if let shared, let r, r >= 0 {
                    self.adopt(shared, banner: "已從 iCloud 鑰匙圈取得復原碼，這台 Mac 開始同步了。")
                    self.syncFinished(r, quiet: false)
                } else if r == ZSP_SYNC_NOT_LOGGED_IN {
                    self.syncFinished(ZSP_SYNC_NOT_LOGGED_IN, quiet: false)
                } else {
                    self.startPairing()
                }
            }
        }
    }

    private func startPairing() {
        stopPairing()
        guard let token, !demo else { return }
        phase = .pairing
        pairQR = nil
        guard window?.isVisible == true else { return } // starts when the window opens
        let p = PairingSession(base: Self.baseURL, token: token)
        p.onQR = { [weak self] qr in self?.update { self?.pairQR = qr } }
        p.onStatus = { [weak self] r in self?.update { self?.message = r == 0 ? nil : self?.describe(r) } }
        p.onCode = { [weak self] c in
            self?.pairing = nil
            self?.useCode(c, banner: "已從其他裝置取得復原碼，這台 Mac 開始同步了。")
        }
        p.onFail = { [weak self] r in
            self?.pairing = nil
            self?.syncFinished(r, quiet: false)
        }
        pairing = p
        message = nil
        rebuild()
        p.start()
    }

    private func stopPairing() {
        pairing?.stop()
        pairing = nil
    }

    @objc private func manualEntry() {
        stopPairing()
        update { phase = .enterCode; cloudHasData = true; message = nil }
    }

    @objc private func usePairing() {
        startPairing()
    }

    @objc private func makeNewCode() {
        useCode(takeString(zsp_sync_new_code()) ?? "", banner: Self.firstDeviceBanner)
    }

    @objc private func enterCode() {
        guard let text = codeField?.stringValue, let c = takeString(zsp_sync_normalize_code(text)) else {
            update { message = describe(ZSP_SYNC_BAD_CODE) }
            return
        }
        useCode(c, banner: nil)
    }

    /// Keep `c` as this device's code and show the ready screen.
    private func adopt(_ c: String, banner: String?) {
        stopPairing()
        code = c
        sharedSaved = false
        if !demo { SyncKeychain.set("code", c) }
        phase = .ready
        self.banner = banner
        message = nil
    }

    private func useCode(_ c: String, banner: String?) {
        adopt(c, banner: banner)
        rebuild()
        syncNow()
    }

    // MARK: ready screen

    @objc private func toggleCode() {
        update { showCode.toggle() }
    }

    @objc private func toggleQR() {
        update { showQR.toggle() }
    }

    @objc private func copyCode() {
        guard let code else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(code, forType: .string)
        update { message = "已拷貝復原碼。" }
    }

    // MARK: syncing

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
            DispatchQueue.main.async {
                self.busy = false
                self.syncFinished(r, quiet: quiet)
            }
        }
    }

    private func syncFinished(_ r: Int32, quiet: Bool) {
        if r >= 0 {
            lastSync = Date()
            defaults.set(lastSync, forKey: "syncLast")
            if !quiet || r & 1 != 0 { message = describe(r) }
            saveShared()
        } else {
            if r == ZSP_SYNC_NOT_LOGGED_IN { // keep the code: signing in resumes
                stopPairing()
                forgetSession()
                phase = .signedOut
                if quiet, !needsLogin { notifyLoginNeeded() }
                needsLogin = true
            }
            if r == ZSP_SYNC_WRONG_CODE {
                // the account's copy uses another code: get it from a device that has it
                code = nil
                SyncKeychain.set("code", nil)
                cloudHasData = true
                startPairing()
            }
            if !quiet || r == ZSP_SYNC_NOT_LOGGED_IN || r == ZSP_SYNC_WRONG_CODE || r == ZSP_SYNC_PAYMENT_REQUIRED {
                message = describe(r)
            }
            if quiet { NSLog("ZhuyinShuangpin: auto-sync %d", r) }
        }
        if window?.isVisible == true { rebuild() }
    }

    /// A code that just worked goes to iCloud Keychain, for the iPhone and other Macs.
    private func saveShared() {
        guard !sharedSaved, !demo, let code else { return }
        sharedSaved = true
        DispatchQueue.global(qos: .utility).async {
            let s = SharedCode.write(code)
            if s != errSecSuccess { NSLog("ZhuyinShuangpin: iCloud Keychain write %d", s) }
        }
    }

    /// Once, when an automatic sync finds the session expired (the input method has no other
    /// way to tell: the menu item says it too).
    private func notifyLoginNeeded() {
        let center = UNUserNotificationCenter.current()
        center.requestAuthorization(options: [.alert]) { granted, _ in
            guard granted else { return }
            let content = UNMutableNotificationContent()
            content.title = "注音雙拼同步已暫停"
            content.body = "登入已過期。點選單列的 ㄓ →「同步…」重新登入，學過的詞就會繼續同步。"
            center.add(UNNotificationRequest(identifier: "sync-login", content: content, trigger: nil))
        }
    }

    @objc private func logout() {
        if let token, !demo {
            let base = Self.baseURL
            DispatchQueue.global().async { _ = zsp_sync_logout(base, token) } // fine if it fails
        }
        stopPairing()
        forgetSession()
        needsLogin = false
        code = nil
        SyncKeychain.set("code", nil)
        update { phase = .signedOut; showCode = false; showQR = false; banner = nil; message = "已登出。這台 Mac 學過的詞還在。" }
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
                    self.needsLogin = false
                    self.code = nil
                    SyncKeychain.set("code", nil)
                    self.update {
                        self.phase = .signedOut
                        self.showCode = false
                        self.showQR = false
                        self.banner = nil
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
        case ZSP_SYNC_WRONG_CODE: return "雲端的資料是用另一組復原碼加密的，請從已經同步的裝置重新加入。"
        case ZSP_SYNC_BAD_CODE: return "復原碼不正確，請檢查有沒有打錯。"
        case ZSP_SYNC_NETWORK: return "連不上伺服器，請檢查網路。"
        case ZSP_SYNC_SERVER: return "同步伺服器發生錯誤，請稍後再試。"
        case ZSP_SYNC_PAYMENT_REQUIRED: return "這個帳號需要訂閱才能同步。請在 iPhone 或 Android App 裡訂閱。"
        case ZSP_SYNC_NO_CLIENT_SECRET: return "這個版本沒有設定 Google 登入（缺少桌面用戶端密鑰），請改用正式版。"
        case ZSP_SYNC_TIMED_OUT: return "登入逾時，請再試一次。"
        case ZSP_SYNC_PAIR_EXPIRED: return "QR code 已過期，請重新產生。"
        case ZSP_SYNC_OTHER_ACCOUNT: return "兩台裝置登入的不是同一個帳號。"
        case ZSP_SYNC_NOT_OUR_QR: return "這不是注音雙拼的 QR code。"
        default: return "同步沒有完成（\(r)）。"
        }
    }
}
