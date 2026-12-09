// 練習打字: type common characters and words key by key in the active scheme, on the real
// keyboard view (works before the keyboard is enabled).
//
// 關卡: finals are unlocked six at a time, most common first (all initials from the start);
// a level is passed with 20 questions at ≥ 90% of keys right. Each key has a skill score
// (+1 right, −2 wrong, fading with time) and a fading error score that 「弱點」 drills.
// A 3-minute daily goal keeps a streak of days. Records are only against the user's own best.
import SwiftUI
import UIKit
import ZspFFI

struct DrillChar {
    let han: String
    let zhuyin: String
    let keys: String
}

/// Levels, per-key scores, daily goal: the parts of practice that don't need the engine.
struct PracticePlan {
    static let finalsPerLevel = 6
    static let questionsToPass = 20
    static let accuracyToPass = 0.9
    static let dailyGoalSeconds: Double = 180
    /// key scores fade by half in a week
    static let halfLife: Double = 7 * 86400

    private static let initials = Set("ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙ")
    private static let tones = Set("ˉˊˇˋ˙")

    /// The final of one syllable ("" for ㄓ, ㄗ … alone).
    static func final(of syllable: String) -> String {
        let s = syllable.filter { !tones.contains($0) }
        if let f = s.first, initials.contains(f) { return String(s.dropFirst()) }
        return s
    }

    static func finals(ofReading reading: String) -> [String] {
        reading.split(separator: " ").map { final(of: String($0)) }
    }

    /// Finals by how often they appear in `chars`, most common first ("" left out: always open).
    static func rankFinals(_ chars: [(String, String)]) -> [String] {
        var count: [String: Int] = [:]
        for (_, r) in chars { for f in finals(ofReading: r) where !f.isEmpty { count[f, default: 0] += 1 } }
        return count.sorted { ($0.value, $1.key) > ($1.value, $0.key) }.map(\.key)
    }

    static func levelCount(_ ranked: [String]) -> Int {
        max(1, (ranked.count + finalsPerLevel - 1) / finalsPerLevel)
    }

    /// Finals open at `level` (1-based), "" included.
    static func unlocked(_ ranked: [String], level: Int) -> Set<String> {
        Set(ranked.prefix(level * finalsPerLevel)).union([""])
    }

    /// The finals this level adds.
    static func newFinals(_ ranked: [String], level: Int) -> [String] {
        Array(ranked.dropFirst((level - 1) * finalsPerLevel).prefix(finalsPerLevel))
    }

    /// Passed: at least 20 questions, ≥ 90% of their keys right (the last 20 count).
    static func passed(_ results: [(keys: Int, good: Int)]) -> Bool {
        let last = results.suffix(questionsToPass)
        guard last.count >= questionsToPass else { return false }
        let keys = last.reduce(0) { $0 + $1.keys }, good = last.reduce(0) { $0 + $1.good }
        return keys > 0 && Double(good) / Double(keys) >= accuracyToPass
    }

    /// A fading score: `value` as of `t`, seen at `now`.
    static func decayed(_ value: Double, from t: Double, to now: Double) -> Double {
        value * pow(0.5, max(0, now - t) / halfLife)
    }
}

final class PracticeModel: ObservableObject {
    enum Mode: String, CaseIterable, Identifiable {
        case levels = "關卡", words = "詞語", weak = "弱點"
        var id: String { rawValue }
    }

    @Published var mode = Mode.levels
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
    @Published private(set) var level = 1
    @Published private(set) var todaySeconds: Double = 0

    private var chars: [(String, String)] = []
    private var words: [(String, String)] = []
    private(set) var rankedFinals: [String] = []
    private var itemText = ""
    private var itemKeys = 0
    private var itemGood = 0
    private var missed = false
    private var lastPress: Date?
    private(set) var scheme = ""
    private let defaults: UserDefaults
    private let now: () -> Date

    var best: Int { defaults.integer(forKey: "practice-best") }

