// Swift side of the Rust core (crates/zsp-ffi), shared by the app and the keyboard.
import Foundation
import ZspFFI

enum ZspPaths {
    static let appGroup = "group.im.taiwan.zhuyin"

    /// Writable folder for user.json / settings.json, shared by the app and the keyboard
    /// through the App Group. Falls back to Application Support when the group is missing
    /// (e.g. an unsigned build).
    static var userDir: URL {
        if let u = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroup) {
            return u
        }
        let u = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("ZhuyinShuangpin", isDirectory: true)
        try? FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
        return u
    }

    /// Folder holding dict.bin / lm.bin: the keyboard extension's own bundle, or — in the
    /// container app — the keyboard extension embedded in it (so the data ships once).
    static var resourceDir: URL {
        let main = Bundle.main
        if main.url(forResource: "dict", withExtension: "bin") != nil, let r = main.resourceURL {
            return r
        }
        if let plugins = main.builtInPlugInsURL,
           let ext = (try? FileManager.default.contentsOfDirectory(at: plugins, includingPropertiesForKeys: nil))?
               .first(where: { $0.pathExtension == "appex" }) {
            return ext
        }
        return main.resourceURL ?? main.bundleURL
    }
}

/// The one engine per process (the core keeps it in a global).
enum ZspEngine {
    private static var started = false

    @discardableResult
    static func start() -> Bool {
        if started { return true }
        let r = zsp_init_with(ZspPaths.resourceDir.path, ZspPaths.userDir.path)
        started = r >= 0
        return started
    }

    /// Take ownership of a string returned by the core.
    static func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
        guard let p else { return nil }
        defer { zsp_string_free(p) }
        return String(cString: p)
    }

    static var currentScheme: String {
        start()
        return take(zsp_current_scheme()) ?? "ziranma"
    }

    /// Switch scheme; the core also writes settings.json so the other process sees it.
    @discardableResult
    static func setScheme(_ id: String) -> Bool {
        start()
        return zsp_set_scheme(id) == 1
    }

    /// The scheme saved in settings.json (written by whichever process changed it last).
    static var savedScheme: String? {
        let url = ZspPaths.userDir.appendingPathComponent("settings.json")
        guard let data = try? Data(contentsOf: url),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        return obj["scheme"] as? String
    }

    /// Pick up a scheme chosen in the other process. Returns true if it changed.
    @discardableResult
    static func syncSchemeFromSettings() -> Bool {
        guard let id = savedScheme, id != currentScheme else { return false }
        return setScheme(id)
    }
}

/// One composition (wraps a core session).
final class Composer {
    private let s: OpaquePointer

    init() {
        ZspEngine.start()
        s = zsp_session_new()
    }

    deinit { zsp_session_free(s) }

    var isComposing: Bool { zsp_session_is_composing(s) != 0 }

    /// Add a key; false if it can't continue the input.
    func input(_ c: Character) -> Bool {
        guard let v = c.unicodeScalars.first?.value else { return false }
        return zsp_session_input(s, v) != 0
    }

    func backspace() { zsp_session_backspace(s) }
    func cancel() { zsp_session_cancel(s) }

    var preedit: String { ZspEngine.take(zsp_session_preedit(s)) ?? "" }

    func candidates(limit: Int = 60) -> [String] {
        (ZspEngine.take(zsp_session_candidates(s, UInt32(limit))) ?? "")
            .split(separator: "\n").map(String.init)
    }

    /// Pick candidate `i`; returns the text to commit once the whole input is chosen.
    func select(_ i: Int) -> String? { ZspEngine.take(zsp_session_select(s, UInt32(i))) }

    func commit() -> String { ZspEngine.take(zsp_session_commit(s)) ?? "" }
}
