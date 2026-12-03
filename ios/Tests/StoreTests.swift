import StoreKit
import StoreKitTest
import SwiftUI
import XCTest
@testable import ZhuyinApp

/// The 同步方案 paywall. The sync server isn't involved: SyncModel runs in demo mode, where a
/// reported purchase counts as verified.
@MainActor
final class StoreTests: XCTestCase {
    /// A StoreKit test session on StoreKit/Products.storekit, or a skip. On the iOS 26.5 simulator
    /// runtime `xcodebuild test` doesn't hand the configuration to storekitd ("not installed for
    /// development", Apple forums thread 826971); StoreKit then answers from the App Store sandbox
    /// (the products are live in App Store Connect) and a purchase stops at an Apple Account
    /// sign-in sheet. A test-session purchase only succeeds when local testing is really on.
    private func storeKitTesting() async throws -> SKTestSession {
        let session = try SKTestSession(configurationFileNamed: "Products")
        session.disableDialogs = true
        session.clearTransactions()
        do {
            guard #available(iOS 17.0, *) else { throw XCTSkip("needs iOS 17 to check StoreKit testing") }
            _ = try await session.buyProduct(identifier: Store.productIDs[1])
        } catch is XCTSkip {
            throw XCTSkip("needs iOS 17 to check StoreKit testing")
        } catch {
            throw XCTSkip("StoreKit testing unavailable from the command line on this simulator runtime; run from Xcode")
        }
        session.clearTransactions()
        return session
    }

    func testStoreKitProductsHavePriceAndTrial() async throws {
        let session = try await storeKitTesting()
        let products = try await Product.products(for: Store.productIDs)
        let yearly = try XCTUnwrap(products.first { $0.id == Store.productIDs[0] })
        XCTAssertEqual(Store.perText(yearly.subscription!.subscriptionPeriod), "年")
        XCTAssertEqual(yearly.subscription?.introductoryOffer.map(Store.offerText), "免費試用 1 個月")
        let monthly = try XCTUnwrap(products.first { $0.id == Store.productIDs[1] })
        XCTAssertNil(monthly.subscription?.introductoryOffer, "the trial is on the yearly plan only")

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
        _ = try await storeKitTesting()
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
