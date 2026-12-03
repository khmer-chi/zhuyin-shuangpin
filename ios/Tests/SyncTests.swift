import XCTest
@testable import ZhuyinApp
import ZspFFI

final class SyncTests: XCTestCase {
    func testPKCEChallengeMatchesRFC7636() {
        XCTAssertEqual(GoogleOAuth.challenge(for: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
                       "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
        let v = GoogleOAuth.randomString()
        XCTAssertEqual(v.count, 43) // 32 bytes, base64url without padding
        XCTAssertNil(v.rangeOfCharacter(from: CharacterSet(charactersIn: "+/=")))
    }

    func testAuthURL() {
        let url = GoogleOAuth.authURL(verifier: "v", state: "s")
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)!.queryItems!
        let q = Dictionary(uniqueKeysWithValues: items.map { ($0.name, $0.value ?? "") })
        XCTAssertEqual(url.host, "accounts.google.com")
        XCTAssertEqual(q["client_id"], GoogleOAuth.clientID)
        XCTAssertEqual(q["redirect_uri"], "com.googleusercontent.apps.999109964231-id4hti1ojmtc654g5p80jf3mh833rp8e:/oauth2redirect")
        XCTAssertEqual(q["scope"], "openid")
        XCTAssertEqual(q["response_type"], "code")
        XCTAssertEqual(q["code_challenge_method"], "S256")
        XCTAssertEqual(q["code_challenge"], GoogleOAuth.challenge(for: "v"))
        XCTAssertEqual(q["state"], "s")
    }

    func testCallbackAndTokenRequest() throws {
        let cb = URL(string: GoogleOAuth.redirectURI + "?state=s&code=4/0Ab+c&scope=openid")!
        XCTAssertEqual(try GoogleOAuth.code(fromCallback: cb, state: "s"), "4/0Ab+c")
        XCTAssertThrowsError(try GoogleOAuth.code(fromCallback: cb, state: "other"))
        XCTAssertThrowsError(try GoogleOAuth.code(fromCallback: URL(string: GoogleOAuth.redirectURI + "?state=s&error=access_denied")!, state: "s"))

        let r = GoogleOAuth.tokenRequest(code: "4/0Ab+c", verifier: "v")
        XCTAssertEqual(r.httpMethod, "POST")
        let body = String(data: r.httpBody!, encoding: .utf8)!
        XCTAssertTrue(body.contains("code=4%2F0Ab%2Bc"))
        XCTAssertTrue(body.contains("grant_type=authorization_code"))
        XCTAssertTrue(body.contains("code_verifier=v"))
        XCTAssertFalse(body.contains("client_secret"))
    }

    func testRecoveryCodeFormatting() {
        XCTAssertTrue(ZspEngine.start())
        let code = SyncModel.generateCode()
        XCTAssertEqual(code.count, 39)
        let rows = SyncModel.rows(of: code)
        XCTAssertEqual(rows.count, 2)
        XCTAssertEqual(rows[0].split(separator: " ").count, 4)
        XCTAssertEqual(SyncModel.normalize(code.lowercased().replacingOccurrences(of: "-", with: " ")), code)
        XCTAssertNil(SyncModel.normalize("ABCD"))
    }

    func testQRCodeImageHasQuietZone() throws {
        let code = SyncModel.generateCode()
        let text = try XCTUnwrap(ZspEngine.take(zsp_code_qr_text(code)))
        var w: Int32 = 0
        let modules = try XCTUnwrap(ZspEngine.take(zsp_qr_modules(text, &w)))
        let img = try XCTUnwrap(QRCodeImage.image(for: text))
        XCTAssertEqual(img.width, Int(w) + 8)
        XCTAssertEqual(img.height, img.width)
        let px = try XCTUnwrap(img.dataProvider?.data as Data?)
        let size = img.width
        // the quiet zone is light; the finder pattern's corner is dark
        XCTAssertTrue((0..<size).allSatisfy { px[$0] == 255 && px[3 * size + $0] == 255 })
        XCTAssertEqual(modules.first, "1")
        XCTAssertEqual(px[4 * size + 4], 0)
    }

    func testScannedQRKinds() throws {
        let code = SyncModel.generateCode()
        let codeQR = try XCTUnwrap(ZspEngine.take(zsp_code_qr_text(code)))
        XCTAssertEqual(zsp_qr_kind(codeQR), 2)
        XCTAssertEqual(ZspEngine.take(zsp_qr_code(codeQR)), code)
        let state = try XCTUnwrap(ZspEngine.take(zsp_pair_new()))
        let pairQR = try XCTUnwrap(ZspEngine.take(zsp_pair_qr_text(state)))
        XCTAssertEqual(zsp_qr_kind(pairQR), 1)
        XCTAssertNil(ZspEngine.take(zsp_qr_code(pairQR)))
        XCTAssertEqual(zsp_qr_kind("https://example.com"), 0)
    }
}
