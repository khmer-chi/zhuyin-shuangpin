// 剪貼簿 and 常用語 for the keyboard's 📋 panel. Kept only in this process's own defaults
// (never synced): what was pasted from the clipboard for an hour (at most `max`), phrases
// until the user removes them.
import Foundation

final class Clips {
    static let max = 20
    static let keepSeconds: TimeInterval = 60 * 60
    /// longer text is not kept
    static let maxChars = 5000

    private let defaults: UserDefaults
    private let now: () -> Date

    init(defaults: UserDefaults = .standard, now: @escaping () -> Date = Date.init) {
        self.defaults = defaults
        self.now = now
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
        defaults.stringArray(forKey: "zsp.clips.phrases") ?? []
    }

    /// false when it was empty or already there
    @discardableResult
    func addPhrase(_ text: String) -> Bool {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, !phrases.contains(text) else { return false }
        defaults.set(phrases + [text], forKey: "zsp.clips.phrases")
        return true
    }

    func removePhrase(_ text: String) {
        defaults.set(phrases.filter { $0 != text }, forKey: "zsp.clips.phrases")
    }
}
