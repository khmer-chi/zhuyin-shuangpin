// Settings and small state shared by the app and the keyboard through the App Group, plus
// key feedback (haptics / clicks) and the learned-word list.
//
// A keyboard without 「完整取用」 can't write the App Group (and may not read it either), so
// everything here falls back to this process's own defaults and sensible defaults.
import Foundation
import UIKit
import ZspFFI

enum Prefs {
    /// The App Group's defaults: always for the app, for the keyboard only with full access.
    static var group: UserDefaults? {
        guard !ZspPaths.isKeyboard || ZspPaths.keyboardFullAccess == true else { return nil }
        return UserDefaults(suiteName: ZspPaths.appGroup)
    }

    /// Read-only view of the App Group defaults (a keyboard without full access may still read).
    static var groupForReading: UserDefaults? { UserDefaults(suiteName: ZspPaths.appGroup) }

    private static func bool(_ key: String, default def: Bool) -> Bool {
        (groupForReading?.object(forKey: key) as? Bool) ?? def
    }

    /// 按鍵觸覺 (needs full access in the keyboard)
    static var haptics: Bool {
        get { bool("kb.haptics", default: true) }
        set { group?.set(newValue, forKey: "kb.haptics") }
    }

    /// 按鍵音 (follows the system's 「鍵盤按鍵聲」 too)
    static var clicks: Bool {
        get { bool("kb.clicks", default: true) }
        set { group?.set(newValue, forKey: "kb.clicks") }
    }

    /// 按鍵放大預覽
    static var keyPreview: Bool {
        get { bool("kb.preview", default: true) }
        set { group?.set(newValue, forKey: "kb.preview") }
    }

    /// 成對括號: 「 brings 」 with it
    static var pairBrackets: Bool {
        get { bool("kb.pairs", default: true) }
        set { group?.set(newValue, forKey: "kb.pairs") }
    }

    // MARK: written by the keyboard, read by the app's 開始使用

    /// The keyboard reports itself each time it appears (only possible with full access).
    static func keyboardDidAppear(fullAccess: Bool) {
        guard fullAccess, let g = UserDefaults(suiteName: ZspPaths.appGroup) else { return }
        g.set(true, forKey: "kb.fullAccess")
        g.set(Date().timeIntervalSince1970, forKey: "kb.seen")
    }

    /// The keyboard last reported full access (it can't report that it's off: then it can't write).
    static var keyboardReportedFullAccess: Bool {
        groupForReading?.bool(forKey: "kb.fullAccess") ?? false
    }

    /// The keyboard has been opened at least once with full access.
    static var keyboardSeen: Bool {
        (groupForReading?.double(forKey: "kb.seen") ?? 0) > 0
    }

    /// The keyboard is added in 設定 › 一般 › 鍵盤 (iOS keeps the list in the app's defaults).
    static var keyboardAdded: Bool {
        let list = UserDefaults.standard.object(forKey: "AppleKeyboards") as? [String] ?? []
        return list.contains { $0.hasPrefix("im.taiwan.zhuyin.keyboard") } || keyboardSeen
    }

    // MARK: 雙拼 ↔ 注音 toggle

    /// The 雙拼 scheme to go back to from 注音 (this process's own defaults).
    static var shuangpinScheme: String {
        get { UserDefaults.standard.string(forKey: "kb.shuangpin") ?? "ziranma" }
        set { UserDefaults.standard.set(newValue, forKey: "kb.shuangpin") }
    }
}

/// Haptics and the keyboard click.
enum KeyFeedback {
    /// A keyboard may vibrate only with full access.
    static var hapticsAllowed: Bool {
        (!ZspPaths.isKeyboard || ZspPaths.keyboardFullAccess == true) && Prefs.haptics
    }

    private static let light = UIImpactFeedbackGenerator(style: .light)
    private static let rigid = UIImpactFeedbackGenerator(style: .rigid)
    /// read once per keyboard appearance (UserDefaults on every key is wasteful)
    static var clicksOn = Prefs.clicks
    static var hapticsOn = hapticsAllowed
    static var previewOn = Prefs.keyPreview

    static func reload() {
        clicksOn = Prefs.clicks
        hapticsOn = hapticsAllowed
        previewOn = Prefs.keyPreview
    }

    static func keyDown() {
        if clicksOn { UIDevice.current.playInputClick() }
        if hapticsOn { light.impactOccurred(intensity: 0.6) }
    }

    /// A key that can't follow what's typed.
    static func rejected() {
        if hapticsOn { rigid.impactOccurred(intensity: 1) }
    }
}

/// Words the user taught the engine. Forgetting in one process must stick in the other: each
/// process merges the other's user.json, which would bring a forgotten word back. So a forget
/// (or 全部重設) is also written to forgotten.json in the App Group, and each process applies
/// it again after merging, until the other process says it has applied it too.
enum LearnedWords {
    struct Entry: Hashable, Identifiable {
        let word: String
        let zhuyin: String
        let count: Int
        var id: String { word + "\t" + zhuyin }
    }

    static func list(limit: Int = 100_000) -> [Entry] {
        ZspEngine.start()
        return parse(ZspEngine.take(zsp_user_words(UInt32(limit))) ?? "")
    }

