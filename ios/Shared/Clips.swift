// 剪貼簿 and 常用語 for the keyboard's 📋 panel, never synced: what was pasted from the
// clipboard for an hour (at most `max`, this process's own defaults), and phrases until the
// user removes them. Phrases live in the App Group so the app (試打, 常用語 editor) and the
// keyboard share them; a keyboard without full access can't write there and keeps its own.
import Foundation

final class Clips {
    static let max = 20
    static let keepSeconds: TimeInterval = 60 * 60
    /// longer text is not kept
    static let maxChars = 5000

    private let defaults: UserDefaults
    private let phraseDefaults: UserDefaults
    private let now: () -> Date

    /// `defaults` given (tests): everything there. Otherwise phrases go to the App Group.
    init(defaults: UserDefaults? = nil, now: @escaping () -> Date = Date.init) {
        self.defaults = defaults ?? .standard
        self.now = now
        if let defaults {
            phraseDefaults = defaults
        } else if let group = Prefs.group {
            phraseDefaults = group
            Self.movePhrases(from: .standard, to: group)
        } else {
            phraseDefaults = .standard
        }
    }

    /// Phrases saved before they were shared (0.1.3): bring them into the App Group.
    static func movePhrases(from old: UserDefaults, to new: UserDefaults) {
        guard let mine = old.stringArray(forKey: "zsp.clips.phrases"), !mine.isEmpty else { return }
        let have = new.stringArray(forKey: "zsp.clips.phrases") ?? []
        new.set(have + mine.filter { !have.contains($0) }, forKey: "zsp.clips.phrases")
        old.removeObject(forKey: "zsp.clips.phrases")
    }

    private struct Clip: Codable {
        var s: String
        var t: Date
    }

    private func load() -> [Clip] {
        guard let data = defaults.data(forKey: "zsp.clips.recent"),
              let list = try? JSONDecoder().decode([Clip].self, from: data) else { return [] }
        return list
    }

    private func save(_ list: [Clip]) {
        defaults.set(try? JSONEncoder().encode(list), forKey: "zsp.clips.recent")
    }

    /// Recent clips, newest first; expired ones are dropped.
    var recent: [String] {
        let list = load()
        let fresh = list.filter { now().timeIntervalSince($0.t) < Self.keepSeconds }
        if fresh.count != list.count { save(fresh) }
        return fresh.map(\.s)
    }

    func add(_ text: String) {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, text.count <= Self.maxChars else { return }
        let rest = load().filter { $0.s != text && now().timeIntervalSince($0.t) < Self.keepSeconds }
        save(Array(([Clip(s: text, t: now())] + rest).prefix(Self.max)))
    }

    func remove(_ text: String) {
        save(load().filter { $0.s != text })
    }

    var phrases: [String] {
        get { phraseDefaults.stringArray(forKey: "zsp.clips.phrases") ?? [] }
        set { phraseDefaults.set(newValue, forKey: "zsp.clips.phrases") }
    }

    /// false when it was empty or already there
    @discardableResult
    func addPhrase(_ text: String, at index: Int? = nil) -> Bool {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !phrases.contains(text) else { return false }
        var list = phrases
        list.insert(text, at: min(index ?? list.count, list.count))
        phrases = list
        return true
    }

    func removePhrase(_ text: String) {
        phrases = phrases.filter { $0 != text }
    }

    /// Change a phrase in place; false if the new text is empty or another phrase already.
    @discardableResult
    func editPhrase(_ old: String, to new: String) -> Bool {
        let t = new.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty, let i = phrases.firstIndex(of: old) else { return false }
        if t == old { return true }
        guard !phrases.contains(t) else { return false }
        var list = phrases
        list[i] = t
        phrases = list
        return true
    }
}
