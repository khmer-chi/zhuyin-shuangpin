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

    /// Called after every key so the view can redraw (candidates, labels, mode).
    var onChange: (() -> Void)?

    private static let fullWidth: [Character: String] = [
        ",": "，", ".": "。", "?": "？", "!": "！", ":": "：", ";": "；", "(": "（", ")": "）",
        "[": "「", "]": "」", "\\": "、", "~": "～",
    ]

    func tap(_ action: KeyAction) {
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
