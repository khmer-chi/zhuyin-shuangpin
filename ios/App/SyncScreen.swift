// 同步: sign in, set up the recovery code, and sync learned words (end-to-end encrypted, see
// crates/zsp-sync). The keyboard has no network, so syncing happens here, on the App Group
// copy of user.json.
//
// Nobody has to type the recovery code: the account's first device makes one quietly; a new
// device gets it from iCloud Keychain, or by QR code (scanning a computer's code QR, or
// showing its own pairing QR for a device that already syncs; see crates/zsp-sync/src/pair.rs).
import AuthenticationServices
import SwiftUI
import UIKit
import ZspFFI

@MainActor
final class SyncModel: ObservableObject {
    static let shared = SyncModel()
    static let baseURL: String = {
        #if DEBUG
        // `-syncURL http://localhost:8788` for a local test server
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-syncURL"), i + 1 < args.count { return args[i + 1] }
        #endif
        return "https://sync.zhuyin.taiwan.im"
    }()

    @Published private(set) var token: String?
    @Published private(set) var code: String?
    /// signed in without a code: what setting up found
    @Published private(set) var setup: Setup = .checking
    /// the pairing QR code this new device shows, once its slot is open on the server
    @Published private(set) var pairQR: String?
    /// why the pairing QR code isn't working right now (e.g. offline)
    @Published private(set) var pairProblem: String?
    /// the outcome of a scan, shown as an alert
    @Published var notice: Notice?
    @Published private(set) var busy = false
    @Published private(set) var message: String?
    @Published private(set) var lastSync: Date?
    @Published private(set) var provider: String?
    /// the account's sync plan (GET /v1/me); nil until asked
    @Published private(set) var plan: Plan?

    /// `GET /v1/me` (see sync/src/purchase.ts)
    struct Plan: Decodable, Equatable {
        var subscribed: Bool
        /// ms since the epoch
        var expires: Double?
        var platform: String?
        var product_id: String?
        /// the server needs a subscription for syncing
        var required: Bool
    }

    enum Setup: Equatable {
        case checking
        /// the account already has cloud data: join from another device
        case join
        case failed(String)
    }

    struct Notice: Identifiable {
        let id = UUID()
        let title: String
        let message: String
    }

    private let defaults = UserDefaults.standard
    private var demo = false
    private var settingUp = false
    private var pairTask: Task<Void, Never>?

    init() {
        token = Keychain.get("token")
        code = Keychain.get("code")
        // codes set up before iCloud Keychain sharing: share them with the user's other devices
        if let code, SharedCodeKeychain.get() == nil { SharedCodeKeychain.set(code) }
        lastSync = defaults.object(forKey: "syncLast") as? Date
        provider = defaults.string(forKey: "syncProvider")
        #if DEBUG
        // `-syncDemo join|ready|paywall` fakes a signed-in state for screenshots (nothing is stored)
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-syncDemo"), i + 1 < args.count { startDemo(args[i + 1]) }
        // `-syncToken …` (with `-syncURL …`): a session from a local server's dev login
        if let i = args.firstIndex(of: "-syncToken"), i + 1 < args.count { token = args[i + 1]; provider = "apple" }
        #endif
    }

    #if DEBUG
    func startDemo(_ kind: String) {
        demo = true
        token = "demo"
        provider = "apple"
        message = nil
        plan = Plan(subscribed: kind != "paywall", expires: Date().addingTimeInterval(300 * 86400).timeIntervalSince1970 * 1000,
                    platform: kind != "paywall" ? "apple" : nil, product_id: Store.productIDs[0], required: true)
        if kind == "join" { code = nil }
        else { code = Self.generateCode(); lastSync = Date(); if kind != "paywall" { message = "已同步：下載了新的詞" } }
    }
    #endif

    /// `-syncDemo …` (DEBUG screenshots): nothing goes to the server
    var isDemo: Bool { demo }
    var signedIn: Bool { token != nil }
    var ready: Bool { token != nil && code != nil }
    /// signed in, and the server needs a plan this account doesn't have: show the plans
    var needsPlan: Bool { signedIn && plan.map { $0.required && !$0.subscribed } == true }

    // MARK: plan

    /// Ask the server for the account's plan (quietly: a failure keeps what we had).
    func refreshPlan() async {
        guard let token, !demo else { return }
        let base = Self.baseURL
        let (json, status): (String?, Int32) = await Task.detached {
            var s: Int32 = 0
            let j = ZspEngine.take(zsp_sync_me(base, token, &s))
            return (j, s)
        }.value
        if let json, let p = try? JSONDecoder().decode(Plan.self, from: Data(json.utf8)) { plan = p }
        else if status == ZSP_SYNC_NOT_LOGGED_IN { forgetSession() }
    }

