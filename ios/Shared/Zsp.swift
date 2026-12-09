// Swift side of the Rust core (crates/zsp-ffi), shared by the app and the keyboard.
import Foundation
import ZspFFI

enum ZspPaths {
    static let appGroup = "group.im.taiwan.zhuyin"

    /// Set by the keyboard extension before the engine starts: whether the user turned on
    /// 「允許完整取用」. Without it the keyboard can't write the App Group container, so it
    /// keeps its learned words in its own folder (and they don't sync).
    static var keyboardFullAccess: Bool?

    static var isKeyboard: Bool { Bundle.main.bundleURL.pathExtension == "appex" }

    /// The App Group container shared by the app and the keyboard (nil in unsigned builds).
    static var groupDir: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroup)
    }

    /// This process's own Application Support folder.
    static var ownDir: URL {
        let u = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("ZhuyinShuangpin", isDirectory: true)
        try? FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
        return u
    }

    /// Writable folder for user.json / settings.json: the App Group, except in a keyboard
    /// without full access.
    static var userDir: URL {
        if isKeyboard && keyboardFullAccess != true { return ownDir }
        return groupDir ?? ownDir
    }

    /// Before the engine starts in the keyboard: move files between its own folder and the
    /// App Group as full access was turned on or off.
    static func prepareKeyboardFiles() {
        guard isKeyboard, let group = groupDir else { return }
        let fm = FileManager.default
        if keyboardFullAccess == true {
            return // words learned without full access are merged in after start
        }
        // no full access: start from what the app shares (if readable), keep our own learning
        let own = ownDir
        for name in ["settings.json", "user.json"] {
            let src = group.appendingPathComponent(name), dst = own.appendingPathComponent(name)
            guard fm.isReadableFile(atPath: src.path) else { continue }
            if name == "settings.json" || !fm.fileExists(atPath: dst.path) {
                try? fm.removeItem(at: dst)
                try? fm.copyItem(at: src, to: dst)
            }
        }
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
        ZspPaths.prepareKeyboardFiles()
        let r = zsp_init_with(ZspPaths.resourceDir.path, ZspPaths.userDir.path)
        started = r >= 0
        if started && ZspPaths.isKeyboard && ZspPaths.keyboardFullAccess == true {
            // full access was just turned on: bring in what was learned without it
            let own = ZspPaths.ownDir.appendingPathComponent("user.json")
            if zsp_merge_user_file(own.path) == 1 {
                try? FileManager.default.removeItem(at: own)
            }
        }
        return started
    }

    /// Take in user.json as the other process left it (the app saves words downloaded by
    /// 同步 there). In a keyboard without full access, also the App Group copy if readable.
    /// Then apply what either process forgot (see Tombstones).
    static func reloadUserWords() {
        guard started else { return }
        if !Tombstones.skipMerge {
            var urls = [ZspPaths.userDir]
            if let g = ZspPaths.groupDir, g != ZspPaths.userDir { urls.append(g) }
            for u in urls { zsp_merge_user_file(u.appendingPathComponent("user.json").path) }
        }
        Tombstones.applyAfterMerge()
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

    /// True if the active scheme types something with this key (注音: digits, , . / ; -).
    static func isSchemeKey(_ c: Character) -> Bool {
        start()
        guard let v = c.unicodeScalars.first?.value else { return false }
        return zsp_is_scheme_key(v) != 0
    }

    /// Switch scheme; the core also writes settings.json so the other process sees it.
    @discardableResult
    static func setScheme(_ id: String) -> Bool {
        start()
        return zsp_set_scheme(id) == 1
    }

    /// The scheme saved in settings.json (written by whichever process changed it last).
    static var savedScheme: String? {
        // the app writes the group copy; a keyboard without full access may still read it
        let urls = [ZspPaths.groupDir, ZspPaths.userDir].compactMap { $0?.appendingPathComponent("settings.json") }
        guard let data = urls.lazy.compactMap({ try? Data(contentsOf: $0) }).first,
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
    /// The next key is a final: a first key waits for its second.
    var awaitingFinal: Bool { zsp_session_awaiting_final(s) != 0 }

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

    /// One letter per candidate (same limit as `candidates`): "s" the whole sentence,
    /// "l" a word the user taught, "w" anything else.
    func candidateKinds(limit: Int = 60) -> [Character] {
        Array(ZspEngine.take(zsp_session_candidate_kinds(s, UInt32(limit))) ?? "")
    }

    /// The keys out of `keys` this composition would take now.
    func acceptedKeys(_ keys: String) -> Set<Character> {
        Set(ZspEngine.take(zsp_session_accepted_keys(s, keys)) ?? keys)
    }

    /// Forget the learned candidate `i`; true if it was a learned word.
    func forget(_ i: Int) -> Bool { zsp_session_forget(s, UInt32(i)) == 1 }
}
