// What each key does, independent of UIKit, so the app preview and tests can drive it too.
import Foundation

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
}

extension KeyboardHost {
    var textBeforeCursor: String? { nil }
    var textAfterCursor: String? { nil }
    func moveCursor(by offset: Int) {}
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
}

enum KeyboardLayer: Equatable {
    case letters
    case symbols
}

final class KeyboardLogic {
    weak var host: KeyboardHost?
    let composer = Composer()

    private(set) var chinese = true
    private(set) var layer: KeyboardLayer = .letters
    private(set) var shift = false
    private(set) var candidates: [String] = []
    /// what the last clear took, while it can still be put back
    private(set) var cleared: String?
    /// the cleared text was after the cursor
    private(set) var clearedAfter = false
    private var clearGeneration = 0
    static let undoSeconds: Double = 5

    /// Called after every key so the view can redraw (candidates, labels, mode).
    var onChange: (() -> Void)?

    private static let fullWidth: [Character: String] = [
        ",": "，", ".": "。", "?": "？", "!": "！", ":": "：", ";": "；", "(": "（", ")": "）",
        "[": "「", "]": "」", "\\": "、", "~": "～",
    ]

    func tap(_ action: KeyAction) {
        // anything else typed ends the chance to undo a clear
        switch action {
        case .undoClear, .shift, .layer: break
        default: cleared = nil
        }
        switch action {
        case .char(let c):
            typeChar(c)
        case .backspace:
            if composer.isComposing {
                composer.backspace()
                refreshComposition()
            } else {
                host?.deleteBackward()
            }
        case .space:
            // 注音: space is the first tone while the last syllable has none
            if !composer.isComposing { host?.insert(" ") } else if composer.input(" ") { refreshComposition() } else { commit() }
        case .enter:
            if composer.isComposing { commit() } else { host?.insert("\n") }
        case .shift:
            shift.toggle()
        case .toggleLanguage:
            if composer.isComposing { commit() }
            chinese.toggle()
            shift = false
        case .layer(let l):
            layer = l
        case .clear(let after):
            clear(after: after)
        case .undoClear:
            undoClear()
        case .paste(let text):
            if composer.isComposing { commit() }
            host?.insert(text)
        case .candidate(let i):
            if let text = composer.select(i) {
                host?.commitMarked(text)
                candidates = []
            } else {
                refreshComposition()
            }
        }
        onChange?()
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
            host?.insert(p)
        } else {
            host?.insert(String(c))
        }
    }

    private func clear(after: Bool) {
        guard !composer.isComposing, let host,
              let text = after ? host.textAfterCursor : host.textBeforeCursor, !text.isEmpty else { return }
        if after { host.moveCursor(by: text.utf16.count) }
        for _ in text { host.deleteBackward() }
        cleared = text
        clearedAfter = after
        clearGeneration += 1
        let generation = clearGeneration
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.undoSeconds) { [weak self] in
            guard let self, self.clearGeneration == generation, self.cleared != nil else { return }
            self.cleared = nil
            self.onChange?()
        }
    }

    private func undoClear() {
        guard let text = cleared else { return }
        host?.insert(text)
        // text from after the cursor goes back with the cursor in front of it
        if clearedAfter { host?.moveCursor(by: -text.utf16.count) }
        cleared = nil
    }

    private func commit() {
        host?.commitMarked(composer.commit())
        candidates = []
    }

    private func refreshComposition() {
        if composer.isComposing {
            host?.setMarked(composer.preedit)
            candidates = composer.candidates()
        } else {
            host?.commitMarked("")
            candidates = []
        }
    }

    /// The scheme may have changed in the other process; drop any half-typed input.
    func reset() {
        if composer.isComposing {
            composer.cancel()
            host?.commitMarked("")
        }
        candidates = []
        onChange?()
    }
}