    /// Send a StoreKit 2 transaction to the server. True once the server has verified it.
    func report(signedTransaction jws: String) async -> Bool {
        guard let token else { return false }
        if demo {
            plan?.subscribed = true
            plan?.platform = "apple"
            return true
        }
        let base = Self.baseURL
        let (json, status): (String?, Int32) = await Task.detached {
            var s: Int32 = 0
            let j = ZspEngine.take(zsp_sync_report_apple(base, token, jws, &s))
            return (j, s)
        }.value
        guard let json, let p = try? JSONDecoder().decode(Plan.self, from: Data(json.utf8)) else {
            if status == ZSP_SYNC_NOT_LOGGED_IN { forgetSession() }
            message = status == ZSP_SYNC_SERVER ? "伺服器無法確認這筆購買，請稍後再按「恢復購買」。" : Self.describe(status)
            return false
        }
        let was = plan?.subscribed == true
        plan = p
        if p.subscribed && !was {
            message = "已開通同步方案。"
            if code != nil { await sync() }
        }
        return true
    }

    // MARK: sign-in

    func signIn(provider: String, idToken: String) async {
        busy = true
        message = nil
        let base = Self.baseURL
        let (t, status): (String?, Int32) = await Task.detached {
            var s: Int32 = 0
            let t = ZspEngine.take(zsp_sync_login(base, provider, idToken, &s))
            return (t, s)
        }.value
        busy = false
        guard let t else { message = Self.describe(status); return }
        token = t
        self.provider = provider
        Keychain.set("token", t)
        defaults.set(provider, forKey: "syncProvider")
        await refreshPlan()
        await Store.shared.reportPending() // bought before signing in, or on a lapsed session
        if code != nil { await sync() } // e.g. signing in again after the session expired
        // without a code, SyncView's task runs setUp()
    }

    func signInWithGoogle() async {
        do {
            let idToken = try await GoogleOAuth.signIn()
            await signIn(provider: "google", idToken: idToken)
        } catch GoogleOAuth.Failure.cancelled {
        } catch {
            message = "Google 登入沒有完成，請再試一次。"
        }
    }

    func handleApple(_ result: Result<ASAuthorization, Error>) async {
        switch result {
        case .success(let auth):
            guard let cred = auth.credential as? ASAuthorizationAppleIDCredential,
                  let data = cred.identityToken, let idToken = String(data: data, encoding: .utf8) else {
                message = "Apple 登入沒有完成，請再試一次。"
                return
            }
            await signIn(provider: "apple", idToken: idToken)
        case .failure(let e):
            if (e as? ASAuthorizationError)?.code != .canceled { message = "Apple 登入沒有完成，請再試一次。" }
        }
    }

    // MARK: recovery code

    nonisolated static func generateCode() -> String { ZspEngine.take(zsp_sync_new_code()) ?? "" }

    nonisolated static func normalize(_ text: String) -> String? { ZspEngine.take(zsp_sync_normalize_code(text)) }

    /// "XXXX-XXXX-…" as rows of `perRow` groups, for display.
    nonisolated static func rows(of code: String, perRow: Int = 4) -> [String] {
        let groups = code.split(separator: "-").map(String.init)
        return stride(from: 0, to: groups.count, by: perRow).map {
            groups[$0..<min($0 + perRow, groups.count)].joined(separator: " ")
        }
    }

    /// Signed in without a code: use the one in iCloud Keychain if it fits this account; else
    /// on the account's first device make one quietly; else show how to join (`setup`).
    func setUp() async {
        guard let token, code == nil, !settingUp else { return }
        settingUp = true
        defer { settingUp = false }
        if demo { setup = .join; startPairing(); return }
        setup = .checking
        if let shared = SharedCodeKeychain.get(), let c = Self.normalize(shared) {
            busy = true
            let r = await run(c)
            busy = false
            if r >= 0 || r == ZSP_SYNC_PAYMENT_REQUIRED {
                keep(c)
                await handle(r, quiet: false)
                return
            }
            if r == ZSP_SYNC_NOT_LOGGED_IN { await handle(r, quiet: false); return }
            // ZSP_SYNC_WRONG_CODE: another account's code, ignore it. Offline: has_data says so too.
        }
        let base = Self.baseURL
        let h = await Task.detached { zsp_sync_has_data(base, token) }.value
        guard self.token == token, code == nil else { return }
        switch h {
        case 0: await useCode(Self.generateCode()) // the account's first device: nothing to write down now
        case 1: setup = .join; startPairing()
        case ZSP_SYNC_NOT_LOGGED_IN, ZSP_SYNC_PAYMENT_REQUIRED: await handle(h, quiet: false)
        default: setup = .failed(Self.describe(h))
        }
    }

