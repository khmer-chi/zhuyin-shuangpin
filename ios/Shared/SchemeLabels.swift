// Which Zhuyin each key stands for in a scheme, for drawing the keycaps.
import Foundation

struct SchemeInfo: Identifiable, Hashable {
    let id: String
    let name: String
}

/// The schemes offered on iOS. 大千式 uses digit keys, which the iOS layout doesn't have.
let iosSchemes: [SchemeInfo] = [
    SchemeInfo(id: "ziranma", name: "自然碼"),
    SchemeInfo(id: "xiaohe", name: "小鶴雙拼"),
    SchemeInfo(id: "mspy", name: "微軟雙拼"),
]

struct KeyLabels {
    var initials: [String] = []
    var finals: [String] = []
}

enum SchemeLabels {
    private static var cache: [String: [Character: KeyLabels]] = [:]

    /// Labels per key (lowercase letter or punctuation) for scheme `id`, read from the
    /// bundled schemes/<id>.json.
    static func labels(for id: String) -> [Character: KeyLabels] {
        if let c = cache[id] { return c }
        var out: [Character: KeyLabels] = [:]
        guard let url = Bundle.main.url(forResource: id, withExtension: "json")
                ?? Bundle(for: BundleToken.self).url(forResource: id, withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return out }
        let initMap = obj["init"] as? [String: String] ?? [:]
        let finMap = obj["fin"] as? [String: String] ?? [:]
        for (zy, key) in initMap.sorted(by: { $0.key < $1.key }) {
            guard let k = key.lowercased().first else { continue }
            out[k, default: KeyLabels()].initials.append(zy)
        }
        // finals: list each key's finals once, shortest first (ㄚ before ㄧㄚ)
        for (zy, key) in finMap.sorted(by: { ($0.key.count, $0.key) < ($1.key.count, $1.key) }) where !zy.isEmpty {
            guard let k = key.lowercased().first else { continue }
            if !(out[k]?.finals.contains(zy) ?? false) {
                out[k, default: KeyLabels()].finals.append(zy)
            }
        }
        cache[id] = out
        return out
    }
}

private final class BundleToken {}