    static func parse(_ s: String) -> [Entry] {
        s.split(separator: "\n").compactMap { line in
            let c = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
            guard c.count == 3 else { return nil }
            return Entry(word: c[0], zhuyin: c[1], count: Int(c[2]) ?? 0)
        }
    }

    @discardableResult
    static func forget(_ e: Entry) -> Bool {
        ZspEngine.start()
        let ok = zsp_user_forget(e.word, e.zhuyin) == 1
        if ok { Tombstones.record(.init(kind: "w", word: e.word, zhuyin: e.zhuyin, t: Tombstones.now())) }
        return ok
    }

    /// Forget every learned word, here and (next time it appears) in the keyboard.
    @discardableResult
    static func reset() -> Int {
        ZspEngine.start()
        let n = Int(zsp_user_reset())
        Tombstones.record(.init(kind: "r", word: "", zhuyin: "", t: Tombstones.now()))
        return n
    }

    /// The candidate bar's 「忘記這個詞」: the session knows the candidate, not its reading, so
    /// find the reading by what disappeared from the list.
    @discardableResult
    static func forgetCandidate(_ composer: Composer, index: Int, word: String) -> Bool {
        let before = list().filter { $0.word == word }
        guard composer.forget(index) else { return false }
        let after = Set(list().filter { $0.word == word })
        for e in before where !after.contains(e) {
            Tombstones.record(.init(kind: "w", word: e.word, zhuyin: e.zhuyin, t: Tombstones.now()))
        }
        return true
    }
}

enum Tombstones {
    struct Item: Codable, Equatable {
        /// "w" one word, "r" reset
        var kind: String
        var word: String
        var zhuyin: String
        var t: Double
    }

    /// Kept this long; a process that hasn't appeared since misses them (and the word may come back).
    static let keepSeconds: Double = 30 * 86400
    static var clock: () -> Double = { Date().timeIntervalSince1970 }
    static func now() -> Double { clock() }

    /// Test hooks: where the list and the acknowledgements live.
    static var fileURL: URL? = ZspPaths.groupDir?.appendingPathComponent("forgotten.json")
    static var shared: UserDefaults? { overrideShared ?? Prefs.group }
    static var overrideShared: UserDefaults?
    static var local: UserDefaults = .standard
    static var role: String { ZspPaths.isKeyboard ? "kb" : "app" }
    static var otherRole: String { role == "kb" ? "app" : "kb" }

    static func load() -> [Item] {
        guard let url = fileURL, let data = try? Data(contentsOf: url),
              let list = try? JSONDecoder().decode([Item].self, from: data) else { return [] }
        return list
    }

    private static func save(_ list: [Item]) {
        guard let url = fileURL, let data = try? JSONEncoder().encode(list) else { return }
        try? data.write(to: url, options: .atomic)
    }

    private static var applied: Double {
        get { local.double(forKey: "tomb.applied") }
        set { local.set(newValue, forKey: "tomb.applied") }
    }

    /// Record something this process just forgot (it's already applied here).
    static func record(_ item: Item) {
        applyNew() // don't skip what the other process wrote before
        guard fileURL != nil, shared != nil || !ZspPaths.isKeyboard else { return }
        let cutoff = now() - keepSeconds
        save(load().filter { $0.t > cutoff } + [item])
        applied = max(applied, item.t)
        shared?.set(applied, forKey: "tomb.ack.\(role)")
    }

    /// Forgets of our own are applied again after a merge for this long, while the other
    /// process hasn't said it applied them (a keyboard without full access never can).
    static let reapplySeconds: Double = 7 * 86400

    /// We reset everything and the other process hasn't applied it yet: its user.json still
    /// has every word, so don't merge it.
    static var skipMerge: Bool {
        let otherAck = shared?.double(forKey: "tomb.ack.\(otherRole)") ?? 0
        return load().contains { $0.kind == "r" && $0.t <= applied && $0.t > otherAck && $0.t > now() - reapplySeconds }
    }

    /// After merging the other process's user.json: apply what the other process forgot that
    /// we haven't, and again the words we forgot that the other may still have.
    static func applyAfterMerge() {
        let list = load()
        guard !list.isEmpty else { return }
        let otherAck = shared?.double(forKey: "tomb.ack.\(otherRole)") ?? 0
        let mine = applied
        let recent = now() - reapplySeconds
        let todo = list.filter { $0.t > mine || ($0.kind == "w" && $0.t > otherAck && $0.t > recent) }
            .sorted { $0.t < $1.t }
        apply(todo)
        applied = max(mine, list.map(\.t).max() ?? 0)
        shared?.set(applied, forKey: "tomb.ack.\(role)")
    }

    /// Only what's new (before recording our own).
    private static func applyNew() {
        let mine = applied
        let todo = load().filter { $0.t > mine }.sorted { $0.t < $1.t }
        apply(todo)
        if let m = todo.map(\.t).max() { applied = max(mine, m) }
    }

    private static func apply(_ items: [Item]) {
        // a reset covers every word forgotten before it
        let lastReset = items.last { $0.kind == "r" }
        if lastReset != nil { zsp_user_reset() }
        for i in items where i.kind == "w" && i.t >= (lastReset?.t ?? 0) {
            zsp_user_forget(i.word, i.zhuyin)
        }
    }
}