    /// New device: show a pairing QR code and wait for a device with the code to answer it.
    func startPairing() {
        guard pairTask == nil, code == nil, setup == .join else { return }
        pairTask = Task { await pairLoop() }
    }

    func stopPairing() {
        pairTask?.cancel()
        pairTask = nil
        pairQR = nil
        pairProblem = nil
    }

    private func pairLoop() async {
        var state: String?
        while !Task.isCancelled, code == nil, let token {
            guard let s = state ?? ZspEngine.take(zsp_pair_new()) else { return }
            if state == nil {
                state = s
                pairQR = nil
            }
            if demo {
                if pairQR == nil { pairQR = ZspEngine.take(zsp_pair_qr_text(s)) }
                try? await Task.sleep(nanoseconds: 60_000_000_000)
                continue
            }
            let base = Self.baseURL
            if pairQR == nil { // open the slot before showing the QR code
                let r = await Task.detached { zsp_sync_pair_open(base, token, s) }.value
                if Task.isCancelled { return }
                if r == ZSP_SYNC_NOT_LOGGED_IN { await handle(r, quiet: false); return }
                if r < 0 {
                    pairProblem = Self.describe(r)
                    try? await Task.sleep(nanoseconds: 5_000_000_000)
                    continue
                }
                pairQR = ZspEngine.take(zsp_pair_qr_text(s))
                pairProblem = nil
            }
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            if Task.isCancelled { return }
            let (got, status): (String?, Int32) = await Task.detached {
                var st: Int32 = 0
                let c = ZspEngine.take(zsp_sync_pair_poll(base, token, s, &st))
                return (c, st)
            }.value
            if Task.isCancelled || code != nil { return }
            if let got {
                await useCode(got) // stops pairing
                return
            }
            switch status {
            case ZSP_SYNC_PAIR_EXPIRED: state = nil // quietly start over with a new QR code
            case ZSP_SYNC_NOT_LOGGED_IN: await handle(status, quiet: false); return
            case 0: pairProblem = nil
            default: pairProblem = Self.describe(status)
            }
        }
    }

    /// A QR code from the scanner: another device's pairing request (send it our code), or a
    /// recovery code shown by a computer (use it, if this device has none yet).
    func handleScan(_ text: String) async {
        switch zsp_qr_kind(text) {
        case 1:
            guard let code else {
                notice = Notice(title: "這台還沒設定同步",
                                message: "這是另一台新裝置的 QR code。請用已經在同步的裝置來掃。")
                return
            }
            guard let token else { return }
            if demo { notice = Self.sent; return }
            busy = true
            let base = Self.baseURL
            let r = await Task.detached { zsp_sync_pair_send(base, token, text, code) }.value
            busy = false
            switch r {
            case 0: notice = Self.sent
            case ZSP_SYNC_PAIR_EXPIRED:
                notice = Notice(title: "QR code 已失效", message: "新裝置上的 QR code 已經過期或用過了。請再掃一次它現在顯示的 QR code。")
            case ZSP_SYNC_OTHER_ACCOUNT:
                notice = Notice(title: "帳號不同", message: "兩台裝置登入的是不同帳號。請在新裝置登入和這台相同的帳號。")
            case ZSP_SYNC_NOT_OUR_QR: notice = Self.notOurs
            default:
                if r == ZSP_SYNC_NOT_LOGGED_IN { forgetSession() }
                notice = Notice(title: "沒有傳送成功", message: Self.describe(r))
            }
        case 2:
            guard let c = ZspEngine.take(zsp_qr_code(text)) else { notice = Self.notOurs; return }
            if code == c {
                notice = Notice(title: "已經設定好了", message: "這台裝置已經在用這組復原碼同步。")
            } else if code != nil {
                notice = Notice(title: "這台已經在同步",
                                message: "這個 QR code 是給新裝置掃的。要加入新裝置，請用這台掃新裝置上顯示的 QR code。")
            } else {
                await useCode(c)
            }
        default:
            notice = Self.notOurs
        }
    }

