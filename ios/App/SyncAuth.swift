// Sign-in for 同步: Apple (AuthenticationServices) and Google (OAuth authorization code +
// PKCE in ASWebAuthenticationSession, no Google SDK), plus the Keychain items it keeps.
import AuthenticationServices
import CryptoKit
import Foundation
import Security
import UIKit

/// Google OAuth for an iOS client (no client secret).
enum GoogleOAuth {
    static let clientID = "999109964231-id4hti1ojmtc654g5p80jf3mh833rp8e.apps.googleusercontent.com"
    /// the reversed client ID
    static let callbackScheme = "com.googleusercontent.apps.999109964231-id4hti1ojmtc654g5p80jf3mh833rp8e"
    static let redirectURI = callbackScheme + ":/oauth2redirect"
    static let authEndpoint = URL(string: "https://accounts.google.com/o/oauth2/v2/auth")!
    static let tokenEndpoint = URL(string: "https://oauth2.googleapis.com/token")!

    static func base64URL(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    static func randomString(bytes: Int = 32) -> String {
        var b = [UInt8](repeating: 0, count: bytes)
        _ = SecRandomCopyBytes(kSecRandomDefault, bytes, &b)
        return base64URL(Data(b))
    }

    /// PKCE S256 challenge for a verifier (RFC 7636).
    static func challenge(for verifier: String) -> String {
        base64URL(Data(SHA256.hash(data: Data(verifier.utf8))))
    }

    static func authURL(verifier: String, state: String) -> URL {
        var c = URLComponents(url: authEndpoint, resolvingAgainstBaseURL: false)!
        c.queryItems = [
            URLQueryItem(name: "client_id", value: clientID),
            URLQueryItem(name: "redirect_uri", value: redirectURI),
            URLQueryItem(name: "response_type", value: "code"),
            URLQueryItem(name: "scope", value: "openid"),
            URLQueryItem(name: "code_challenge", value: challenge(for: verifier)),
            URLQueryItem(name: "code_challenge_method", value: "S256"),
            URLQueryItem(name: "state", value: state),
        ]
        return c.url!
    }

    enum Failure: Error { case cancelled, badCallback, noIDToken }

    /// The authorization code in the redirect, if `state` matches.
    static func code(fromCallback url: URL, state: String) throws -> String {
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        let value = { (name: String) in items.first(where: { $0.name == name })?.value }
        guard value("state") == state, let code = value("code"), !code.isEmpty else { throw Failure.badCallback }
        return code
    }

    /// Form body for exchanging the code at the token endpoint.
    static func tokenRequest(code: String, verifier: String) -> URLRequest {
        var r = URLRequest(url: tokenEndpoint)
        r.httpMethod = "POST"
        r.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        var allowed = CharacterSet.alphanumerics
        allowed.insert(charactersIn: "-._~")
        let form = [
            ("code", code),
            ("client_id", clientID),
            ("redirect_uri", redirectURI),
            ("grant_type", "authorization_code"),
            ("code_verifier", verifier),
        ]
        r.httpBody = form
            .map { "\($0.0)=\($0.1.addingPercentEncoding(withAllowedCharacters: allowed) ?? "")" }
            .joined(separator: "&")
            .data(using: .utf8)
        return r
    }

    /// Run the browser sign-in and return Google's ID token.
    @MainActor
    static func signIn() async throws -> String {
        let verifier = randomString(), state = randomString(bytes: 16)
        let callback: URL = try await withCheckedThrowingContinuation { cont in
            let session = ASWebAuthenticationSession(url: authURL(verifier: verifier, state: state),
                                                     callbackURLScheme: callbackScheme) { url, error in
                if let url { cont.resume(returning: url) }
                else if let e = error as? ASWebAuthenticationSessionError, e.code == .canceledLogin {
                    cont.resume(throwing: Failure.cancelled)
                } else { cont.resume(throwing: error ?? Failure.badCallback) }
            }
            session.presentationContextProvider = PresentationAnchor.shared
            session.start()
        }
        let code = try code(fromCallback: callback, state: state)
        let (data, _) = try await URLSession.shared.data(for: tokenRequest(code: code, verifier: verifier))
        guard let obj = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let idToken = obj["id_token"] as? String else { throw Failure.noIDToken }
        return idToken
    }
}

final class PresentationAnchor: NSObject, ASWebAuthenticationPresentationContextProviding {
    static let shared = PresentationAnchor()
    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.flatMap(\.windows).first(where: \.isKeyWindow) ?? ASPresentationAnchor()
    }
}

/// Small generic-password Keychain store (this device only, readable after first unlock so a
/// sync can run when the app comes back from the background). Items go to the default access
/// group, the first of keychain-access-groups in App.entitlements: the app's own, as before.
enum Keychain {
    static let service = "im.taiwan.zhuyin.sync"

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
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(q as CFDictionary, nil)
    }
}

/// The working recovery code as an iCloud Keychain item, so the user's other Apple devices
/// (iPhone, iPad, the Mac input method: same access group) can set up 同步 with no steps.
/// Failures are ignored: the code also stays in `Keychain` on this device.
enum SharedCodeKeychain {
    static let service = "im.taiwan.zhuyin.sync.code"
    static let account = "code"
    static let accessGroup = "2JNWA862PG.im.taiwan.zhuyin.shared"

    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: account,
         kSecAttrAccessGroup as String: accessGroup,
         kSecAttrSynchronizable as String: kCFBooleanTrue as Any]
    }

    static func get() -> String? {
        var q = query
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
        return String(data: d, encoding: .utf8)
    }

    static func set(_ code: String) {
        guard get() != code else { return }
        let data = Data(code.utf8)
        let s = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        guard s == errSecItemNotFound else { return }
        var q = query
        q[kSecValueData as String] = data
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        SecItemAdd(q as CFDictionary, nil)
    }
}
