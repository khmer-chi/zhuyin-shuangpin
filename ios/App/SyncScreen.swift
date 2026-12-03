// 同步: sign in, set up the recovery code, and sync learned words (end-to-end encrypted, see
// crates/zsp-sync). The keyboard has no network, so syncing happens here, on the App Group
// copy of user.json.
import AuthenticationServices
import SwiftUI
import UIKit
import ZspFFI

@MainActor
final class SyncModel: ObservableObject {
    static let shared = SyncModel()
    static let baseURL = "https://sync.zhuyin.taiwan.im"

    @Published private(set) var token: String?
    @Published private(set) var code: String?
    /// a fresh code shown on the first device, saved once the user confirms
    @Published var newCode: String?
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

    private let defaults = UserDefaults.standard
    private var demo = false

    init() {
        token = Keychain.get("token")
        code = Keychain.get("code")
        lastSync = defaults.object(forKey: "syncLast") as? Date
        provider = defaults.string(forKey: "syncProvider")
        #if DEBUG
        // `-syncDemo new|ready|paywall` fakes a signed-in state for screenshots (nothing is stored)
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-syncDemo"), i + 1 < args.count { startDemo(args[i + 1]) }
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
        if kind == "new" { code = nil; newCode = Self.generateCode() }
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

    func startNewCode() { newCode = Self.generateCode() }

    func confirmNewCode() async {
        guard let c = newCode else { return }
        newCode = nil
        await useCode(c)
    }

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
        code = c
        if !demo { Keychain.set("code", c) }
        await sync()
    }

    // MARK: sync

    /// `quiet`: when the app becomes active — no message unless something came down.
    func sync(quiet: Bool = false) async {
        guard let token, let code, !busy, !demo else { return }
        busy = true
        if !quiet { message = nil }
        let base = Self.baseURL
        let r = await Task.detached { zsp_sync_run(base, token, code) }.value
        busy = false
        if r >= 0 {
            lastSync = Date()
            defaults.set(lastSync, forKey: "syncLast")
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
            self.code = nil // let them type the code this account was set up with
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
        code = nil
        newCode = nil
        Keychain.set("code", nil)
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
        code = nil
        newCode = nil
        Keychain.set("code", nil)
        message = "帳號和雲端資料已刪除。這台裝置學過的詞還在。"
    }

    private func forgetSession() {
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
        case ZSP_SYNC_WRONG_CODE: return "雲端的資料是用另一組復原碼加密的。請輸入第一次設定同步時記下的復原碼。"
        case ZSP_SYNC_BAD_CODE: return "復原碼不正確，請檢查有沒有打錯。"
        case ZSP_SYNC_NETWORK: return "連不上同步伺服器，請檢查網路。"
        case ZSP_SYNC_SERVER: return "同步伺服器發生錯誤，請稍後再試。"
        case ZSP_SYNC_PAYMENT_REQUIRED: return "同步需要訂閱同步方案。"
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

    var body: some View {
        List {
            if !model.signedIn {
                signInSection
            } else if model.needsPlan {
                PlansSection()
            } else if let c = model.newCode {
                newCodeSection(c)
            } else if !model.ready {
                chooseCodeSection
            } else {
                readySection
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

    private func newCodeSection(_ c: String) -> some View {
        Section {
            CodeBlock(code: c)
            Button(copied ? "已拷貝" : "拷貝復原碼") {
                UIPasteboard.general.string = c
                copied = true
            }
            Button("我記下了，開始同步") { Task { await model.confirmNewCode() } }.bold()
        } header: {
            Text("你的復原碼")
        } footer: {
            Text("請把復原碼抄下來或存進密碼管理工具。其他裝置要輸入同一組才能同步。弄丟復原碼，雲端的資料就救不回來（各裝置上學過的詞不受影響）。")
        }
    }

    private var chooseCodeSection: some View {
        Group {
            Section {
                Button("產生復原碼") { model.startNewCode() }
            } header: {
                Text("第一次設定同步")
            } footer: {
                Text("第一台裝置用這個。")
            }
            Section {
                TextField("XXXX-XXXX-XXXX-…", text: $typed, axis: .vertical)
                    .font(.system(.body, design: .monospaced))
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                Button("確定") { Task { if await model.enterCode(typed) { typed = "" } } }
                    .disabled(typed.trimmingCharacters(in: .whitespaces).isEmpty)
            } header: {
                Text("已經在別台裝置設定過")
            } footer: {
                Text("輸入當初記下的復原碼。大小寫和空格都沒關係。")
            }
        }
    }

    private var readySection: some View {
        Section {
            Button("立即同步") { Task { await model.sync() } }.bold()
            LabeledContent("上次同步") {
                if let d = model.lastSync { Text(d, format: .dateTime.month().day().hour().minute()) }
                else { Text("還沒同步") }
            }
            DisclosureGroup("復原碼", isExpanded: $showCode) {
                if let c = model.code {
                    CodeBlock(code: c)
                    Button(copied ? "已拷貝" : "拷貝復原碼") {
                        UIPasteboard.general.string = c
                        copied = true
                    }
                }
            }
        } header: {
            Text("同步")
        } footer: {
            Text("打開 App 時也會自動同步。在其他裝置登入同一個帳號、輸入同一組復原碼即可。")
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