    private static let sent = Notice(title: "已傳送", message: "新裝置會自動完成設定。")
    private static let notOurs = Notice(title: "不是同步用的 QR code",
                                        message: "請掃注音雙拼「同步」畫面上的 QR code。")

    /// Returns false if the text isn't a valid code.
    @discardableResult
    func enterCode(_ text: String) async -> Bool {
        guard let c = Self.normalize(text) else {
            message = Self.describe(ZSP_SYNC_BAD_CODE)
            return false
        }
        await useCode(c)
        return true
    }

    private func useCode(_ c: String) async {
        keep(c)
        await sync()
    }

    private func keep(_ c: String) {
        stopPairing()
        code = c
        if !demo { Keychain.set("code", c) }
    }

    // MARK: sync

    /// `quiet`: when the app becomes active — no message unless something came down.
    func sync(quiet: Bool = false) async {
        guard token != nil, let code, !busy, !demo else { return }
        busy = true
        if !quiet { message = nil }
        let r = await run(code)
        busy = false
        await handle(r, quiet: quiet)
    }

    /// `zsp_sync_run` off the main thread.
    private func run(_ code: String) async -> Int32 {
        guard let token else { return ZSP_SYNC_NOT_LOGGED_IN }
        let base = Self.baseURL
        return await Task.detached { zsp_sync_run(base, token, code) }.value
    }

    private func handle(_ r: Int32, quiet: Bool) async {
        if r >= 0 {
            lastSync = Date()
            defaults.set(lastSync, forKey: "syncLast")
            if let code, !demo { SharedCodeKeychain.set(code) } // it works: share it with the user's other devices
            if !quiet || r & 1 != 0 { message = Self.describe(r) }
            return
        }
        if r == ZSP_SYNC_NOT_LOGGED_IN { forgetSession() } // keep the code: logging in again resumes
        if r == ZSP_SYNC_PAYMENT_REQUIRED {
            await refreshPlan()
            if plan?.required != true { plan = Plan(subscribed: false, expires: plan?.expires, platform: plan?.platform, product_id: plan?.product_id, required: true) }
            return // the plans show instead; no message needed
        }
        if r == ZSP_SYNC_WRONG_CODE {
            self.code = nil // join again: iCloud Keychain, QR code, or typing the right code
            setup = .checking
            Keychain.set("code", nil)
        }
        if !quiet || r == ZSP_SYNC_NOT_LOGGED_IN || r == ZSP_SYNC_WRONG_CODE { message = Self.describe(r) }
    }

    func logout() async {
        if let token, !demo {
            let base = Self.baseURL
            _ = await Task.detached { zsp_sync_logout(base, token) }.value // fine if it fails
        }
        forgetSession()
        forgetCode()
        message = "已登出。這台裝置學過的詞還在。"
    }

    func deleteAccount() async {
        guard let token else { return }
        busy = true
        let base = Self.baseURL
        let r = demo ? 0 : await Task.detached { zsp_sync_delete_account(base, token) }.value
        busy = false
        guard r == 0 || r == ZSP_SYNC_NOT_LOGGED_IN else { message = Self.describe(r); return }
        forgetSession()
        forgetCode()
        message = "帳號和雲端資料已刪除。這台裝置學過的詞還在。"
    }

    /// This device only: the iCloud Keychain copy stays for the user's other devices.
    private func forgetCode() {
        code = nil
        setup = .checking
        Keychain.set("code", nil)
    }

    private func forgetSession() {
        stopPairing()
        token = nil
        provider = nil
        lastSync = nil
        plan = nil
        Keychain.set("token", nil)
        defaults.removeObject(forKey: "syncProvider")
        defaults.removeObject(forKey: "syncLast")
    }