    init(defaults: UserDefaults = .standard, now: @escaping () -> Date = Date.init) {
        self.defaults = defaults
        self.now = now
        guard let url = Bundle.main.url(forResource: "practice", withExtension: "json"),
              let data = try? Data(contentsOf: url),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        func list(_ name: String) -> [(String, String)] {
            (obj[name] as? [[String]] ?? []).compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil }
        }
        chars = list("chars")
        words = list("words")
        rankedFinals = PracticePlan.rankFinals(chars)
        todaySeconds = today.seconds
    }

    // MARK: stored per scheme

    private func key(_ name: String) -> String { "practice-\(name)-\(scheme)" }

    /// highest level open
    var unlockedLevel: Int {
        get { max(1, defaults.integer(forKey: key("unlocked"))) }
        set { defaults.set(newValue, forKey: key("unlocked")) }
    }

    var levelCount: Int { PracticePlan.levelCount(rankedFinals) }

    /// this level's recent questions: keys pressed, keys right
    private var levelResults: [(keys: Int, good: Int)] {
        get {
            let a = defaults.array(forKey: key("results-\(level)")) as? [[Int]] ?? []
            return a.compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil }
        }
        set { defaults.set(newValue.suffix(PracticePlan.questionsToPass).map { [$0.keys, $0.good] }, forKey: key("results-\(level)")) }
    }

    /// per key: [score, time] — skill (+1 / −2) and error (+1 per miss), both fading
    private func scores(_ name: String) -> [String: [Double]] {
        defaults.dictionary(forKey: key(name)) as? [String: [Double]] ?? [:]
    }

    private func bump(_ name: String, _ k: Character, by delta: Double) {
        var all = scores(name)
        let t = now().timeIntervalSince1970
        let old = all[String(k)].map { PracticePlan.decayed($0[0], from: $0[1], to: t) } ?? 0
        all[String(k)] = [old + delta, t]
        defaults.set(all, forKey: key(name))
    }

    private func current(_ name: String) -> [Character: Double] {
        let t = now().timeIntervalSince1970
        var out: [Character: Double] = [:]
        for (k, v) in scores(name) where v.count == 2 {
            if let c = k.first { out[c] = PracticePlan.decayed(v[0], from: v[1], to: t) }
        }
        return out
    }

    /// Per-key skill (right +1, wrong −2, fading).
    var skill: [Character: Double] { current("skill") }
    /// Per-key error score (fading), for 弱點.
    var errors: [Character: Double] { current("errors") }

    // MARK: daily goal

    private static let dayFormat: DateFormatter = {
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.dateFormat = "yyyy-MM-dd"
        return f
    }()

    private func day(_ d: Date) -> String { Self.dayFormat.string(from: d) }

    private var today: (day: String, seconds: Double) {
        let d = day(now())
        return defaults.string(forKey: "practice-day") == d ? (d, defaults.double(forKey: "practice-day-seconds")) : (d, 0)
    }

    /// Days in a row the 3 minutes were reached (today counts once reached; a missed day ends it).
    var dayStreak: Int {
        guard let last = defaults.string(forKey: "practice-goal-day") else { return 0 }
        let yesterday = day(now().addingTimeInterval(-86400))
        return last == day(now()) || last == yesterday ? defaults.integer(forKey: "practice-goal-streak") : 0
    }

    var goalReachedToday: Bool { defaults.string(forKey: "practice-goal-day") == day(now()) }

    private func addPracticeTime(_ s: Double) {
        let t = today
        let total = t.seconds + s
        defaults.set(t.day, forKey: "practice-day")
        defaults.set(total, forKey: "practice-day-seconds")
        todaySeconds = total
        if total >= PracticePlan.dailyGoalSeconds && !goalReachedToday {
            let yesterday = day(now().addingTimeInterval(-86400))
            let streak = defaults.string(forKey: "practice-goal-day") == yesterday ? defaults.integer(forKey: "practice-goal-streak") + 1 : 1
            defaults.set(streak, forKey: "practice-goal-streak")
            defaults.set(t.day, forKey: "practice-goal-day")
            notice = streak > 1 ? "今天的 3 分鐘完成！已經連續 \(streak) 天。" : "今天的 3 分鐘完成！明天再來，累積連續天數。"
        }
    }

    // MARK: items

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
        level = min(max(1, defaults.integer(forKey: key("level"))), unlockedLevel)
        // misses counted before 0.1.4: start them as error scores that fade from now
        if let old = defaults.dictionary(forKey: "practice-miss-\(scheme)") as? [String: Int] {
            let t = now().timeIntervalSince1970
            var e = scores("errors")
            for (k, n) in old where e[k] == nil { e[k] = [Double(n), t] }
            defaults.set(e, forKey: key("errors"))
            defaults.removeObject(forKey: "practice-miss-\(scheme)")
        }
        sessionBest = defaults.integer(forKey: key("best-speed"))
        next()
    }

    func choose(level l: Int) {
        level = min(max(1, l), unlockedLevel)
        defaults.set(level, forKey: key("level"))
        notice = ""
        next()
    }

    var openFinals: Set<String> { PracticePlan.unlocked(rankedFinals, level: level) }

    private func fits(_ reading: String) -> Bool {
        let open = openFinals
        return PracticePlan.finals(ofReading: reading).allSatisfy { open.contains($0) }
    }

    func next() {
        if !notice.hasPrefix("解鎖") && !notice.hasPrefix("今天") && !notice.hasPrefix("新紀錄") { notice = "" }
        var pool: [((String, String), Double)]
        switch mode {
        case .levels:
            // the finals this level adds come up more often
            let fresh = Set(PracticePlan.newFinals(rankedFinals, level: level))
            pool = chars.filter { fits($0.1) }.map { e in
                (e, PracticePlan.finals(ofReading: e.1).contains { fresh.contains($0) } ? 3 : 1)
            }
        case .words:
            pool = words.filter { fits($0.1) }.map { ($0, 1) }
            if pool.count < 10 { pool = words.map { ($0, 1) } }
        case .weak:
            let m = errors.filter { $0.value > 0.2 }
            if m.isEmpty {
                notice = "最近沒有打錯的鍵，先練關卡；打錯的鍵會記在這裡（一陣子沒錯就會淡掉）。"
                pool = chars.prefix(300).map { ($0, 1) }
            } else {
                // characters whose keys were missed most (recent misses weigh more)
                pool = chars.prefix(1500).compactMap { e -> ((String, String), Double)? in
                    guard let d = start(e.0, e.1) else { return nil }
                    let w = d.reduce(0.0) { $0 + $1.keys.reduce(0.0) { $0 + (m[$1] ?? 0) } }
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
            var r = Double.random(in: 0..<total)
            let e = pool.first { r -= $0.1; return r < 0 }?.0 ?? pool[0].0
            if e.0 == itemText && pool.count > 1 { continue }
            guard let d = start(e.0, e.1) else { continue }
            item = d
            itemText = e.0
            pos = 0; typed = 0; missed = false
            itemKeys = 0; itemGood = 0
            marks = [:]
            return
        }
    }

    // MARK: typing

    private var sessionBest = 0

    /// A key from the keyboard; always swallowed so the keyboard itself never changes.
    func press(_ action: KeyAction) -> Bool {
        let c: Character
        switch action {
        case .char(let ch): c = ch
        case .space: c = " "
        default: return true
        }
        guard pos < item.count, let v = c.unicodeScalars.first?.value else { return true }
        let t = now()
        if let l = lastPress {
            let dt = min(t.timeIntervalSince(l), 3)
            activeTime += dt
            addPracticeTime(dt)
        }
        lastPress = t
        let r = zsp_drill_press(v)
        if r == 0 { return true }
        keys += 1
        itemKeys += 1
        if r < 0 {
            missed = true
            let want = Character(UnicodeScalar(UInt32(-r)) ?? " ")
            bump("skill", want, by: -2)
            bump("errors", want, by: 1)
            marks = [want: Palette.right, c: Palette.wrong]
            shake += 1
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [weak self] in
                guard let self, self.marks[c] == Palette.wrong, c != want else { return }
                self.marks[c] = nil
            }
            return true
        }
        good += 1
        itemGood += 1
        bump("skill", c, by: 1)
        marks = [:]
        switch r {
        case 1: typed += 1
        case 2: pos += 1; typed = 0; done += 1
        default:
            pos += 1; typed = 0; done += 1
            streak = missed ? 0 : streak + 1
            if streak > best { defaults.set(streak, forKey: "practice-best") }
            finishItem()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.26) { [weak self] in self?.next() }
        }
        return true
    }

    private func finishItem() {
        if mode == .levels {
            var r = levelResults
            r.append((itemKeys, itemGood))
            levelResults = r
            if PracticePlan.passed(r) && level == unlockedLevel && level < levelCount {
                unlockedLevel = level + 1
                let fresh = PracticePlan.newFinals(rankedFinals, level: level + 1)
                level += 1
                defaults.set(level, forKey: key("level"))
                notice = "解鎖第 \(level) 關！新韻母：\(fresh.joined(separator: " "))"
            }
        }
        // a record against the user's own best only, once the speed means something
        if done >= 20 && activeTime > 30 {
            let speed = Int((Double(done) / (activeTime / 60)).rounded())
            if speed > sessionBest {
                if sessionBest > 0 && !notice.hasPrefix("解鎖") { notice = "新紀錄：每分鐘 \(speed) 字（之前最快 \(sessionBest)）" }
                sessionBest = speed
                defaults.set(speed, forKey: key("best-speed"))
            }
        }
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
        let record = sessionBest > 0 ? "（最快 \(sessionBest)）" : ""
        return "速度 \(speed)\(record) · 正確率 \(acc) · 連對 \(streak)"
    }

    var levelLine: String {
        let r = levelResults.suffix(PracticePlan.questionsToPass)
        let k = r.reduce(0) { $0 + $1.keys }, g = r.reduce(0) { $0 + $1.good }
        let acc = k > 0 ? "\(Int((Double(g) * 100 / Double(k)).rounded()))%" : "—"
        if level < unlockedLevel || level == levelCount && PracticePlan.passed(Array(r)) {
            return "已過關 · 最近 \(r.count) 題正確率 \(acc)"
        }
        return "過關：\(min(r.count, PracticePlan.questionsToPass))/\(PracticePlan.questionsToPass) 題 · 正確率 \(acc)（要 90%）"
    }

    var newFinalsLine: String {
        "這關的韻母：" + PracticePlan.newFinals(rankedFinals, level: level).joined(separator: " ")
    }

    /// The three weakest keys that have been practised.
    var weakKeys: String {
        skill.filter { $0.value < 3 && $0.key != " " }.sorted { $0.value < $1.value }.prefix(3)
            .map { String($0.key).uppercased() }.joined(separator: " ")
    }

    var dailyLine: String {
        let s = Int(min(todaySeconds, PracticePlan.dailyGoalSeconds))
        let streak = dayStreak
        return "今天 \(s / 60):\(String(format: "%02d", s % 60)) / 3:00" + (streak > 0 ? " · 連續 \(streak) 天" : "")
    }
}

