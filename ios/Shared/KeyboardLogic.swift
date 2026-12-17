// What each key does, independent of UIKit, so the app preview and tests can drive it too.
import Foundation
import UIKit

/// Where typed text goes: the keyboard extension's textDocumentProxy, or a preview.
protocol KeyboardHost: AnyObject {
    /// Show `text` as the in-progress (underlined) composition.
    func setMarked(_ text: String)
    /// Replace the composition with `text` and finish it ("" just clears it).
    func commitMarked(_ text: String)
    /// Insert plain text (nothing is being composed).
    func insert(_ text: String)
    func deleteBackward()
    /// Text around the cursor, as much as the host gives (iOS: often just the current paragraph).
    var textBeforeCursor: String? { get }
    var textAfterCursor: String? { get }
    /// Move the cursor by UTF-16 units (negative: left).
    func moveCursor(by offset: Int)
    /// What the return key does in the field being typed in (搜尋, 傳送…).
    var returnKeyType: UIReturnKeyType? { get }
    /// 成對括號 makes sense in this field (not in passwords, URLs, email addresses).
    var allowsPairs: Bool { get }
}

extension KeyboardHost {
    var textBeforeCursor: String? { nil }
    var textAfterCursor: String? { nil }
    func moveCursor(by offset: Int) {}
    var returnKeyType: UIReturnKeyType? { nil }
    var allowsPairs: Bool { true }
}

enum KeyAction: Equatable {
    case char(Character)
    case backspace
    case space
    case enter
    case shift
    case toggleLanguage
    case layer(KeyboardLayer)
    case candidate(Int)
    /// clear the text before (false) or after (true) the cursor
    case clear(after: Bool)
    /// put back what the last clear took, for a few seconds after it
    case undoClear
    /// type this text (from the 📋 panel)
    case paste(String)
    /// a symbol key that types more than one character, or a punctuation from the bar
    /// (「「」」 and 「（）」 there: the pair, see typeSymbol)
    case symbol(String)
    /// 雙拼 ↔ 注音（大千）
    case toggleScheme
}

enum KeyboardLayer: Equatable {
    case letters
    /// 123
    case symbols
    /// #+=
    case symbols2
}

final class KeyboardLogic {
    weak var host: KeyboardHost?
    let composer = Composer()

    private(set) var chinese = true
    private(set) var layer: KeyboardLayer = .letters
    private(set) var shift = false
    private(set) var candidates: [String] = []
    /// per candidate: "s" sentence, "l" learned word, "w" other
    private(set) var candidateKinds: [Character] = []
    /// what the last clear took, while it can still be put back
    private(set) var cleared: String?
    /// the cleared text was after the cursor
    private(set) var clearedAfter = false
    /// the text around the cursor right after the clear: typing after it keeps undo possible
    /// as long as the text is still that plus what was typed
    private var clearedAnchorBefore = ""
    private var clearedAnchorAfter = ""
    private var clearGeneration = 0
    static let undoSeconds: Double = 10
    /// on 123 / #+=: a punctuation was typed, so space goes back to the letters (as on iOS)
    private var symbolTyped = false

    /// 成對括號 (Prefs.pairBrackets, read again when the keyboard appears)
    var pairBrackets = Prefs.pairBrackets
    /// the pair just inserted, cursor still between: delete takes both
    private var freshPair: (open: String, close: String)?
    /// What follows the cursor by our own count, while the host's context may still lag behind
    /// our moves (adjustTextPosition is asynchronous). nil: ask the host.
    private var countedAfter: String?
    private var countedAt: Double = 0
    /// the host's context is trusted again this long after our last key
    static let contextLag: Double = 0.5
    var clock: () -> Double = { ProcessInfo.processInfo.systemUptime } // test hook

    /// Called after every key so the view can redraw (candidates, labels, mode).
    var onChange: (() -> Void)?

    static let fullWidth: [Character: String] = [
        ",": "，", ".": "。", "?": "？", "!": "！", ":": "：", ";": "；", "(": "（", ")": "）",
        "[": "「", "]": "」", "\\": "、", "~": "～",
    ]

