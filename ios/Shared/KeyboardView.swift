// The keyboard itself: candidate bar + keys labelled with the scheme's Zhuyin.
// Used by the keyboard extension and by the app's preview screen.
import UIKit

enum Palette {
    static func dyn(_ light: UInt32, _ dark: UInt32) -> UIColor {
        UIColor { $0.userInterfaceStyle == .dark ? UIColor(hex: dark) : UIColor(hex: light) }
    }
    static let board = dyn(0xD3D5DB, 0x2B2B2D)
    static let key = dyn(0xFFFFFF, 0x6A6A6E)
    static let special = dyn(0xAEB3BE, 0x464649)
    static let keyShadow = dyn(0x898A8D, 0x000000)
    static let ink = dyn(0x1D1C1A, 0xF2F2F2)
    static let muted = dyn(0x6B665D, 0xB8B8BC)
    static let initial = dyn(0xC8402C, 0xFF7A61)   // vermilion: 聲母
    static let final = dyn(0x2F6FB0, 0x7FB6F0)     // blue: 韻母
    static let bar = dyn(0xD3D5DB, 0x2B2B2D)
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
    /// Practice highlight over the normal key colour.
    var mark: UIColor? { didSet { paintFace() } }
    private func paintFace() { face.backgroundColor = mark ?? (isSpecial ? Palette.special : Palette.key) }

    init(action: KeyAction) {
        self.action = action
        super.init(frame: .zero)
        face.isUserInteractionEnabled = false
        face.layer.cornerRadius = 5
        face.layer.shadowColor = Palette.keyShadow.cgColor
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
        // two finals on one key (ㄧㄥ/ㄨㄞ) must fit whole on a narrow phone key
        main.minimumScaleFactor = 0.3
        main.lineBreakMode = .byClipping
        corner.textAlignment = .left
        corner.font = .systemFont(ofSize: 10, weight: .medium)
        corner.textColor = Palette.muted
        sub.font = .systemFont(ofSize: 9, weight: .medium)
        sub.textColor = Palette.final
        isAccessibilityElement = true
        accessibilityTraits = .keyboardKey
    }

    required init?(coder: NSCoder) { fatalError() }

    /// Plain key (English letters, symbols, special keys).
    func setPlain(_ text: String, size: CGFloat = 22) {
        corner.text = nil
        sub.text = nil
        main.text = text
        main.font = .systemFont(ofSize: size, weight: .regular)
        main.textColor = Palette.ink
        accessibilityLabel = text
    }

    /// Letter key in Chinese mode.
    /// One Zhuyin symbol (or tone mark) per key, as on a phone Zhuyin keyboard.
    func setSymbol(_ sym: String, initial: Bool, tone: Bool) {
        corner.text = ""
        sub.text = ""
        main.text = sym
        main.font = .systemFont(ofSize: tone ? 26 : 21, weight: initial ? .semibold : .regular)
        main.textColor = tone ? Palette.ink : initial ? Palette.initial : Palette.final
        accessibilityLabel = sym
    }

    /// Only what the next key types: the finals after a first key (`awaitingFinal`),
    /// otherwise the initials, or (smaller, muted) the first symbols of syllables without
    /// an initial that start here (自然碼 w → ㄨ).
    func setZhuyin(letter: Character, labels: KeyLabels, awaitingFinal: Bool) {
        corner.text = String(letter).uppercased()
        sub.text = ""
        if awaitingFinal {
            main.text = labels.finals.joined(separator: "/")
            main.font = .systemFont(ofSize: 18, weight: .regular)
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
        face.frame = bounds.insetBy(dx: 3, dy: 5)
        let f = face.bounds
        corner.frame = CGRect(x: 4, y: 2, width: f.width - 8, height: 12)
        if sub.text?.isEmpty ?? true {
            main.frame = f.insetBy(dx: 2, dy: 2)
        } else {
            main.frame = CGRect(x: 2, y: f.height * 0.18, width: f.width - 4, height: f.height * 0.48)
            sub.frame = CGRect(x: 1, y: f.height * 0.64, width: f.width - 2, height: f.height * 0.3)
        }
    }
}

final class KeyboardView: UIView {
    let logic: KeyboardLogic
    /// The globe key, sent to the extension's handleInputModeList (rebuilt keys are re-wired).
    private(set) var globeKey: KeyCap?
    weak var globeTarget: UIInputViewController?
    var showsGlobe = true { didSet { if showsGlobe != oldValue { rebuild() } } }
    /// Gets every key first; return true to swallow it (the practice screen).
    var onKey: ((KeyAction) -> Bool)?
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

