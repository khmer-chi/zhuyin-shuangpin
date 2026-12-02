import Cocoa
import InputMethodKit

private let noRange = NSRange(location: NSNotFound, length: NSNotFound)
private let fullWidth: [Character: String] = [
    ",": "，", ".": "。", "?": "？", "!": "！", ":": "：", ";": "；", "(": "（", ")": "）",
    "[": "「", "]": "」", "{": "『", "}": "』", "\\": "、", "<": "《", ">": "》", "~": "～",
]

/// Take ownership of a string returned by the Rust core.
private func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
    guard let p else { return nil }
    defer { zsp_string_free(p) }
    return String(cString: p)
}

@objc(ZSPInputController)
class ZSPInputController: IMKInputController {
    private let session = zsp_session_new()
    private var candidates: [String] = []

    deinit { zsp_session_free(session) }

    private var composing: Bool { zsp_session_is_composing(session) != 0 }

    override func recognizedEvents(_ sender: Any!) -> Int {
        Int(NSEvent.EventTypeMask.keyDown.rawValue)
    }

    override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
        guard let event, event.type == .keyDown, let client = sender as? IMKTextInput else { return false }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags.contains(.command) || flags.contains(.control) || flags.contains(.option) {
            if composing { commit(client) }
            return false
        }

        switch event.keyCode {
        case 51:  // delete
            guard composing else { return false }
            zsp_session_backspace(session)
            update(client)
            return true
        case 53:  // escape
            guard composing else { return false }
            zsp_session_cancel(session)
            update(client)
            return true
        case 36, 76:  // return commits the Chinese text; Shift+Return sends the typed letters
            guard composing else { return false }
            if flags.contains(.shift) {
                insert(take(zsp_session_commit_raw(session)) ?? "", client)
            } else {
                commit(client)
            }
            return true
        case 49:  // space: commit the best conversion
            guard composing else { return false }
            commit(client)
            return true
        case 123, 124, 125, 126:  // arrows move the candidate highlight
            guard composing else { return false }
            candidatesWindow.interpretKeyEvents([event])
            return true
        default:
            break
        }

        guard let chars = event.characters, chars.unicodeScalars.count == 1,
              let scalar = chars.unicodeScalars.first else { return composing }
        let c = Character(scalar)

        // Digits while composing: Shift + digit = tone, plain digit = pick a candidate.
        if composing, let base = event.charactersIgnoringModifiers?.unicodeScalars.first,
           let d = Int(String(base)) {
            if flags.contains(.shift) {
                if zsp_session_input(session, base.value) != 0 { update(client) } else { NSSound.beep() }
                return true
            }
            if !candidates.isEmpty {
                if (1...9).contains(d), d <= candidates.count { select(d - 1, client) } else { NSSound.beep() }
                return true
            }
            // no candidates (symbol mode): the digit is input
        }
        // Letters (and, in symbol mode, the whole 大千 keyboard) go to the core.
        if !c.isUppercase, !(c.isNumber && !composing), zsp_session_input(session, scalar.value) != 0 {
            update(client)
            return true
        }
        if let p = fullWidth[c] {
            if composing { commit(client) }
            insert(p, client)
            return true
        }
        if flags.contains(.shift) || c.isUppercase {
            if composing { commit(client) }
            return false
        }
        if composing {
            NSSound.beep()
            return true
        }
        return false
    }

    private func update(_ client: IMKTextInput) {
        let pre = take(zsp_session_preedit(session)) ?? ""
        let marked = NSAttributedString(string: pre, attributes: [.underlineStyle: NSUnderlineStyle.single.rawValue])
        client.setMarkedText(marked, selectionRange: NSRange(location: pre.utf16.count, length: 0), replacementRange: noRange)
        candidates = pre.isEmpty ? [] : (take(zsp_session_candidates(session, 9)) ?? "")
            .split(separator: "\n").map(String.init)
        if candidates.isEmpty {
            candidatesWindow.hide()
        } else {
            candidatesWindow.update()
            candidatesWindow.show()
        }
    }

    private func insert(_ text: String, _ client: IMKTextInput) {
        client.insertText(text, replacementRange: noRange)
        candidates = []
        candidatesWindow.hide()
    }

    private func commit(_ client: IMKTextInput) {
        insert(take(zsp_session_commit(session)) ?? "", client)
    }

    private func select(_ index: Int, _ client: IMKTextInput) {
        if let text = take(zsp_session_select(session, UInt32(index))) {
            insert(text, client)
        } else {
            update(client)
        }
    }

    override func candidates(_ sender: Any!) -> [Any]! {
        candidates
    }

    override func candidateSelected(_ candidateString: NSAttributedString!) {
        guard let s = candidateString?.string, let i = candidates.firstIndex(of: s),
              let client = self.client() else { return }
        select(i, client)
    }

    override func commitComposition(_ sender: Any!) {
        guard composing, let client = sender as? IMKTextInput else { return }
        commit(client)
    }

    override func deactivateServer(_ sender: Any!) {
        commitComposition(sender)
        candidatesWindow.hide()
        super.deactivateServer(sender)
    }
}
