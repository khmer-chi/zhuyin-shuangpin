import StoreKit
import StoreKitTest
import SwiftUI
import XCTest
@testable import ZhuyinApp

/// The 同步方案 paywall. The sync server isn't involved: SyncModel runs in demo mode, where a
/// reported purchase counts as verified.
@MainActor
final class StoreTests: XCTestCase {
    /// Products from StoreKit/Products.storekit through SKTestSession. On the iOS 26.5 simulator
    /// runtime `xcodebuild test` doesn't hand the configuration to storekitd ("not installed for
    /// development", Apple forums thread 826971), so this skips there; run it from Xcode.
    func testStoreKitProductsHavePriceAndTrial() async throws {
        let session = try SKTestSession(configurationFileNamed: "Products")
        session.disableDialogs = true
        let products = try await Product.products(for: Store.productIDs)
        try XCTSkipIf(products.isEmpty, "StoreKit testing unavailable from the command line on this simulator runtime")
        let yearly = try XCTUnwrap(products.first { $0.id == Store.productIDs[0] })
        XCTAssertEqual(Store.perText(yearly.subscription!.subscriptionPeriod), "年")
        XCTAssertEqual(yearly.subscription?.introductoryOffer.map(Store.offerText), "免費試用 2 週")

        session.clearTransactions()
        SyncModel.shared.startDemo("paywall")
        await Store.shared.purchase(yearly)
        XCTAssertEqual(SyncModel.shared.plan?.subscribed, true)
        var unfinished = 0
        for await _ in StoreKit.Transaction.unfinished { unfinished += 1 }
        XCTAssertEqual(unfinished, 0, "finished after the server took it")
    }

    func testPlanDecodesServerJSON() throws {
        let json = #"{"subscribed":false,"expires":null,"platform":null,"product_id":null,"required":true}"#
        let p = try JSONDecoder().decode(SyncModel.Plan.self, from: Data(json.utf8))
        XCTAssertEqual(p, SyncModel.Plan(subscribed: false, expires: nil, platform: nil, product_id: nil, required: true))
    }

    func testPaywallOnlyWhenRequiredAndNotSubscribed() async {
        let model = SyncModel.shared
        model.startDemo("ready")
        XCTAssertFalse(model.needsPlan)
        model.startDemo("paywall")
        XCTAssertTrue(model.needsPlan)
        XCTAssertTrue(model.ready, "the recovery code stays; syncing resumes after buying")
        let ok = await model.report(signedTransaction: "demo")
        XCTAssertTrue(ok)
        XCTAssertFalse(model.needsPlan)
    }

    /// Screenshots of the paywall and the subscribed state: PNGs in $ZSP_SCREENSHOT_DIR
    /// (pass TEST_RUNNER_ZSP_SCREENSHOT_DIR=… to xcodebuild), also attached to the test result.
    func testPaywallScreenshots() async throws {
        let model = SyncModel.shared
        model.startDemo("paywall")
        await Store.shared.load()
        XCTAssertEqual(Store.shared.plans.map(\.id), Store.productIDs, "yearly first")
        try await snapshot("paywall")
        await Store.shared.purchase(Store.shared.plans[0])
        XCTAssertEqual(model.plan?.subscribed, true)
        try await snapshot("subscribed")
    }

    private func snapshot(_ name: String) async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = try XCTUnwrap(scene.windows.first)
        window.rootViewController = UIHostingController(rootView: NavigationStack { SyncView() }.tint(Color(Palette.initial)))
        window.makeKeyAndVisible()
        try await Task.sleep(nanoseconds: 1_500_000_000) // layout
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        let attachment = XCTAttachment(image: image)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        let dir = ProcessInfo.processInfo.environment["ZSP_SCREENSHOT_DIR"] ?? NSTemporaryDirectory()
        try XCTUnwrap(image.pngData()).write(to: URL(fileURLWithPath: dir).appendingPathComponent("\(name).png"))
    }
}
