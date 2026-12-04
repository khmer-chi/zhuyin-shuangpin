// 練習打字: type common characters and words key by key in the active scheme, on the real
// keyboard view (works before the keyboard is enabled). Wrong keys are counted per key;
// 「弱點」 drills the characters that use them.
import SwiftUI
import UIKit
import ZspFFI

struct DrillChar {
    let han: String
    let zhuyin: String
    let keys: String
}

final class PracticeModel: ObservableObject {
    enum Mode: String, CaseIterable, Identifiable {
        case chars = "單字", words = "詞語", weak = "弱點"
        var id: String { rawValue }
    }

    @Published var mode = Mode.chars
    @Published private(set) var item: [DrillChar] = []
    @Published private(set) var pos = 0
    @Published private(set) var typed = 0
    @Published private(set) var notice = ""
    @Published private(set) var marks: [Character: UIColor] = [:]
    @Published private(set) var shake = 0
    @Published private(set) var keys = 0
    @Published private(set) var good = 0
    @Published private(set) var done = 0
    @Published private(set) var streak = 0
    @Published private(set) var activeTime: TimeInterval = 0

    private var chars: [(String, String)] = []
    private var words: [(String, String)] = []
    private var itemText = ""
    private var missed = false
    private var lastPress: Date?
    private(set) var scheme = ""
    private let defaults = UserDefaults.standard

    var best: Int { defaults.integer(forKey: "practice-best") }

    init() {
        guard let url = Bundle.main.url(forResource: "practice", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        func list(_ name: String) -> [(String, String)] {
            (obj[name] as? [[String]] ?? []).compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil }
        }
        chars = list("chars")
        words = list("words")
    }

    // MARK: items

    private var misses: [String: Int] {
        get { defaults.dictionary(forKey: "practice-miss-\(scheme)") as? [String: Int] ?? [:] }
        set { defaults.set(newValue, forKey: "practice-miss-\(scheme)") }
    }

    private func start(_ text: String, _ reading: String) -> [DrillChar]? {
        guard let s = ZspEngine.take(zsp_drill_start(text, reading)) else { return nil }
        return s.split(separator: "\n").compactMap { line in
            let c = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
            return c.count == 3 ? DrillChar(han: c[0], zhuyin: c[1], keys: c[2]) : nil
        }
    }

    /// Call when the screen appears: the scheme may have changed in the meantime.
    func begin() {
        scheme = ZspEngine.currentScheme
        next()
    }

    func next() {
        notice = ""
        var pool: [((String, String), Int)]
        switch mode {
        case .chars: pool = chars.prefix(500).map { ($0, 1) }
        case .words: pool = words.map { ($0, 1) }
        case .weak:
            let m = misses
            if m.isEmpty {
                notice = "還沒有打錯紀錄，先練單字；打錯的鍵會記在這裡。"
                pool = chars.prefix(300).map { ($0, 1) }
            } else {
                // characters whose keys were missed most
                pool = chars.prefix(1500).compactMap { e -> ((String, String), Int)? in
                    guard let d = start(e.0, e.1) else { return nil }
                    let w = d.reduce(0) { $0 + $1.keys.reduce(0) { $0 + (m[String($1)] ?? 0) } }
                    return w > 0 ? (e, w) : nil
                }
                pool.sort { $0.1 > $1.1 }
                pool = Array(pool.prefix(80))
                if pool.isEmpty { pool = chars.prefix(300).map { ($0, 1) } }
            }
        }
        guard !pool.isEmpty else { return }
        let total = pool.reduce(0) { $0 + $1.1 }
        for _ in 0..<40 {
            var r = Int.random(in: 0..<total)
            let e = pool.first { r -= $0.1; return r < 0 }?.0 ?? pool[0].0
            if e.0 == itemText && pool.count > 1 { continue }
            guard let d = start(e.0, e.1) else { continue }
            item = d
            itemText = e.0
            pos = 0; typed = 0; missed = false
            marks = [:]
            return
        }
    }

    // MARK: typing

