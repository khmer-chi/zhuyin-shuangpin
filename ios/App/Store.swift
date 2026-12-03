// 同步方案: the sync subscription, bought with StoreKit 2. Typing is free; syncing learned words
// between devices is the paid part. Prices, trials and periods come from App Store Connect
// (ios/StoreKit/Products.storekit has test values for the simulator). Every purchase is sent
// to the sync server, which checks Apple's signature and keeps the plan per account; the
// transaction is finished only after the server has it.
import StoreKit
import SwiftUI

@MainActor
final class Store: ObservableObject {
    static let shared = Store()
    /// yearly first: the main plan
    static let productIDs = ["im.taiwan.zhuyin.sync.yearly", "im.taiwan.zhuyin.sync.monthly"]
    static let privacyURL = URL(string: "https://zhuyin.taiwan.im/privacy")!
    static let termsURL = URL(string: "https://www.apple.com/legal/internet-services/itunes/dev/stdeula/")!

    /// One row on the paywall: what the App Store says about a product, as text.
    struct Plan: Identifiable, Equatable {
        let id: String
        let name: String
        /// localized, from the store ("NT$590")
        let price: String
        /// "年", "月"
        let per: String
        /// the intro offer this Apple ID can still get ("免費試用 2 週"), if any
        let offer: String?
        var yearly: Bool { id == Store.productIDs[0] }
    }

    @Published private(set) var products: [Product] = []
    @Published private(set) var plans: [Plan] = []
    @Published private(set) var loading = false
    @Published private(set) var purchasing = false
    @Published var message: String?

    private var updates: Task<Void, Never>?

    /// At app start: renewals, purchases made on another device, Ask to Buy approvals, refunds.
    func start() {
        guard updates == nil else { return }
        updates = Task { [weak self] in
            for await result in StoreKit.Transaction.unfinished { await self?.handle(result) }
            for await result in StoreKit.Transaction.updates { await self?.handle(result) }
        }
    }

    func load() async {
        guard plans.isEmpty, !loading else { return }
        loading = true
        defer { loading = false }
        do {
            let found = try await Product.products(for: Self.productIDs)
            products = Self.productIDs.compactMap { id in found.first { $0.id == id } }
            var rows: [Plan] = []
            for p in products {
                var offer: String?
                if let sub = p.subscription, let intro = sub.introductoryOffer, await sub.isEligibleForIntroOffer {
                    offer = Self.offerText(intro)
                }
                rows.append(Plan(id: p.id, name: p.displayName, price: p.displayPrice,
                                 per: p.subscription.map { Self.perText($0.subscriptionPeriod) } ?? "", offer: offer))
            }
            plans = rows
        } catch {
            message = "無法連上 App Store，請檢查網路後再試。"
        }
        #if DEBUG
        if plans.isEmpty && SyncModel.shared.isDemo { plans = Self.demoPlans } // screenshots without StoreKit
        #endif
        if plans.isEmpty && message == nil { message = "目前無法取得訂閱方案，請稍後再試。" }
    }

    #if DEBUG
    /// `-syncDemo paywall` when StoreKit has no products (e.g. launched outside Xcode): the
    /// test values of Products.storekit, so the layout can be shown.
    static let demoPlans = [
        Plan(id: productIDs[0], name: "同步方案（年繳）", price: "NT$590", per: "年", offer: "免費試用 2 週"),
        Plan(id: productIDs[1], name: "同步方案（月繳）", price: "NT$60", per: "月", offer: "免費試用 1 週"),
    ]
    #endif

    func purchase(_ plan: Plan) async {
        guard let product = products.first(where: { $0.id == plan.id }) else {
            #if DEBUG
            if SyncModel.shared.isDemo { _ = await SyncModel.shared.report(signedTransaction: "demo") }
            #endif
            return
        }
        await purchase(product)
    }

    func purchase(_ product: Product) async {
        guard !purchasing else { return }
        purchasing = true
        message = nil
        defer { purchasing = false }
        do {
            switch try await product.purchase() {
            case .success(let result):
                if await handle(result) == false, message == nil {
                    message = "已付款，但伺服器暫時無法確認。稍後打開 App 會自動再試，或按「恢復購買」。"
                }
            case .pending:
                message = "購買等待核准中（例如「詢問後購買」）。核准後會自動開通。"
            case .userCancelled:
                break
            @unknown default:
                break
            }
        } catch {
            message = "購買沒有完成：\(error.localizedDescription)"
        }
    }

    /// 恢復購買: ask the App Store for this Apple ID's subscriptions and send them to the server.
    func restore() async {
        guard !purchasing else { return }
        purchasing = true
        message = nil
        defer { purchasing = false }
        do {
            try await AppStore.sync()
        } catch StoreKitError.userCancelled {
            return
        } catch {
            message = "無法連上 App Store：\(error.localizedDescription)"
            return
        }
        var found = false
        for await result in StoreKit.Transaction.currentEntitlements {
            guard case .verified(let t) = result, Self.productIDs.contains(t.productID) else { continue }
            found = true
            await handle(result)
        }
        if !found { message = "這個 Apple ID 沒有有效的同步方案訂閱。" }
        else if SyncModel.shared.plan?.subscribed == true { message = "已恢復購買。" }
    }

