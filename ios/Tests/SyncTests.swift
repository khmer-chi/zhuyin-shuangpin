import XCTest
@testable import ZhuyinApp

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
}
