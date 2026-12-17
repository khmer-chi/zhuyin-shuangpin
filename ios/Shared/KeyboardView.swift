// The keyboard itself: candidate bar + keys labelled with the scheme's Zhuyin.
// Used by the keyboard extension and by the app's preview screen.
import UIKit

enum Palette {
    static func dyn(_ light: UInt32, _ dark: UInt32) -> UIColor {
        UIColor { $0.userInterfaceStyle == .dark ? UIColor(hex: dark) : UIColor(hex: light) }
    }
    // dark keys are darker than iOS's own so the coloured Zhuyin keeps ≥ 4.5:1 contrast
    static let board = dyn(0xD3D5DB, 0x1F1F21)
    static let key = dyn(0xFFFFFF, 0x4A4A4E)
    static let special = dyn(0xAEB3BE, 0x343437)
    static let keyShadow = dyn(0x898A8D, 0x000000)
    static let ink = dyn(0x1D1C1A, 0xF2F2F2)
    static let muted = dyn(0x6B665D, 0xC4C4C8)
    static let initial = dyn(0xC8402C, 0xFFA592)   // vermilion: 聲母
    static let final = dyn(0x2F6FB0, 0xA8CEF7)     // blue: 韻母
    static let bar = dyn(0xD3D5DB, 0x1F1F21)
    static let right = dyn(0xBFE3C4, 0x2E6B3A)     // practice: the key to press
    static let wrong = dyn(0xF4B9AE, 0x8A3326)     // practice: the key just pressed wrongly
}

extension UIColor {
    convenience init(hex: UInt32) {
        self.init(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                  blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
    }
}

/// One key: small letter in the corner, the 聲母 big, the 韻母 small underneath.
final class KeyCap: UIControl {
    let action: KeyAction
    private let corner = UILabel()
    private let main = UILabel()
    private let sub = UILabel()
    private let face = UIView()
    var isSpecial = false { didSet { paintFace() } }
    /// shift that is on: drawn like a letter key
    var isOn = false { didSet { paintFace() } }
    /// Practice highlight over the normal key colour.
    var mark: UIColor? { didSet { paintFace() } }
    /// Can't follow what's typed (after a first key): drawn faded.
    var isDimmed = false { didSet { if isDimmed != oldValue { paintDim() } } }
    private func paintFace() { face.backgroundColor = mark ?? (isSpecial && !isOn ? Palette.special : Palette.key) }
    private func paintDim() {
        let a: CGFloat = isDimmed ? 0.28 : 1
        main.alpha = a
        corner.alpha = a
        sub.alpha = a
    }

    /// What the preview bubble shows (letters and symbols only).
    var previewText: String? {
        switch action {
        case .char, .symbol: return main.text
        default: return nil
        }
    }

    init(action: KeyAction) {
        self.action = action
        super.init(frame: .zero)
        face.isUserInteractionEnabled = false
        face.layer.cornerRadius = 5
        face.layer.shadowOffset = CGSize(width: 0, height: 1)
        face.layer.shadowOpacity = 0.35
        face.layer.shadowRadius = 0
        face.backgroundColor = Palette.key
        addSubview(face)
        for l in [corner, main, sub] {
            l.isUserInteractionEnabled = false
            l.textAlignment = .center
            l.adjustsFontSizeToFitWidth = true
            l.minimumScaleFactor = 0.5
            face.addSubview(l)
        }
        main.lineBreakMode = .byClipping
        corner.textAlignment = .left
        corner.font = .systemFont(ofSize: 10, weight: .medium)
        corner.textColor = Palette.muted
        sub.font = .systemFont(ofSize: 9, weight: .medium)
        sub.textColor = Palette.final
        isAccessibilityElement = true
        accessibilityTraits = .keyboardKey
        paintShadow()
    }

    required init?(coder: NSCoder) { fatalError() }

    /// CGColor doesn't follow dark mode by itself.
    private func paintShadow() {
        face.layer.shadowColor = Palette.keyShadow.resolvedColor(with: traitCollection).cgColor
    }

    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        if previous?.userInterfaceStyle != traitCollection.userInterfaceStyle { paintShadow() }
    }

    private var isPad: Bool { traitCollection.userInterfaceIdiom == .pad }

    /// Plain key (English letters, symbols, special keys).
    func setPlain(_ text: String, size: CGFloat = 22, label: String? = nil) {
        corner.text = nil
        sub.text = nil
        main.text = text
        main.numberOfLines = 1
        main.minimumScaleFactor = 0.5
        main.font = .systemFont(ofSize: size, weight: .regular)
        main.textColor = Palette.ink
        accessibilityLabel = label ?? text
        setNeedsLayout()
    }

    /// Letter key in Chinese mode.
    /// One Zhuyin symbol (or tone mark) per key, as on a phone Zhuyin keyboard.
    func setSymbol(_ sym: String, initial: Bool, tone: Bool) {
        corner.text = ""
        sub.text = ""
        main.text = sym
        main.numberOfLines = 1
        main.minimumScaleFactor = 0.5
        main.font = .systemFont(ofSize: tone ? 26 : 21, weight: initial ? .semibold : .regular)
        main.textColor = tone ? Palette.ink : initial ? Palette.initial : Palette.final
        accessibilityLabel = Self.toneNames[sym] ?? sym
        setNeedsLayout()
    }

    private static let toneNames = ["ˉ": "一聲", "ˊ": "二聲", "ˇ": "三聲", "ˋ": "四聲", "˙": "輕聲"]