    /// Transactions left unfinished (e.g. bought while the session had lapsed): report them now.
    func reportPending() async {
        for await result in StoreKit.Transaction.unfinished { await handle(result) }
    }

    /// Send a transaction to the server; finish it once the server has it. Returns whether the
    /// server took it (nil: not ours or not signed in yet, left for later).
    @discardableResult
    func handle(_ result: VerificationResult<StoreKit.Transaction>) async -> Bool? {
        guard case .verified(let t) = result else { return false } // StoreKit couldn't verify it: neither will the server
        guard Self.productIDs.contains(t.productID) else { return nil }
        guard SyncModel.shared.signedIn else { return nil } // reported after signing in (恢復購買 / next launch)
        let ok = await SyncModel.shared.report(signedTransaction: result.jwsRepresentation)
        if ok { await t.finish() }
        return ok
    }

    // MARK: text for the plan rows

    nonisolated static func periodText(_ p: Product.SubscriptionPeriod) -> String {
        let unit: String
        switch p.unit {
        case .day: unit = "天"
        case .week: unit = "週"
        case .month: unit = "個月"
        case .year: unit = "年"
        @unknown default: unit = ""
        }
        return "\(p.value) \(unit)"
    }

    /// after a price: "年", "月", "3 個月"
    nonisolated static func perText(_ p: Product.SubscriptionPeriod) -> String {
        if p.value == 1 {
            switch p.unit {
            case .day: return "天"
            case .week: return "週"
            case .month: return "月"
            case .year: return "年"
            @unknown default: break
            }
        }
        return periodText(p)
    }

    nonisolated static func offerText(_ o: Product.SubscriptionOffer) -> String {
        switch o.paymentMode {
        case .freeTrial: return "免費試用 \(periodText(o.period))"
        case .payAsYouGo: return "前 \(o.periodCount) 期每期 \(o.displayPrice)"
        case .payUpFront: return "前 \(periodText(o.period)) \(o.displayPrice)"
        default: return ""
        }
    }
}

/// The plans, 購買 / 恢復購買, and the legal links (App Store guideline 3.1.2).
struct PlansSection: View {
    @ObservedObject var store = Store.shared
    @ObservedObject var model = SyncModel.shared
    @State private var manage = false

    var body: some View {
        Group {
            if model.plan?.subscribed == true {
                subscribedSection
            } else {
                Section {
                    if store.plans.isEmpty {
                        if store.loading { ProgressView().frame(maxWidth: .infinity) }
                        else { Button("重新載入方案") { Task { await store.load() } } }
                    }
                    ForEach(store.plans) { p in planRow(p) }
                } header: {
                    Text("同步方案")
                } footer: {
                    Text("打字永遠免費；在多台裝置間同步學過的詞需要訂閱。訂閱會自動續訂，可隨時在「設定」→ Apple 帳號 →「訂閱項目」取消，取消後用到期間結束。試用期結束前沒有取消，會開始收費。")
                }
                Section {
                    Button("恢復購買") { Task { await store.restore() } }
                    if let m = store.message { Text(m).font(.callout) }
                }
            }
            Section {
                Link("隱私權政策", destination: Store.privacyURL)
                Link("使用條款（EULA）", destination: Store.termsURL)
            }
        }
        .task { await store.load() }
        .disabled(store.purchasing)
        .manageSubscriptionsSheet(isPresented: $manage)
    }

    private func planRow(_ p: Store.Plan) -> some View {
        Button {
            Task { await store.purchase(p) }
        } label: {
            HStack(alignment: .center, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(p.yearly ? "年繳" : "月繳").font(.headline)
                        if p.yearly {
                            Text("推薦").font(.caption2.bold()).foregroundStyle(.white)
                                .padding(.horizontal, 6).padding(.vertical, 2)
                                .background(Capsule().fill(.tint))
                        }
                    }
                    Text("\(p.price)／\(p.per)").font(.subheadline).foregroundStyle(.secondary)
                    if let offer = p.offer {
                        Text(offer).font(.footnote.weight(.medium)).foregroundStyle(.tint)
                    }
                }
                Spacer()
                Text("購買").font(.body.weight(.semibold)).foregroundStyle(.white)
                    .padding(.horizontal, 16).padding(.vertical, 7)
                    .background(Capsule().fill(.tint))
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("購買\(p.name)，\(p.price)／\(p.per)")
    }

    private var subscribedSection: some View {
        Section {
            LabeledContent("方案", value: model.plan?.product_id == Store.productIDs[1] ? "月繳" : "年繳")
            if let e = model.plan?.expires {
                LabeledContent("目前期間到") {
                    Text(Date(timeIntervalSince1970: e / 1000), format: .dateTime.year().month().day())
                }
            }
            if model.plan?.platform == "apple" {
                Button("管理訂閱") { manage = true }
            } else if let p = model.plan?.platform {
                Text(p == "google" ? "這個訂閱是在 Google Play 購買的，請在 Android 裝置上管理。" : "測試用訂閱").font(.footnote)
            }
        } header: {
            Text("同步方案")
        }
    }
}