    func tap(_ action: KeyAction) {
        // a new clear replaces the one to undo; typing keeps it (see canUndoClear)
        if case .clear = action { cleared = nil }
        if !contextMayLag { countedAfter = nil }
        let fresh = freshPair
        switch action {
        case .layer, .shift: break
        default: freshPair = nil
        }
        switch action {
        case .char(let c):
            typeChar(c)
        case .backspace:
            if composer.isComposing {
                composer.backspace()
                refreshComposition()
            } else if let fresh, deletePair(fresh) {
                // both gone
            } else {
                host?.deleteBackward()
            }
        case .space:
            // 注音: space is the first tone while the last syllable has none
            if !composer.isComposing { host?.insert(" ") } else if composer.input(" ") { refreshComposition() } else { commit() }
            if layer != .letters && symbolTyped { layer = .letters }
        case .enter:
            if composer.isComposing {
                commit()
            } else {
                host?.insert("\n")
                countedAfter = nil // it may have sent the text and emptied the field
            }
        case .shift:
            shift.toggle()
        case .toggleLanguage:
            if composer.isComposing { commit() }
            chinese.toggle()
            shift = false
        case .layer(let l):
            layer = l
            symbolTyped = false
        case .clear(let after):
            clear(after: after)
        case .undoClear:
            undoClear()
        case .paste(let text):
            if composer.isComposing { commit() }
            host?.insert(text)
        case .symbol(let text):
            if composer.isComposing { commit() }
            typeSymbol(text)
            let open = String(text.prefix(1))
            afterSymbol(Self.pairs[open] != nil ? open : text)
        case .toggleScheme:
            toggleScheme()
        case .candidate(let i):
            if let text = composer.select(i) {
                host?.commitMarked(text)
                candidates = []
                candidateKinds = []
            } else {
                refreshComposition()
            }
        }
        if countedAfter != nil { countedAt = clock() }
        onChange?()
    }

    // MARK: 成對括號

    static let pairs = ["「": "」", "『": "』", "（": "）", "《": "》"]
    /// A pair goes in only before nothing, white space or one of these (not in front of words).
    private static let pairBefore = Set("，。！？、；：」』）》】〉〕…—,.!?;:)]}")

    /// The bar shows 「」 and （） as one key each, and brackets come in pairs.
    var pairsActive: Bool { pairBrackets && chinese && host?.allowsPairs == true }

    private var contextMayLag: Bool { clock() - countedAt < Self.contextLag }

    /// Type a punctuation (nothing is being composed): an opening bracket brings its closing
    /// one, a closing one already there is stepped past. "「」" (the bar's key) does either.
    private func typeSymbol(_ text: String) {
        guard let host, pairsActive else { host?.insert(text); return }
        let after = countedAfter ?? host.textAfterCursor ?? ""
        let open = String(text.prefix(1))
        let close = Self.pairs[open]
        let isPairKey = close.map { text == open + $0 } ?? false
        if let next = after.first, isPairKey ? String(next) == close : Self.pairs.values.contains(text) && String(next) == text {
            host.moveCursor(by: 1)
            count(after: String(after.dropFirst()))
        } else if let close, after.first.map({ $0.isWhitespace || Self.pairBefore.contains($0) }) ?? true {
            host.insert(open + close)
            host.moveCursor(by: -1)
            freshPair = (open, close)
            count(after: close + after)
        } else {
            host.insert(isPairKey ? open : text)
        }
    }

    private func count(after: String) {
        countedAfter = after
        countedAt = clock()
    }

    /// Delete right after inserting a pair. False if the cursor isn't between the two any more.
    private func deletePair(_ pair: (open: String, close: String)) -> Bool {
        guard let host else { return false }
        if countedAfter == nil {
            guard host.textBeforeCursor?.hasSuffix(pair.open) == true,
                  host.textAfterCursor?.hasPrefix(pair.close) == true else { return false }
        }
        let after = countedAfter ?? host.textAfterCursor ?? ""
        host.moveCursor(by: 1)
        host.deleteBackward()
        host.deleteBackward()
        count(after: String(after.dropFirst()))
        return true
    }

    /// The cursor was moved, or another field is being typed in.
    func forgetPair() {
        freshPair = nil
        countedAfter = nil
    }

    /// The host says its text or cursor changed: our own keys do that too, but soon after them.
    func hostTextChanged() {
        if !contextMayLag { forgetPair() }
    }

    /// On 123 / #+=, after a punctuation: Chinese punctuation goes straight back to the letters
    /// (the next thing is Chinese again); otherwise the next space does, as on iOS.
    private func afterSymbol(_ typed: String) {
        guard layer != .letters, let c = typed.first, !c.isNumber else { return }
        if chinese && Self.backToLetters.contains(typed) {
            layer = .letters
            symbolTyped = false
        } else {
            symbolTyped = true
        }
    }

    /// Chinese punctuation that ends the trip to 123
    static let backToLetters: Set<String> = ["，", "。", "？", "！", "：", "；", "、", "「", "」", "『", "』", "（", "）", "《", "》", "……", "——"]

    // MARK: 雙拼 ↔ 注音（大千）

    var isZhuyinScheme: Bool { ZspEngine.currentScheme == "zhuyin" }

    /// 注音（大千） and back to the 雙拼 scheme used before. Takes effect at once (the core
    /// also saves it to settings.json for the other process).
    func toggleScheme() {
        if composer.isComposing { commit() }
        let current = ZspEngine.currentScheme
        if current == "zhuyin" {
            ZspEngine.setScheme(Prefs.shuangpinScheme)
        } else {
            Prefs.shuangpinScheme = current
            ZspEngine.setScheme("zhuyin")
        }
        layer = .letters
        chinese = true
        candidates = []
        candidateKinds = []
    }