    /// A key from the keyboard; always swallowed so the keyboard itself never changes.
    func press(_ action: KeyAction) -> Bool {
        let c: Character
        switch action {
        case .char(let ch): c = ch
        case .space: c = " "
        default: return true
        }
        guard pos < item.count, let v = c.unicodeScalars.first?.value else { return true }
        let now = Date()
        if let l = lastPress { activeTime += min(now.timeIntervalSince(l), 3) }
        lastPress = now
        let r = zsp_drill_press(v)
        if r == 0 { return true }
        keys += 1
        if r < 0 {
            missed = true
            let want = Character(UnicodeScalar(UInt32(-r)) ?? " ")
            misses[String(want), default: 0] += 1
            marks = [want: Palette.right, c: Palette.wrong]
            shake += 1
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
                guard let self, self.marks[c] == Palette.wrong, c != want else { return }
                self.marks[c] = nil
            }
            return true
        }
        good += 1
        marks = [:]
        switch r {
        case 1: typed += 1
        case 2: pos += 1; typed = 0; done += 1
        default:
            pos += 1; typed = 0; done += 1
            streak = missed ? 0 : streak + 1
            if streak > best { defaults.set(streak, forKey: "practice-best") }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.26) { [weak self] in self?.next() }
        }
        return true
    }

    // MARK: display

    var keyHint: String {
        guard pos < item.count else { return "✓" }
        return item[pos].keys.uppercased().enumerated().map { i, ch in
            i < typed ? "·" : ch == " " ? "空白" : String(ch)
        }.joined(separator: " ")
    }

    var statsLine: String {
        let speed = activeTime > 3 ? "\(Int((Double(done) / (activeTime / 60)).rounded())) 字/分" : "— 字/分"
        let acc = keys > 0 ? "\(Int((Double(good) * 100 / Double(keys)).rounded()))%" : "—"
        return "速度 \(speed) · 正確率 \(acc) · 連對 \(streak)（最佳 \(best)）"
    }
}

struct PracticeScreen: View {
    @StateObject private var model = PracticeModel()
    @State private var offset: CGFloat = 0

    var body: some View {
        VStack(spacing: 0) {
            Picker("模式", selection: $model.mode) {
                ForEach(PracticeModel.Mode.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .padding()
            .onChange(of: model.mode) { _ in model.next() }

            if !model.notice.isEmpty {
                Text(model.notice).font(.footnote).foregroundStyle(.secondary).padding(.horizontal)
            }
            Spacer(minLength: 0)
            HStack(spacing: 18) {
                ForEach(Array(model.item.enumerated()), id: \.offset) { i, c in
                    VStack(spacing: 2) {
                        Text(c.zhuyin).font(.system(size: 16))
                            .foregroundColor(i == model.pos ? Color(Palette.final) : .secondary)
                        Text(c.han).font(.system(size: model.item.count > 3 ? 44 : 60))
                            .foregroundColor(i < model.pos ? .secondary : i == model.pos ? Color(Palette.initial) : .primary)
                    }
                }
            }
            .offset(x: offset)
            .accessibilityIdentifier("practice-target")
            Spacer(minLength: 0)
            Text(model.keyHint).font(.system(size: 18, design: .monospaced)).foregroundStyle(.secondary)
            Text(model.statsLine).font(.footnote).foregroundStyle(.secondary).padding(.vertical, 10)
            PracticeKeyboard(model: model)
                .frame(height: KeyboardRepresentable.height + (ZspEngine.currentScheme == "zhuyin" ? 52 : 0))
        }
        .background(Color(.systemBackground))
        .onAppear { model.begin() }
        .onChange(of: model.shake) { _ in
            withAnimation(.linear(duration: 0.05)) { offset = 12 }
            withAnimation(.linear(duration: 0.05).delay(0.05)) { offset = -12 }
            withAnimation(.linear(duration: 0.05).delay(0.1)) { offset = 0 }
        }
    }
}

struct PracticeKeyboard: UIViewRepresentable {
    @ObservedObject var model: PracticeModel

    func makeUIView(context: Context) -> KeyboardView {
        let v = KeyboardView(logic: KeyboardLogic())
        v.showsGlobe = false
        v.hintText = "練習中：照上面的字按鍵，打錯會標出該按的鍵"
        v.onKey = { [weak model] in model?.press($0) ?? true }
        return v
    }

    func updateUIView(_ v: KeyboardView, context: Context) {
        if context.coordinator.scheme != model.scheme {
            context.coordinator.scheme = model.scheme
            v.rebuild()
        }
        v.marks = model.marks
        v.practiceAwaitingFinal = model.typed > 0
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    final class Coordinator { var scheme = "" }
}