    nonisolated static func describe(_ r: Int32) -> String {
        switch r {
        case 0: return "已同步，沒有新的詞。"
        case 1: return "已同步：下載了新的詞。"
        case 2: return "已同步：上傳了這台裝置的新詞。"
        case 3: return "已同步：下載也上傳了新的詞。"
        case ZSP_SYNC_NOT_LOGGED_IN: return "登入已過期，請重新登入。"
        case ZSP_SYNC_WRONG_CODE: return "雲端的資料是用另一組復原碼加密的。請從已同步的裝置加入，或輸入正確的復原碼。"
        case ZSP_SYNC_BAD_CODE: return "復原碼不正確，請檢查有沒有打錯。"
        case ZSP_SYNC_NETWORK: return "連不上同步伺服器，請檢查網路。"
        case ZSP_SYNC_SERVER: return "同步伺服器發生錯誤，請稍後再試。"
        case ZSP_SYNC_PAYMENT_REQUIRED: return "同步需要訂閱同步方案。"
        case ZSP_SYNC_PAIR_EXPIRED: return "QR code 已過期，請再掃一次。"
        case ZSP_SYNC_OTHER_ACCOUNT: return "兩台裝置登入的是不同帳號。"
        case ZSP_SYNC_NOT_OUR_QR: return "這不是同步用的 QR code。"
        default: return "同步沒有完成（\(r)）。"
        }
    }
}

struct SyncView: View {
    @ObservedObject var model = SyncModel.shared
    @State private var typed = ""
    @State private var confirmDelete = false
    @State private var showCode = false
    @State private var copied = false
    @State private var manual = false
    @State private var scanning = false

    #if DEBUG
    private static var debugScanned = false
    #endif

    /// signed in, no plan needed, no code yet: set up (iCloud Keychain, first device, or join)
    private var needsSetup: Bool { model.signedIn && !model.needsPlan && model.code == nil }

    var body: some View {
        List {
            if !model.signedIn {
                signInSection
            } else if model.needsPlan {
                PlansSection()
            } else if !model.ready {
                switch model.setup {
                case .checking: checkingSection
                case .join: joinSections
                case .failed(let m): failedSection(m)
                }
            } else {
                readySection
                codeSection
            }
            if let m = model.message {
                Section { Text(m).font(.callout) }
            }
            Section {
                Text("鍵盤要開「完整取用」，它學的詞才會一起同步；沒開的話，鍵盤學的詞只留在鍵盤裡。在 App 裡試打學到的詞都會同步。")
            } header: {
                Text("說明")
            } footer: {
                Text("同步前，詞庫會先在手機上用復原碼加密，伺服器只存加密過的資料，看不到你打了什麼。")
            }
            if model.signedIn { accountSection }
        }
        .navigationTitle("同步")
        .disabled(model.busy)
        .overlay { if model.busy { ProgressView() } }
        .task { await model.refreshPlan() }
        .task(id: needsSetup) { if needsSetup { await model.setUp() } }
        .onAppear {
            model.startPairing()
            #if DEBUG
            // `-syncScan open` opens the scanner; `-syncScan <text>` acts as if <text> was scanned
            let args = ProcessInfo.processInfo.arguments
            if !Self.debugScanned, let i = args.firstIndex(of: "-syncScan"), i + 1 < args.count {
                Self.debugScanned = true
                if args[i + 1] == "open" { scanning = true }
                else { let t = args[i + 1]; Task { await model.handleScan(t) } }
            }
            #endif
        }
        .onDisappear { model.stopPairing() }
        .sheet(isPresented: $scanning) {
            QRScanSheet(title: model.ready ? "加入新裝置" : "掃描 QR code",
                        hint: model.ready
                            ? "掃新裝置「同步」畫面上的 QR code。"
                            : "掃電腦「同步」畫面上的 QR code，或已同步的裝置顯示的 QR code。") { text in
                Task { await model.handleScan(text) }
            }
        }
        .alert(item: $model.notice) { n in
            Alert(title: Text(n.title), message: Text(n.message), dismissButton: .default(Text("好")))
        }
        .confirmationDialog("刪除帳號？", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("刪除帳號和雲端資料", role: .destructive) { Task { await model.deleteAccount() } }
        } message: {
            Text("雲端的詞庫會一併刪除，無法復原。這台裝置學過的詞不受影響。"
                + (model.plan?.subscribed == true ? "\n\n訂閱不會因此取消，請到「設定」→ Apple 帳號 →「訂閱項目」取消。" : ""))
        }
    }