struct PracticeScreen: View {
    @StateObject private var model = PracticeModel()
    @State private var offset: CGFloat = 0
    @State private var keyboardHeight = KeyboardView.preferredHeight(for: UITraitCollection.current,
                                                                       zhuyin: ZspEngine.currentScheme == "zhuyin")

    var body: some View {
        VStack(spacing: 0) {
            Picker("模式", selection: $model.mode) {
                ForEach(PracticeModel.Mode.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal)
            .padding(.top)
            .onChange(of: model.mode) { _ in model.next() }

            VStack(spacing: 4) {
                if model.mode == .levels {
                    HStack {
                        Menu {
                            ForEach(1...model.unlockedLevel, id: \.self) { l in
                                Button("第 \(l) 關") { model.choose(level: l) }
                            }
                        } label: {
                            Label("第 \(model.level) 關（共 \(model.levelCount) 關）", systemImage: "chevron.down")
                                .font(.subheadline.bold())
                        }
                        Spacer()
                        Text(model.levelLine).font(.caption).foregroundStyle(.secondary)
                    }
                    Text(model.newFinalsLine).font(.caption).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                HStack {
                    ProgressView(value: min(model.todaySeconds, PracticePlan.dailyGoalSeconds), total: PracticePlan.dailyGoalSeconds)
                        .tint(Color(Palette.final))
                    Text(model.dailyLine).font(.caption).foregroundStyle(.secondary).fixedSize()
                }
                .accessibilityElement(children: .combine)
            }
            .padding(.horizontal)
            .padding(.top, 8)

            if !model.notice.isEmpty {
                Text(model.notice).font(.footnote).foregroundStyle(.secondary).padding(.horizontal).padding(.top, 4)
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
            Text(model.statsLine).font(.footnote).foregroundStyle(.secondary).padding(.top, 6)
            Group {
                if model.weakKeys.isEmpty {
                    Text("剛開始會比較慢，每天練 3 分鐘，約一兩週就順手。")
                } else {
                    Text("還不熟的鍵：\(model.weakKeys)")
                }
            }
            .font(.caption).foregroundStyle(.secondary).padding(.vertical, 6)
            PracticeKeyboard(model: model, height: $keyboardHeight)
                .frame(height: keyboardHeight)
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
    @Binding var height: CGFloat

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
        KeyFeedback.reload()
        v.marks = model.marks
        v.practiceAwaitingFinal = model.typed > 0
        let h = v.preferredHeight
        if abs(h - height) > 0.5 { DispatchQueue.main.async { height = h } }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    final class Coordinator { var scheme = "" }
}