    private let bar = UIScrollView()
    private let barStack = UIStackView()
    private let hint = UILabel()
    /// ⇤ 清前 / 清後 ⇥ at the end of the bar while nothing is being typed; the one pressed turns into ↶ 復原
    private let clearBefore = UIButton(type: .system)
    private let clearAfter = UIButton(type: .system)
    /// practice has no text to clear
    var showsClearKeys = true { didSet { refreshClearKeys(); setNeedsLayout() } }
    private static let clearKeyWidth: CGFloat = 64
    /// 📋: the 剪貼簿 / 常用語 panel, shown over the keys
    private let clipKey = UIButton(type: .system)
    private static let clipKeyWidth: CGFloat = 48
    private lazy var clipPanel = ClipPanel(logic: logic)
    private var keys: [[KeyCap]] = []
    private var repeatTimer: Timer?

    static let barHeight: CGFloat = 44
    static func rowHeight(for traits: UITraitCollection) -> CGFloat {
        traits.userInterfaceIdiom == .pad ? 64 : 52
    }

    init(logic: KeyboardLogic) {
        self.logic = logic
        super.init(frame: .zero)
        backgroundColor = Palette.board
        bar.showsHorizontalScrollIndicator = false
        bar.backgroundColor = Palette.bar
        barStack.axis = .horizontal
        barStack.spacing = 4
        bar.addSubview(barStack)
        addSubview(bar)
        hint.font = .systemFont(ofSize: 13)
        hint.textColor = Palette.muted
        hint.text = "注音雙拼：每個字兩鍵，聲母＋韻母"
        bar.addSubview(hint)
        for (b, after) in [(clearBefore, false), (clearAfter, true)] {
            b.backgroundColor = Palette.special
            b.tintColor = Palette.ink
            b.titleLabel?.font = .systemFont(ofSize: 15)
            b.tag = after ? 1 : 0
            b.addTarget(self, action: #selector(clearTap(_:)), for: .touchUpInside)
            addSubview(b)
        }
        clipKey.backgroundColor = Palette.special
        clipKey.setTitle("📋", for: .normal)
        clipKey.titleLabel?.font = .systemFont(ofSize: 18)
        clipKey.accessibilityLabel = "剪貼簿與常用語"
        clipKey.addTarget(self, action: #selector(clipTap), for: .touchUpInside)
        addSubview(clipKey)
        clipPanel.isHidden = true
        clipPanel.onClose = { [weak self] in self?.clipPanel.isHidden = true }
        addSubview(clipPanel)
        logic.onChange = { [weak self] in self?.refresh() }
        rebuild()
    }

    required init?(coder: NSCoder) { fatalError() }

    /// 注音 layout: Zhuyin symbols on the digits and , . / ; - too (a fifth row)
    private var zhuyinLayout: Bool { SchemeLabels.labels(for: ZspEngine.currentScheme)["1"] != nil }

    var preferredHeight: CGFloat {
        Self.barHeight + CGFloat(zhuyinLayout ? 5 : 4) * Self.rowHeight(for: traitCollection) + 6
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

    private func symbolRows() -> [[Character]] {
        [Array("1234567890"), Array(",.?!:;()[]"), Array("\\~-/@")]
    }

    /// Rebuild the key views (layer, language or scheme changed).
    func rebuild() {
        keys.flatMap { $0 }.forEach { $0.removeFromSuperview() }
        keys = []
        let rows = logic.layer == .letters ? letterRows() : symbolRows()
        let chineseZhuyin = logic.layer == .letters && logic.chinese && zhuyinLayout
        for (i, row) in rows.enumerated() {
            var caps = row.map { KeyCap(action: .char($0)) }
            if i == rows.count - 1 {
                if !chineseZhuyin { // no capitals in Chinese 注音, and no room
                    let left = KeyCap(action: logic.layer == .letters ? .shift : .layer(.letters))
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
            } else if let t = globeTarget {
                cap.addTarget(t, action: #selector(UIInputViewController.handleInputModeList(from:with:)), for: .allTouchEvents)
            }
            if cap.action == .backspace {
                cap.addTarget(self, action: #selector(backspaceDown), for: .touchDown)
                cap.addTarget(self, action: #selector(stopRepeat), for: [.touchUpInside, .touchUpOutside, .touchCancel])
            }
        }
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

    /// Redraw labels and candidates.
    func refresh() {
        let labels = SchemeLabels.labels(for: ZspEngine.currentScheme)
        for cap in keys.flatMap({ $0 }) {
            switch cap.action {
            case .char(let c):
                if logic.layer == .letters && logic.chinese && zhuyinLayout, let l = labels[c],
                   l.initials.count + l.finals.count == 1 {
                    let sym = (l.initials + l.finals)[0]
                    cap.setSymbol(sym, initial: !l.initials.isEmpty, tone: "ˉˊˇˋ˙".contains(sym))
                } else if logic.layer == .letters && logic.chinese && (c.isLetter || labels[c] != nil) {
                    cap.setZhuyin(letter: c, labels: labels[c] ?? KeyLabels(),
                                  awaitingFinal: practiceAwaitingFinal ?? logic.composer.awaitingFinal)
                } else if c.isLetter {
                    cap.setPlain(logic.shift ? c.uppercased() : String(c))
                } else {
                    let full: [Character: String] = [",": "，", ".": "。", "?": "？", "!": "！", ":": "：", ";": "；",
                                                      "(": "（", ")": "）", "[": "「", "]": "」", "\\": "、", "~": "～"]
                    cap.setPlain(logic.chinese ? (full[c] ?? String(c)) : String(c), size: 20)
                }
            case .backspace: cap.setPlain("⌫", size: 18)
            case .shift: cap.setPlain(logic.shift ? "⇪" : "⇧", size: 18)
            case .space: cap.setPlain(logic.chinese ? "空白" : "space", size: 15)
            case .enter: cap.setPlain(logic.candidates.isEmpty ? "換行" : "確定", size: 15)
            case .toggleLanguage: cap.setPlain(logic.chinese ? "中" : "英", size: 17)
            case .layer(let l): cap.setPlain(l == .symbols ? "123" : "ㄅㄆㄇ", size: l == .symbols ? 15 : 13)
            case .candidate, .clear, .undoClear, .paste: break
            }
            if cap === globeKey { cap.setPlain("🌐", size: 18) }
        }
        // shift does nothing in Chinese letters (no capitals there)
        for cap in keys.flatMap({ $0 }) where cap.action == .shift {
            cap.isEnabled = !logic.chinese
            cap.alpha = logic.chinese ? 0.4 : 1
        }
        refreshCandidates()
    }

    private func refreshCandidates() {
        barStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        hint.isHidden = !logic.candidates.isEmpty
        for (i, c) in logic.candidates.enumerated() {
            var cfg = UIButton.Configuration.plain()
            var title = AttributedString(c)
            title.font = .systemFont(ofSize: 20)
            cfg.attributedTitle = title
            cfg.baseForegroundColor = i == 0 ? Palette.initial : Palette.ink
            cfg.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 10, bottom: 0, trailing: 10)
            // a long sentence (the first candidate) keeps the other words in view: its
            // beginning gives way, the end just typed stays
            cfg.titleLineBreakMode = .byTruncatingHead
            let b = UIButton(configuration: cfg)
            if i == 0 {
                b.widthAnchor.constraint(lessThanOrEqualToConstant: max(bounds.width, 320) * 0.6).isActive = true
            }
            b.tag = i
            b.addTarget(self, action: #selector(candidateTap(_:)), for: .touchUpInside)
            barStack.addArrangedSubview(b)
        }
        bar.contentOffset = .zero
        refreshClearKeys()
        setNeedsLayout()
    }

    private var clearKeysShown: Bool { showsClearKeys && logic.candidates.isEmpty && logic.host != nil }

    private func refreshClearKeys() {
        let undo = logic.cleared != nil
        clearBefore.setTitle(undo ? "↶ 復原" : "⇤ 清前", for: .normal)
        clearAfter.setTitle(undo ? "↶ 復原" : "清後 ⇥", for: .normal)
        clearBefore.accessibilityLabel = undo ? "復原剛才清除的文字" : "清除游標前的文字"
        clearAfter.accessibilityLabel = undo ? "復原剛才清除的文字" : "清除游標後的文字"
        // the other key keeps its place (hidden), so ↶ stays under the finger
        clearBefore.isHidden = !clearKeysShown || (undo && logic.clearedAfter)
        clearAfter.isHidden = !clearKeysShown || (undo && !logic.clearedAfter)
        clipKey.isHidden = !clearKeysShown
        if !clearKeysShown { clipPanel.isHidden = true }
    }

    @objc private func clipTap() {
        UIDevice.current.playInputClick()
        if clipPanel.isHidden {
            clipPanel.isHidden = false
            bringSubviewToFront(clipPanel)
            clipPanel.reload()
        } else {
            clipPanel.isHidden = true
        }
    }

    /// Back to the keys, e.g. when the keyboard appears again.
    func closeClipPanel() { clipPanel.isHidden = true }

    @objc private func clearTap(_ sender: UIButton) {
        UIDevice.current.playInputClick()
        logic.tap(logic.cleared != nil ? .undoClear : .clear(after: sender.tag == 1))
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let w = bounds.width
        let clearW = clearKeysShown ? Self.clearKeyWidth * 2 + Self.clipKeyWidth + 2 : 0
        bar.frame = CGRect(x: 0, y: 0, width: w, height: Self.barHeight)
        hint.frame = CGRect(x: 12, y: 0, width: w - 24 - clearW, height: Self.barHeight)
        clipKey.frame = CGRect(x: w - Self.clipKeyWidth, y: 0, width: Self.clipKeyWidth, height: Self.barHeight)
        let clearEnd = w - Self.clipKeyWidth - 1
        clearAfter.frame = CGRect(x: clearEnd - Self.clearKeyWidth, y: 0, width: Self.clearKeyWidth, height: Self.barHeight)
        clearBefore.frame = CGRect(x: clearEnd - Self.clearKeyWidth * 2 - 1, y: 0, width: Self.clearKeyWidth, height: Self.barHeight)
        clipPanel.frame = CGRect(x: 0, y: Self.barHeight, width: w, height: max(0, bounds.height - Self.barHeight))
        let size = barStack.systemLayoutSizeFitting(CGSize(width: 0, height: Self.barHeight))
        barStack.frame = CGRect(x: 6, y: 0, width: max(size.width, 1), height: Self.barHeight)
        bar.contentSize = CGSize(width: size.width + 12, height: Self.barHeight)

        let rowH = Self.rowHeight(for: traitCollection)
        let side: CGFloat = 3
        // columns: 10, or 11 for the 注音 rows (1234567890-)
        let cols = CGFloat(max(10, keys.dropLast().map { $0.filter { !$0.isSpecial }.count }.max() ?? 10))
        let unit = (w - side * 2) / cols
        var y = Self.barHeight + 3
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

    // MARK: actions

    @objc private func keyUp(_ sender: KeyCap) {
        if sender.action == .backspace { return } // handled on touch down
        if onKey?(sender.action) == true { return }
        let before = (logic.layer, logic.chinese)
        logic.tap(sender.action)
        if before != (logic.layer, logic.chinese) { rebuild() }
    }

    @objc private func candidateTap(_ sender: UIButton) {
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