    /// Forget the learned candidate `i` (long press 「忘記這個詞」). Returns the word if forgotten.
    func forgetCandidate(_ i: Int) -> String? {
        guard i < candidates.count else { return nil }
        let word = candidates[i]
        guard LearnedWords.forgetCandidate(composer, index: i, word: word) else { return nil }
        refreshComposition()
        onChange?()
        return word
    }

    private func typeChar(_ c: Character) {
        if chinese && layer == .letters && c.isLetter {
            let lower = Character(c.lowercased())
            if composer.input(lower) {
                refreshComposition()
            }
            return
        }
        // 注音 layout: digits and , . / ; - are symbols or tones too
        if chinese && layer == .letters && ZspEngine.isSchemeKey(c) && composer.input(c) {
            refreshComposition()
            return
        }
        // anything else ends the composition first
        if composer.isComposing { commit() }
        if c.isLetter {
            host?.insert(shift ? c.uppercased() : String(c))
            shift = false
        } else if chinese, let p = Self.fullWidth[c] {
            typeSymbol(p)
            afterSymbol(p)
        } else {
            host?.insert(String(c))
            afterSymbol(String(c))
        }
    }

    private func clear(after: Bool) {
        guard !composer.isComposing, let host,
              let text = after ? host.textAfterCursor : host.textBeforeCursor, !text.isEmpty else { return }
        countedAfter = nil
        if after { host.moveCursor(by: text.utf16.count) }
        for _ in text { host.deleteBackward() }
        cleared = text
        clearedAfter = after
        clearedAnchorBefore = host.textBeforeCursor ?? ""
        clearedAnchorAfter = host.textAfterCursor ?? ""
        clearGeneration += 1
        let generation = clearGeneration
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.undoSeconds) { [weak self] in
            guard let self, self.clearGeneration == generation, self.cleared != nil else { return }
            self.cleared = nil
            self.onChange?()
        }
    }

    /// What was typed since the clear, if the text is still what the clear left plus that
    /// (else putting the cleared text back could land in the wrong place). `closing`: the
    /// closing brackets that 成對括號 put after the cursor since.
    private var typedSinceClear: (typed: String, closing: String)? {
        guard cleared != nil, !composer.isComposing, let host else { return nil }
        let before = host.textBeforeCursor ?? "", after = host.textAfterCursor ?? ""
        guard after.hasSuffix(clearedAnchorAfter), before.hasPrefix(clearedAnchorBefore) else { return nil }
        let closing = String(after.dropLast(clearedAnchorAfter.count))
        guard closing.isEmpty || pairBrackets && closing.allSatisfy({ Self.pairs.values.contains(String($0)) }) else { return nil }
        return (String(before.dropFirst(clearedAnchorBefore.count)), closing)
    }

    /// 「已清除 N 字・復原」 can be offered: within the time, and the text allows it.
    var canUndoClear: Bool { typedSinceClear != nil }

    private func undoClear() {
        guard let text = cleared, let (typed, closing) = typedSinceClear, let host else { cleared = nil; return }
        countedAfter = nil
        if clearedAfter {
            // text from after the cursor goes back with the cursor in front of it
            if !closing.isEmpty { host.moveCursor(by: closing.utf16.count) }
            host.insert(text)
            host.moveCursor(by: -(text + closing).utf16.count)
        } else {
            // text from before the cursor goes back in front of what was typed since
            host.moveCursor(by: -typed.utf16.count)
            host.insert(text)
            host.moveCursor(by: typed.utf16.count)
        }
        cleared = nil
    }

    private func commit() {
        let text = composer.commit() // even without a host (practice)
        host?.commitMarked(text)
        candidates = []
        candidateKinds = []
    }

    private func refreshComposition() {
        if composer.isComposing {
            host?.setMarked(composer.preedit)
            candidates = composer.candidates()
            let kinds = composer.candidateKinds()
            candidateKinds = kinds.count == candidates.count ? kinds : Array(repeating: "w", count: candidates.count)
        } else {
            host?.commitMarked("")
            candidates = []
            candidateKinds = []
        }
    }

    /// Keys the composition can't take next (shown faded): only right after a first key.
    func rejectedKeys(among keys: String) -> Set<Character> {
        guard chinese, layer == .letters, composer.awaitingFinal else { return [] }
        return Set(keys).subtracting(composer.acceptedKeys(keys))
    }

    /// The scheme may have changed in the other process; drop any half-typed input.
    func reset() {
        if composer.isComposing {
            composer.cancel()
            host?.commitMarked("")
        }
        candidates = []
        candidateKinds = []
        onChange?()
    }
}