    private var signInSection: some View {
        Section {
            SignInWithAppleButton(.signIn, onRequest: { $0.requestedScopes = [] }) { result in
                Task { await model.handleApple(result) }
            }
            .frame(height: 46)
            .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 4, trailing: 16))
            Button {
                Task { await model.signInWithGoogle() }
            } label: {
                Text("使用 Google 登入").font(.body.weight(.medium)).frame(maxWidth: .infinity, minHeight: 46)
                    .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.secondary.opacity(0.5)))
            }
            .buttonStyle(.plain)
            .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 8, trailing: 16))
        } header: {
            Text("登入")
        } footer: {
            Text("登入後，學過的詞可以在 iPhone、iPad、Mac 之間同步。帳號只用來辨認是你，不會取得姓名或電子郵件。")
        }
    }

    private var checkingSection: some View {
        Section {
            HStack(spacing: 10) {
                ProgressView()
                Text("正在設定同步…").foregroundStyle(.secondary)
            }
        }
    }

    private func failedSection(_ m: String) -> some View {
        Section {
            Text(m)
            Button("再試一次") { Task { await model.setUp() } }
        }
    }

    @ViewBuilder private var joinSections: some View {
        Section {
            Button { scanning = true } label: {
                Label("掃描 QR code", systemImage: "qrcode.viewfinder")
                    .font(.headline)
                    .frame(maxWidth: .infinity, minHeight: 44)
            }
            .buttonStyle(.borderedProminent)
            .listRowInsets(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
        } header: {
            Text("從其他裝置加入")
        } footer: {
            Text("這個帳號已經在其他裝置同步過。在電腦上打開「同步」，掃它顯示的 QR code 就好。")
        }
        Section {
            VStack(spacing: 10) {
                if let qr = model.pairQR {
                    QRCodeImage(text: qr).frame(maxWidth: 220)
                } else {
                    ProgressView().frame(width: 220, height: 220)
                }
                if let p = model.pairProblem {
                    Text(p).font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 8)
        } footer: {
            Text("或用另一台已同步的手機掃這個 QR code（在它的「同步」→「加入新裝置」）。這台會自動完成設定。")
        }
        Section {
            if manual {
                TextField("XXXX-XXXX-XXXX-…", text: $typed, axis: .vertical)
                    .font(.system(.body, design: .monospaced))
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                Button("確定") { Task { if await model.enterCode(typed) { typed = "" } } }
                    .disabled(typed.trimmingCharacters(in: .whitespaces).isEmpty)
            } else {
                Button("改為手動輸入復原碼") { manual = true }
            }
        } footer: {
            if manual { Text("輸入其他裝置「同步」畫面裡的復原碼。大小寫和空格都沒關係。") }
        }
    }

    private var readySection: some View {
        Section {
            Button("立即同步") { Task { await model.sync() } }.bold()
            LabeledContent("上次同步") {
                if let d = model.lastSync { Text(d, format: .dateTime.month().day().hour().minute()) }
                else { Text("還沒同步") }
            }
            Button { scanning = true } label: {
                Label("加入新裝置", systemImage: "qrcode.viewfinder")
            }
        } header: {
            Text("同步")
        } footer: {
            Text("打開 App 時也會自動同步。新裝置登入同一個帳號後，按「加入新裝置」掃它顯示的 QR code。")
        }
    }

    private var codeSection: some View {
        Section {
            DisclosureGroup("查看復原碼", isExpanded: $showCode) {
                if let c = model.code {
                    CodeBlock(code: c)
                    Button(copied ? "已拷貝" : "拷貝復原碼") {
                        UIPasteboard.general.string = c
                        copied = true
                    }
                }
            }
        } header: {
            Text("復原碼")
        } footer: {
            Text("只有所有裝置都遺失，或要手動輸入時才需要。")
        }
    }

    private var accountSection: some View {
        Section {
            if let p = model.provider {
                LabeledContent("登入方式", value: p == "google" ? "Google" : "Apple")
            }
            if !model.needsPlan, let plan = model.plan {
                NavigationLink {
                    List { PlansSection() }.navigationTitle("同步方案")
                } label: {
                    LabeledContent("同步方案", value: plan.subscribed
                        ? (plan.product_id == Store.productIDs[1] ? "月繳" : "年繳")
                        : "測試期間免費")
                }
            }
            Button("登出") { Task { await model.logout() } }
            Button("刪除帳號", role: .destructive) { confirmDelete = true }
        } header: {
            Text("帳號")
        } footer: {
            Text("登出或刪除帳號都不會刪掉這台裝置學過的詞。")
        }
    }
}

/// The recovery code in big monospaced groups, two rows of four.
private struct CodeBlock: View {
    let code: String
    var body: some View {
        VStack(spacing: 6) {
            ForEach(SyncModel.rows(of: code), id: \.self) { row in
                Text(row).font(.system(.title3, design: .monospaced).weight(.semibold))
            }
        }
        .minimumScaleFactor(0.6)
        .lineLimit(1)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 10)
        .textSelection(.enabled)
    }
}