    /// Only what the next key types: the finals after a first key (`awaitingFinal`),
    /// otherwise the initials, or (smaller, muted) the first symbols of syllables without
    /// an initial that start here (自然碼 w → ㄨ).
    func setZhuyin(letter: Character, labels: KeyLabels, awaitingFinal: Bool) {
        corner.text = String(letter).uppercased()
        sub.text = ""
        main.numberOfLines = 1
        main.minimumScaleFactor = 0.5
        if awaitingFinal {
            // two finals on one key (ㄧㄥ/ㄨㄞ): one per line, both readable
            let f = labels.finals
            main.numberOfLines = max(1, f.count)
            main.text = f.joined(separator: "\n")
            main.font = .systemFont(ofSize: f.count > 1 ? (isPad ? 17 : 13) : (isPad ? 22 : 18), weight: .regular)
            main.minimumScaleFactor = 0.8
            main.textColor = Palette.final
        } else if !labels.initials.isEmpty {
            main.text = labels.initials.joined()
            main.font = .systemFont(ofSize: 22, weight: .semibold)
            main.textColor = Palette.initial
        } else {
            main.text = labels.zero.joined()
            main.font = .systemFont(ofSize: 15, weight: .regular)
            main.textColor = Palette.muted
        }
        setNeedsLayout()
        accessibilityLabel = "\(letter) \(labels.initials.joined()) \(labels.finals.joined(separator: " "))"
    }

    override var isHighlighted: Bool {
        didSet { face.alpha = isHighlighted ? 0.55 : 1 }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        face.frame = bounds.insetBy(dx: 3, dy: bounds.height < 44 ? 3 : 5)
        let f = face.bounds
        corner.frame = CGRect(x: 4, y: 2, width: f.width - 8, height: 12)
        if main.numberOfLines > 1 {
            // below the corner letter
            main.frame = CGRect(x: 1, y: 10, width: f.width - 2, height: f.height - 11)
        } else if sub.text?.isEmpty ?? true {
            main.frame = f.insetBy(dx: 2, dy: 2)
        } else {
            main.frame = CGRect(x: 2, y: f.height * 0.18, width: f.width - 4, height: f.height * 0.48)
            sub.frame = CGRect(x: 1, y: f.height * 0.64, width: f.width - 2, height: f.height * 0.3)
        }
    }
}

/// The enlarged key above the finger.
private final class KeyPopup: UIView {
    let label = UILabel()
    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = Palette.key
        layer.cornerRadius = 8
        layer.shadowOpacity = 0.3
        layer.shadowRadius = 3
        layer.shadowOffset = CGSize(width: 0, height: 1)
        isUserInteractionEnabled = false
        label.textAlignment = .center
        label.numberOfLines = 0
        label.adjustsFontSizeToFitWidth = true
        label.minimumScaleFactor = 0.5
        addSubview(label)
    }
    required init?(coder: NSCoder) { fatalError() }
    override func layoutSubviews() {
        super.layoutSubviews()
        label.frame = bounds.insetBy(dx: 3, dy: 3)
        layer.shadowColor = Palette.keyShadow.resolvedColor(with: traitCollection).cgColor
    }
}

final class KeyboardView: UIView, UIInputViewAudioFeedback {
    let logic: KeyboardLogic
    /// The globe key, sent to the extension's handleInputModeList (rebuilt keys are re-wired).
    private(set) var globeKey: KeyCap?
    weak var globeTarget: UIInputViewController?
    var showsGlobe = true { didSet { if showsGlobe != oldValue { rebuild() } } }
    /// Gets every key first; return true to swallow it (the practice screen).
    var onKey: ((KeyAction) -> Bool)?
    /// The keyboard wants another height (雙拼 ↔ 注音 changes the number of rows).
    var onPreferredHeightChange: ((CGFloat) -> Void)?
    /// Practice drives the keys itself: true while a character's first key is in.
    /// nil = follow the typing session.
    var practiceAwaitingFinal: Bool? { didSet { if practiceAwaitingFinal != oldValue { refresh() } } }
    /// Keys to highlight (practice): key character → colour; " " is the space bar.
    var marks: [Character: UIColor] = [:] { didSet { paintMarks() } }
    /// Text shown in the candidate bar while there are no candidates.
    var hintText: String {
        get { hint.text ?? "" }
        set { hint.text = newValue }
    }

    var enableInputClicksWhenVisible: Bool { true }

    private let bar = UIScrollView()
    private let barStack = UIStackView()
    private let hint = UILabel()
    /// 清前 / 清後 at the end of the bar while nothing is being typed: long press clears
    private let clearBefore = UIButton(type: .system)
    private let clearAfter = UIButton(type: .system)
    /// 「已清除 N 字・復原」 in the bar, for a while after a clear
    private let undoBanner = UIButton(type: .system)
    /// short notices in the bar (「長按清除」, 「已忘記…」)
    private let toast = UILabel()
    private var toastGeneration = 0
    /// practice has no text to clear
    var showsClearKeys = true { didSet { refreshClearKeys(); setNeedsLayout() } }
    private static let clearKeyWidth: CGFloat = 56
    /// space between 清後 and 📋 so the one isn't hit for the other
    private static let clipGap: CGFloat = 12
    /// 📋: the 剪貼簿 / 常用語 panel, shown over the keys
    private let clipKey = UIButton(type: .system)
    private static let clipKeyWidth: CGFloat = 46
    private lazy var clipPanel = ClipPanel(logic: logic)
    /// ⌄ under the candidates: all of them in a grid over the keys
    private let expandKey = UIButton(type: .system)
    private static let expandKeyWidth: CGFloat = 44
    private let grid = UIScrollView()
    private var gridShown = false
    /// long press on a learned word: 「忘記這個詞／取消」 over the bar
    private let forgetMenu = UIView()
    private let forgetLabel = UILabel()
    private var forgetIndex: Int?
    private let popup = KeyPopup()
    private var keys: [[KeyCap]] = []
    private var repeatTimer: Timer?
    /// when the candidates last went away: a tap meant for them mustn't clear or open 📋
    private var candidatesGoneAt = Date.distantPast
    private var hadCandidates = false
    private var barPressAt = Date.distantPast
    private static let guardSeconds: TimeInterval = 0.3
    /// keys that can't follow what's typed
    private var rejected: Set<Character> = []

    static let barHeight: CGFloat = 44
    static func barHeight(for traits: UITraitCollection) -> CGFloat {
        isLandscapePhone(traits) ? 38 : barHeight
    }
    static func rowHeight(for traits: UITraitCollection) -> CGFloat {
        if traits.userInterfaceIdiom == .pad { return 64 }
        return isLandscapePhone(traits) ? 38 : 52
    }
    private static func isLandscapePhone(_ t: UITraitCollection) -> Bool {
        t.userInterfaceIdiom == .phone && t.verticalSizeClass == .compact
    }
    private var barH: CGFloat { Self.barHeight(for: traitCollection) }

    init(logic: KeyboardLogic) {
        self.logic = logic
        super.init(frame: .zero)
        backgroundColor = Palette.board
        bar.showsHorizontalScrollIndicator = false
        bar.backgroundColor = Palette.bar
        barStack.axis = .horizontal
        barStack.alignment = .center
        barStack.spacing = 4
        bar.addSubview(barStack)
        addSubview(bar)
        hint.font = .systemFont(ofSize: 13)
        hint.textColor = Palette.muted
        hint.text = "注音雙拼：每個字兩鍵，聲母＋韻母"
        addSubview(hint)
        for (b, after) in [(clearBefore, false), (clearAfter, true)] {
            b.backgroundColor = Palette.special
            b.tintColor = Palette.ink
            b.titleLabel?.font = .systemFont(ofSize: 15)
            b.layer.cornerRadius = 6
            b.tag = after ? 1 : 0
            b.setTitle(after ? "清後" : "清前", for: .normal)
            b.accessibilityLabel = after ? "清除游標後的文字" : "清除游標前的文字"
            b.accessibilityHint = "長按清除"
            b.addTarget(self, action: #selector(barPressDown), for: .touchDown)
            b.addTarget(self, action: #selector(clearShortTap(_:)), for: .touchUpInside)
            let lp = UILongPressGestureRecognizer(target: self, action: #selector(clearLongPress(_:)))
            lp.minimumPressDuration = 0.45
            b.addGestureRecognizer(lp)
            addSubview(b)
        }
        undoBanner.backgroundColor = Palette.key
        undoBanner.tintColor = Palette.initial
        undoBanner.layer.cornerRadius = 6
        undoBanner.titleLabel?.font = .systemFont(ofSize: 15, weight: .medium)
        undoBanner.addTarget(self, action: #selector(undoTap), for: .touchUpInside)
        addSubview(undoBanner)
        toast.font = .systemFont(ofSize: 14, weight: .medium)
        toast.textColor = Palette.ink
        toast.backgroundColor = Palette.bar
        toast.textAlignment = .center
        toast.isHidden = true
        addSubview(toast)
        clipKey.backgroundColor = Palette.special
        clipKey.layer.cornerRadius = 6
        clipKey.setTitle("📋", for: .normal)
        clipKey.titleLabel?.font = .systemFont(ofSize: 18)
        clipKey.accessibilityLabel = "剪貼簿與常用語"
        clipKey.addTarget(self, action: #selector(barPressDown), for: .touchDown)
        clipKey.addTarget(self, action: #selector(clipTap), for: .touchUpInside)
        addSubview(clipKey)
        expandKey.setTitle("⌄", for: .normal)
        expandKey.titleLabel?.font = .systemFont(ofSize: 22)
        expandKey.tintColor = Palette.ink
        expandKey.backgroundColor = Palette.bar
        expandKey.accessibilityLabel = "展開所有候選字"
        expandKey.addTarget(self, action: #selector(expandTap), for: .touchUpInside)
        addSubview(expandKey)
        grid.backgroundColor = Palette.board
        grid.isHidden = true
        addSubview(grid)
        clipPanel.isHidden = true
        clipPanel.onClose = { [weak self] in self?.clipPanel.isHidden = true }
        addSubview(clipPanel)
        setUpForgetMenu()
        popup.isHidden = true
        addSubview(popup)
        logic.onChange = { [weak self] in self?.refresh() }
        rebuild()
    }

    required init?(coder: NSCoder) { fatalError() }

    /// 注音 layout: Zhuyin symbols on the digits and , . / ; - too (a fifth row)
    private var zhuyinLayout: Bool { SchemeLabels.labels(for: ZspEngine.currentScheme)["1"] != nil }

    var preferredHeight: CGFloat {
        Self.preferredHeight(for: traitCollection, zhuyin: zhuyinLayout)
    }

    static func preferredHeight(for traits: UITraitCollection, zhuyin: Bool) -> CGFloat {
        barHeight(for: traits) + CGFloat(zhuyin ? 5 : 4) * rowHeight(for: traits) + 6
    }

    // MARK: layout of keys

    private func letterRows() -> [[Character]] {
        if zhuyinLayout {
            // like a Zhuyin keyboard; in English the digit row stays so the height doesn't jump
            return logic.chinese
                ? [Array("1234567890-"), Array("qwertyuiop，"), Array("asdfghjkl;。"), Array("zxcvbnm,./")]
                : [Array("1234567890"), Array("qwertyuiop"), Array("asdfghjkl"), Array("zxcvbnm")]
        }
        var rows: [[Character]] = [Array("qwertyuiop"), Array("asdfghjkl"), Array("zxcvbnm")]
        // 微軟雙拼 puts ㄧㄥ on ;
        if logic.chinese && SchemeLabels.labels(for: ZspEngine.currentScheme)[";"] != nil {
            rows[1].append(";")
        }
        return rows
    }

    private func symbolRows() -> [[KeyAction]] {
        if logic.layer == .symbols2 {
            return [
                ["【", "】", "{", "}", "#", "%", "^", "*", "+", "="],
                ["_", "|", "<", ">", "《", "》", "$", "&", "『", "』"],
                ["……", "——", "·", "※", "°", "¥", "€"],
            ].map { $0.map { KeyAction.symbol($0) } }
        }
        return [Array("1234567890"), Array(",.?!:;()[]"), Array("\\~-/@'\"")].map { $0.map { KeyAction.char($0) } }
    }

    /// Rebuild the key views (layer, language or scheme changed).
    func rebuild() {
        keys.flatMap { $0 }.forEach { $0.removeFromSuperview() }
        keys = []
        let rows: [[KeyAction]] = logic.layer == .letters ? letterRows().map { $0.map { .char($0) } } : symbolRows()
        let chineseZhuyin = logic.layer == .letters && logic.chinese && zhuyinLayout
        for (i, row) in rows.enumerated() {
            var caps = row.map { KeyCap(action: $0) }
            if i == rows.count - 1 {
                if !chineseZhuyin { // no capitals in Chinese 注音, and no room
                    let left: KeyCap
                    switch logic.layer {
                    case .letters: left = KeyCap(action: .shift)
                    case .symbols: left = KeyCap(action: .layer(.symbols2))
                    case .symbols2: left = KeyCap(action: .layer(.symbols))
                    }
                    left.isSpecial = true
                    caps.insert(left, at: 0)
                }
                let del = KeyCap(action: .backspace)
                del.isSpecial = true
                caps.append(del)
            }
            keys.append(caps)
        }
        var bottom: [KeyCap] = []
        let layerKey = KeyCap(action: .layer(logic.layer == .letters ? .symbols : .letters))
        bottom.append(layerKey)
        if showsGlobe {
            let g = KeyCap(action: .toggleLanguage) // placeholder action; the extension overrides the target
            globeKey = g
            bottom.append(g)
        } else {
            globeKey = nil
        }
        bottom.append(KeyCap(action: .toggleLanguage))
        bottom.append(KeyCap(action: .space))
        bottom.append(KeyCap(action: .enter))
        bottom.forEach { $0.isSpecial = $0.action != .space }
        keys.append(bottom)

        for cap in keys.flatMap({ $0 }) {
            addSubview(cap)
            if cap !== globeKey {
                cap.addTarget(self, action: #selector(keyUp(_:)), for: .touchUpInside)
                cap.addTarget(self, action: #selector(keyDown(_:)), for: .touchDown)
                cap.addTarget(self, action: #selector(keyLeft), for: [.touchUpInside, .touchUpOutside, .touchCancel, .touchDragExit])
            } else if let t = globeTarget {
                cap.addTarget(t, action: #selector(UIInputViewController.handleInputModeList(from:with:)), for: .allTouchEvents)
            }
            if cap.action == .backspace {
                cap.addTarget(self, action: #selector(backspaceDown), for: .touchDown)
                cap.addTarget(self, action: #selector(stopRepeat), for: [.touchUpInside, .touchUpOutside, .touchCancel])
            }
        }
        bringSubviewToFront(grid)
        bringSubviewToFront(clipPanel)
        bringSubviewToFront(popup)
        refresh()
        paintMarks()
        setNeedsLayout()
    }

    private func paintMarks() {
        for cap in keys.flatMap({ $0 }) {
            switch cap.action {
            case .char(let c): cap.mark = marks[c]
            case .space: cap.mark = marks[" "]
            default: cap.mark = nil
            }
        }
    }

    private static let returnTitles: [UIReturnKeyType: String] = [
        .search: "搜尋", .google: "搜尋", .yahoo: "搜尋", .send: "傳送", .go: "前往", .next: "下一個",
        .done: "完成", .join: "加入", .route: "路線", .continue: "繼續", .emergencyCall: "緊急電話",
    ]

    /// Redraw labels and candidates.
    func refresh() {
        let labels = SchemeLabels.labels(for: ZspEngine.currentScheme)
        let awaiting = practiceAwaitingFinal ?? logic.composer.awaitingFinal
        let chineseLetters = logic.layer == .letters && logic.chinese
        for cap in keys.flatMap({ $0 }) {
            switch cap.action {
            case .char(let c):
                if chineseLetters && zhuyinLayout, let l = labels[c], l.initials.count + l.finals.count == 1 {
                    let sym = (l.initials + l.finals)[0]
                    cap.setSymbol(sym, initial: !l.initials.isEmpty, tone: "ˉˊˇˋ˙".contains(sym))
                } else if chineseLetters && (c.isLetter || labels[c] != nil) {
                    cap.setZhuyin(letter: c, labels: labels[c] ?? KeyLabels(), awaitingFinal: awaiting)
                } else if c.isLetter {
                    cap.setPlain(logic.shift ? c.uppercased() : String(c))
                } else {
                    let shown = logic.chinese ? (KeyboardLogic.fullWidth[c] ?? String(c)) : String(c)
                    cap.setPlain(shown, size: 20, label: Self.symbolNames[shown])
                }
            case .symbol(let t):
                cap.setPlain(t == "……" ? "…" : t == "——" ? "—" : t, size: 20, label: Self.symbolNames[t])
            case .backspace: cap.setPlain("⌫", size: 18, label: "刪除")
            case .shift:
                // no caps lock: ⇧ always, on = drawn like a letter key
                cap.setPlain("⇧", size: 18, label: "Shift")
                cap.isOn = logic.shift
                cap.accessibilityValue = logic.shift ? "開" : "關"
            case .space: cap.setPlain(logic.chinese ? "空白" : "space", size: 15, label: "空白")
            case .enter:
                let title = logic.candidates.isEmpty
                    ? (logic.host?.returnKeyType.flatMap { Self.returnTitles[$0] } ?? "換行") : "確定"
                cap.setPlain(title, size: 15)
            case .toggleLanguage:
                cap.setPlain(logic.chinese ? "中" : "英", size: 17, label: logic.chinese ? "切換為英文" : "切換為中文")
            case .layer(let l):
                switch l {
                case .symbols:
                    // the 123 key, or (on #+=) back to 123
                    cap.setPlain("123", size: 15, label: logic.layer == .symbols2 ? "數字與標點" : "數字與符號")
                case .symbols2: cap.setPlain("#+=", size: 15, label: "更多符號")
                case .letters:
                    cap.setPlain(logic.chinese ? "ㄅㄆㄇ" : "ABC", size: logic.chinese ? 13 : 15,
                                 label: logic.chinese ? "注音" : "英文字母")
                }
            case .candidate, .clear, .undoClear, .paste, .toggleScheme: break
            }
            if cap === globeKey { cap.setPlain("🌐", size: 18, label: "換下一個鍵盤") }
        }
        // shift does nothing in Chinese letters (no capitals there)
        for cap in keys.flatMap({ $0 }) where cap.action == .shift {
            cap.isEnabled = !logic.chinese
            cap.alpha = logic.chinese ? 0.4 : 1
        }
        // after a first key: fade the keys that can't make a syllable with it
        rejected = practiceAwaitingFinal == nil && chineseLetters && !zhuyinLayout
            ? logic.rejectedKeys(among: Self.letterKeys) : []
        for cap in keys.flatMap({ $0 }) {
            if case .char(let c) = cap.action { cap.isDimmed = rejected.contains(c) } else { cap.isDimmed = false }
        }
        refreshCandidates()
    }

    private static let letterKeys = "abcdefghijklmnopqrstuvwxyz;"

    private static let symbolNames: [String: String] = [
        "，": "逗號", "。": "句號", "？": "問號", "！": "驚嘆號", "：": "冒號", "；": "分號", "、": "頓號",
        "「": "上引號", "」": "下引號", "『": "上雙引號", "』": "下雙引號", "（": "左括號", "）": "右括號",
        "「」": "一對引號", "（）": "一對括號",
        "《": "左書名號", "》": "右書名號", "……": "刪節號", "——": "破折號", "～": "波浪號",
    ]

    // MARK: candidate bar

    /// Nothing is being typed in a real text field: punctuation, 清前 / 清後, 📋.
    private var idleBar: Bool { showsClearKeys && logic.candidates.isEmpty && logic.host != nil }

    private func refreshCandidates() {
        if hadCandidates && logic.candidates.isEmpty { candidatesGoneAt = Date() }
        hadCandidates = !logic.candidates.isEmpty
        barStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        hint.isHidden = !logic.candidates.isEmpty || idleBar
        if idleBar {
            addIdleItems()
        } else {
            for (i, c) in logic.candidates.enumerated() {
                let kind = i < logic.candidateKinds.count ? logic.candidateKinds[i] : "w"
                barStack.addArrangedSubview(candidateButton(c, index: i, kind: kind, inGrid: false))
                if kind == "s" && logic.candidates.count > 1 {
                    let line = UIView()
                    line.backgroundColor = Palette.muted.withAlphaComponent(0.5)
                    line.widthAnchor.constraint(equalToConstant: 1).isActive = true
                    line.heightAnchor.constraint(equalToConstant: 22).isActive = true
                    barStack.addArrangedSubview(line)
                }
            }
        }
        if logic.candidates.isEmpty { setGrid(false) } else if gridShown { fillGrid() }
        if logic.candidates.isEmpty { hideForgetMenu() }
        bar.contentOffset = .zero
        refreshClearKeys()
        setNeedsLayout()
    }

    private func addIdleItems() {
        // 雙拼 ↔ 注音（大千）
        var cfg = UIButton.Configuration.plain()
        var t = AttributedString(logic.isZhuyinScheme ? "⇄雙拼" : "⇄注音")
        t.font = .systemFont(ofSize: 14, weight: .medium)
        cfg.attributedTitle = t
        cfg.baseForegroundColor = Palette.final
        cfg.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6)
        let toggle = UIButton(configuration: cfg, primaryAction: UIAction { [weak self] _ in self?.perform(.toggleScheme) })
        toggle.accessibilityLabel = logic.isZhuyinScheme ? "切換為雙拼" : "切換為注音（大千）"
        barStack.addArrangedSubview(toggle)
        let quotes = logic.pairsActive ? ["「」", "（）"] : ["「", "」"]
        let marks = logic.chinese ? ["，", "。", "？", "！", "、"] + quotes + ["：", "；", "……"]
                                  : [",", ".", "?", "!", "'", "\"", ":", ";", "@"]
        for p in marks {
            var c = UIButton.Configuration.plain()
            var a = AttributedString(p)
            a.font = .systemFont(ofSize: 19)
            c.attributedTitle = a
            c.baseForegroundColor = Palette.ink
            c.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 7, bottom: 0, trailing: 7)
            let b = UIButton(configuration: c, primaryAction: UIAction { [weak self] _ in
                KeyFeedback.keyDown()
                self?.perform(.symbol(p))
            })
            b.accessibilityLabel = Self.symbolNames[p] ?? p
            barStack.addArrangedSubview(b)
        }
    }

    private func candidateButton(_ c: String, index i: Int, kind: Character, inGrid: Bool) -> UIButton {
        var cfg = UIButton.Configuration.plain()
        var title = AttributedString(c)
        title.font = .systemFont(ofSize: 20)
        cfg.attributedTitle = title
        cfg.baseForegroundColor = i == 0 ? Palette.initial : Palette.ink
        cfg.contentInsets = NSDirectionalEdgeInsets(top: 4, leading: 10, bottom: 4, trailing: 10)
        // a long sentence (the first candidate) keeps the other words in view: its
        // beginning gives way, the end just typed stays
        cfg.titleLineBreakMode = .byTruncatingHead
        if kind == "s" {
            // the whole sentence: framed, with 「句」 in the corner
            cfg.background.strokeColor = Palette.initial.withAlphaComponent(0.6)
            cfg.background.strokeWidth = 1
            cfg.background.cornerRadius = 6
            cfg.contentInsets.trailing = 16
        }
        let b = UIButton(configuration: cfg)
        // every candidate, not only the first: the sentence with ？ or ！ after it is as long
        if !inGrid {
            b.widthAnchor.constraint(lessThanOrEqualToConstant: max(bounds.width, 320) * 0.6).isActive = true
        }
        b.tag = i
        b.addTarget(self, action: #selector(candidateTap(_:)), for: .touchUpInside)
        let lp = UILongPressGestureRecognizer(target: self, action: #selector(candidateLongPress(_:)))
        b.addGestureRecognizer(lp)
        if kind == "s" {
            let tag = UILabel()
            tag.text = "句"
            tag.font = .systemFont(ofSize: 9, weight: .semibold)
            tag.textColor = Palette.initial
            tag.translatesAutoresizingMaskIntoConstraints = false
            b.addSubview(tag)
            NSLayoutConstraint.activate([
                tag.trailingAnchor.constraint(equalTo: b.trailingAnchor, constant: -3),
                tag.topAnchor.constraint(equalTo: b.topAnchor, constant: 2),
            ])
            b.accessibilityHint = "整句"
        } else if kind == "l" {
            // learned: a small dot (long press to forget)
            let dot = UIView()
            dot.backgroundColor = Palette.final
            dot.layer.cornerRadius = 2.5
            dot.isUserInteractionEnabled = false
            dot.translatesAutoresizingMaskIntoConstraints = false
            b.addSubview(dot)
            NSLayoutConstraint.activate([
                dot.widthAnchor.constraint(equalToConstant: 5), dot.heightAnchor.constraint(equalToConstant: 5),
                dot.trailingAnchor.constraint(equalTo: b.trailingAnchor, constant: -4),
                dot.topAnchor.constraint(equalTo: b.topAnchor, constant: 6),
            ])
            b.accessibilityHint = "學過的詞"
            b.accessibilityCustomActions = [UIAccessibilityCustomAction(name: "忘記這個詞") { [weak self] _ in
                self?.showForgetMenu(i)
                return true
            }]
        }
        return b
    }

    private func refreshClearKeys() {
        let idle = idleBar
        let undo = idle && logic.cleared != nil && logic.canUndoClear
        if let n = logic.cleared?.count, undo {
            undoBanner.setTitle("已清除 \(n) 字・復原", for: .normal)
            undoBanner.accessibilityLabel = "已清除 \(n) 字，復原"
        }
        undoBanner.isHidden = !undo
        clearBefore.isHidden = !idle
        clearAfter.isHidden = !idle
        clipKey.isHidden = !idle
        expandKey.isHidden = logic.candidates.isEmpty
        expandKey.setTitle(gridShown ? "⌃" : "⌄", for: .normal)
        expandKey.accessibilityLabel = gridShown ? "收回候選字" : "展開所有候選字"
        if !idle { clipPanel.isHidden = true }
    }

    // MARK: notices

    private func showToast(_ text: String, seconds: Double = 1.5) {
        toast.text = text
        toast.isHidden = false
        bringSubviewToFront(toast)
        toastGeneration += 1
        let g = toastGeneration
        UIAccessibility.post(notification: .announcement, argument: text)
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [weak self] in
            guard let self, self.toastGeneration == g else { return }
            self.toast.isHidden = true
        }
    }

    // MARK: forget a learned word

    private func setUpForgetMenu() {
        forgetMenu.backgroundColor = Palette.bar
        forgetMenu.isHidden = true
        forgetLabel.font = .systemFont(ofSize: 15)
        forgetLabel.textColor = Palette.ink
        forgetLabel.adjustsFontSizeToFitWidth = true
        forgetLabel.minimumScaleFactor = 0.6
        func button(_ title: String, _ color: UIColor, _ run: @escaping () -> Void) -> UIButton {
            var c = UIButton.Configuration.filled()
            c.title = title
            c.baseBackgroundColor = Palette.key
            c.baseForegroundColor = color
            c.cornerStyle = .medium
            return UIButton(configuration: c, primaryAction: UIAction { _ in run() })
        }
        let forget = button("忘記這個詞", Palette.initial) { [weak self] in self?.confirmForget() }
        let cancel = button("取消", Palette.ink) { [weak self] in self?.hideForgetMenu() }
        let stack = UIStackView(arrangedSubviews: [forgetLabel, forget, cancel])
        stack.spacing = 8
        stack.alignment = .center
        stack.translatesAutoresizingMaskIntoConstraints = false
        forgetMenu.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: forgetMenu.leadingAnchor, constant: 10),
            stack.trailingAnchor.constraint(equalTo: forgetMenu.trailingAnchor, constant: -6),
            stack.centerYAnchor.constraint(equalTo: forgetMenu.centerYAnchor),
        ])
        forgetLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        addSubview(forgetMenu)
    }

    private func showForgetMenu(_ i: Int) {
        guard i < logic.candidates.count else { return }
        forgetIndex = i
        forgetLabel.text = "「\(logic.candidates[i])」"
        forgetMenu.isHidden = false
        bringSubviewToFront(forgetMenu)
        UIAccessibility.post(notification: .layoutChanged, argument: forgetMenu)
    }

    private func hideForgetMenu() {
        forgetMenu.isHidden = true
        forgetIndex = nil
    }

    private func confirmForget() {
        guard let i = forgetIndex else { return }
        hideForgetMenu()
        if let word = logic.forgetCandidate(i) {
            showToast("已忘記「\(word)」")
        } else {
            showToast("這個詞沒辦法忘記")
        }
    }

    @objc private func candidateLongPress(_ g: UILongPressGestureRecognizer) {
        guard g.state == .began, let b = g.view as? UIButton else { return }
        let i = b.tag
        guard i < logic.candidateKinds.count, logic.candidateKinds[i] == "l" else {
            showToast("有小圓點的是學過的詞，長按可以忘記")
            return
        }
        setGrid(false)
        showForgetMenu(i)
    }

    // MARK: all candidates in a grid

    @objc private func expandTap() {
        setGrid(!gridShown)
    }

    private func setGrid(_ on: Bool) {
        let show = on && !logic.candidates.isEmpty
        guard show != gridShown || show else { return }
        gridShown = show
        grid.isHidden = !show
        if show {
            clipPanel.isHidden = true
            fillGrid()
            bringSubviewToFront(grid)
            bringSubviewToFront(popup)
        }
        refreshClearKeys()
        setNeedsLayout()
    }

    private func fillGrid() {
        grid.subviews.forEach { $0.removeFromSuperview() }
        for (i, c) in logic.candidates.enumerated() {
            let kind = i < logic.candidateKinds.count ? logic.candidateKinds[i] : "w"
            let b = candidateButton(c, index: i, kind: kind, inGrid: true)
            b.backgroundColor = Palette.key
            b.layer.cornerRadius = 6
            grid.addSubview(b)
        }
        layoutGrid()
    }

    private func layoutGrid() {
        let w = bounds.width
        var x: CGFloat = 6, y: CGFloat = 6
        let h: CGFloat = 44
        for v in grid.subviews {
            let size = v.sizeThatFits(CGSize(width: w - 12, height: h))
            let bw = min(max(size.width, 52), w - 12)
            if x + bw > w - 6 && x > 6 { x = 6; y += h + 6 }
            v.frame = CGRect(x: x, y: y, width: bw, height: h)
            x += bw + 6
        }
        grid.contentSize = CGSize(width: w, height: y + h + 6)
    }

    // MARK: 清前 / 清後 / 📋

    @objc private func barPressDown() { barPressAt = Date() }

    /// A press that started right after the candidates went away was meant for them.
    private var barPressTooSoon: Bool { barPressAt.timeIntervalSince(candidatesGoneAt) < Self.guardSeconds }

    @objc private func clearShortTap(_ sender: UIButton) {
        guard !barPressTooSoon else { return }
        showToast("長按清除")
    }

    @objc private func clearLongPress(_ g: UILongPressGestureRecognizer) {
        guard g.state == .began, let b = g.view, !barPressTooSoon else { return }
        KeyFeedback.keyDown()
        let before = logic.cleared
        logic.tap(.clear(after: b.tag == 1))
        if logic.cleared == nil || logic.cleared == before { showToast(b.tag == 1 ? "游標後沒有文字" : "游標前沒有文字") }
    }

    @objc private func undoTap() {
        KeyFeedback.keyDown()
        logic.tap(.undoClear)
    }

    @objc private func clipTap() {
        guard !barPressTooSoon else { return }
        KeyFeedback.keyDown()
        if clipPanel.isHidden {
            clipPanel.isHidden = false
            bringSubviewToFront(clipPanel)
            clipPanel.reload()
        } else {
            clipPanel.isHidden = true
        }
    }

    /// Back to the keys, e.g. when the keyboard appears again.
    func closeClipPanel() {
        clipPanel.isHidden = true
        setGrid(false)
        hideForgetMenu()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let w = bounds.width
        let barH = self.barH
        let idle = idleBar
        let clearW = idle ? Self.clearKeyWidth * 2 + Self.clipKeyWidth + Self.clipGap + 10 : 0
        let expandW = expandKey.isHidden ? 0 : Self.expandKeyWidth
        bar.frame = CGRect(x: 0, y: 0, width: w - clearW - expandW, height: barH)
        hint.frame = CGRect(x: 12, y: 0, width: w - 24 - clearW, height: barH)
        expandKey.frame = CGRect(x: w - Self.expandKeyWidth, y: 0, width: Self.expandKeyWidth, height: barH)
        let keyH = barH - 8
        clipKey.frame = CGRect(x: w - Self.clipKeyWidth - 4, y: 4, width: Self.clipKeyWidth, height: keyH)
        let clearEnd = clipKey.frame.minX - Self.clipGap
        clearAfter.frame = CGRect(x: clearEnd - Self.clearKeyWidth, y: 4, width: Self.clearKeyWidth, height: keyH)
        clearBefore.frame = CGRect(x: clearAfter.frame.minX - Self.clearKeyWidth - 4, y: 4, width: Self.clearKeyWidth, height: keyH)
        undoBanner.frame = CGRect(x: 6, y: 4, width: max(0, w - clearW - 12), height: keyH)
        toast.frame = CGRect(x: 0, y: 0, width: max(0, w - clearW), height: barH)
        forgetMenu.frame = CGRect(x: 0, y: 0, width: w, height: barH)
        let below = CGRect(x: 0, y: barH, width: w, height: max(0, bounds.height - barH))
        clipPanel.frame = below
        grid.frame = below
        if gridShown { layoutGrid() }
        let size = barStack.systemLayoutSizeFitting(CGSize(width: 0, height: barH))
        barStack.frame = CGRect(x: 6, y: 0, width: max(size.width, 1), height: barH)
        bar.contentSize = CGSize(width: size.width + 12, height: barH)

        let rowH = Self.rowHeight(for: traitCollection)
        let side: CGFloat = 3
        // columns: 10, or 11 for the 注音 rows (1234567890-)
        let cols = CGFloat(max(10, keys.dropLast().map { $0.filter { !$0.isSpecial }.count }.max() ?? 10))
        let unit = (w - side * 2) / cols
        var y = barH + 3
        for (i, row) in keys.enumerated() {
            var widths: [CGFloat]
            if i == keys.count - 1 {
                // bottom row: layer, [globe], 中英, space, enter
                let fixed: [CGFloat] = showsGlobe ? [1.3, 1.2, 1.2] : [1.3, 1.3]
                let enter: CGFloat = 2.2
                let space = cols - fixed.reduce(0, +) - enter
                widths = (fixed + [space, enter]).map { $0 * unit }
            } else if row.contains(where: { $0.isSpecial }) {
                // shift / delete share what the letters leave
                let n = CGFloat(row.filter { !$0.isSpecial }.count)
                let special = max(1, (cols - n) / CGFloat(row.filter { $0.isSpecial }.count))
                widths = row.map { $0.isSpecial ? special * unit : unit }
            } else {
                widths = Array(repeating: unit, count: row.count)
            }
            var x = side + (w - side * 2 - widths.reduce(0, +)) / 2
            for (cap, cw) in zip(row, widths) {
                cap.frame = CGRect(x: x, y: y, width: cw, height: rowH)
                x += cw
            }
            y += rowH
        }
    }

    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        setNeedsLayout()
    }

    // MARK: actions

    /// Run an action and redraw what it changed (layer, language, scheme).
    private func perform(_ action: KeyAction) {
        let scheme = ZspEngine.currentScheme
        let before = (logic.layer, logic.chinese)
        logic.tap(action)
        if scheme != ZspEngine.currentScheme {
            rebuild()
            onPreferredHeightChange?(preferredHeight)
            showToast(logic.isZhuyinScheme ? "已切換為注音（大千）" : "已切換為雙拼")
        } else if before != (logic.layer, logic.chinese) {
            rebuild()
        }
    }

    @objc private func keyDown(_ sender: KeyCap) {
        KeyFeedback.keyDown()
        guard KeyFeedback.previewOn, traitCollection.userInterfaceIdiom == .phone,
              let text = sender.previewText, !text.isEmpty else { return }
        let f = sender.frame.insetBy(dx: 3, dy: 0)
        let pw = max(f.width + 12, 44), ph = f.height + 4
        popup.frame = CGRect(x: min(max(0, f.midX - pw / 2), bounds.width - pw), y: max(0, f.minY - ph + 6), width: pw, height: ph)
        popup.label.text = text
        popup.label.textColor = sender.isDimmed ? Palette.muted : Palette.ink
        popup.label.font = .systemFont(ofSize: text.count > 2 ? 18 : 28)
        popup.isHidden = false
        bringSubviewToFront(popup)
    }

    @objc private func keyLeft() { popup.isHidden = true }

    @objc private func keyUp(_ sender: KeyCap) {
        if sender.action == .backspace { return } // handled on touch down
        if onKey?(sender.action) == true { return }
        if case .char(let c) = sender.action, rejected.contains(c) {
            KeyFeedback.rejected()
            return
        }
        hideForgetMenu()
        perform(sender.action)
    }

    @objc private func candidateTap(_ sender: UIButton) {
        hideForgetMenu()
        logic.tap(.candidate(sender.tag))
    }

    @objc private func backspaceDown() {
        if onKey?(.backspace) == true { return }
        logic.tap(.backspace)
        repeatTimer?.invalidate()
        repeatTimer = Timer.scheduledTimer(withTimeInterval: 0.45, repeats: false) { [weak self] _ in
            self?.repeatTimer = Timer.scheduledTimer(withTimeInterval: 0.08, repeats: true) { _ in
                self?.logic.tap(.backspace)
            }
        }
    }

    @objc private func stopRepeat() {
        repeatTimer?.invalidate()
        repeatTimer = nil
    }
}
