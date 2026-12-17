import Cocoa
import InputMethodKit

/// Top-row digit keys by key code (Shift changes the characters, not the key code).
private let digitKeys: [UInt16: Int] = [29: 0, 18: 1, 19: 2, 20: 3, 21: 4, 23: 5, 22: 6, 26: 7, 28: 8, 25: 9]
private let noRange = NSRange(location: NSNotFound, length: NSNotFound)
private let fullWidth: [Character: String] = [
    ",": "，", ".": "。", "?": "？", "!": "！", ":": "：", ";": "；", "(": "（", ")": "）",
    "[": "「", "]": "」", "{": "『", "}": "』", "\\": "、", "<": "《", ">": "》", "~": "～",
    "/": "、",
]
/// 成對括號: the opening brackets that bring their closing one.
private let bracketPairs = ["「": "」", "『": "』", "（": "）", "《": "》"]
/// The keys a scheme may use as a second key (for the "可接的鍵" hint).
private let secondKeyCandidates = "abcdefghijklmnopqrstuvwxyz;,./0123456789-"
/// A whole-sentence candidate longer than this is cut, with "…".
private let sentenceMaxLength = 10

/// Take ownership of a string returned by the Rust core.
func take(_ p: UnsafeMutablePointer<CChar>?) -> String? {
    guard let p else { return nil }
    defer { zsp_string_free(p) }
    return String(cString: p)
}

/// English mode (toggled by a single Shift tap); shared by every client.
private var englishMode = false

/// Settings of the Mac app (UserDefaults; the core's settings.json holds the scheme and tone keys).
enum MacSettings {
    private static let d = UserDefaults.standard
    /// A single Shift tap switches 中／英 (on unless turned off). Off = Shift does nothing; Caps Lock still types capitals.
    static var shiftToggles: Bool {
        get { d.object(forKey: "shiftTogglesEnglish") as? Bool ?? true }
        set { d.set(newValue, forKey: "shiftTogglesEnglish") }
    }
    /// The composition shows Zhuyin instead of the converted characters (off by default).
    static var zhuyinInline: Bool {
        get { d.object(forKey: "inlineShowsZhuyin") as? Bool ?? false }
        set { d.set(newValue, forKey: "inlineShowsZhuyin") }
    }
    /// Punctuation becomes full-width (on by default).
    static var fullWidthPunctuation: Bool {
        get { d.object(forKey: "fullWidthPunctuation") as? Bool ?? true }
        set { d.set(newValue, forKey: "fullWidthPunctuation") }
    }
    /// An opening bracket brings its closing one, with the cursor between them (on by default).
    static var pairBrackets: Bool {
        get { d.object(forKey: "pairBrackets") as? Bool ?? true }
        set { d.set(newValue, forKey: "pairBrackets") }
    }
    /// The welcome window (with the key map) was shown once.
    static var welcomed: Bool {
        get { d.bool(forKey: "welcomeShown") }
        set { d.set(newValue, forKey: "welcomeShown") }
    }
}

/// A Shift held longer than this is not a tap (pressed, then the user changed their mind).
private let shiftTapMaxSeconds: TimeInterval = 0.4

/// A small floating label under the text cursor: 中／英 after a switch (英 stays while in
/// English mode), 已忘記 after ⌥＋數字, the keys that can follow a first key.
final class ModeBadge {
    static let shared = ModeBadge()
    private let panel: NSPanel
    private let box: NSView
    private let label = NSTextField(wrappingLabelWithString: "")
    private var hideWork: DispatchWorkItem?
    /// the persistent English-mode badge is up
    private(set) var showingEnglish = false

    private init() {
        panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 34, height: 30),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
        panel.level = .popUpMenu
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.ignoresMouseEvents = true
        panel.hasShadow = true
        box = NSView(frame: panel.contentLayoutRect)
        box.wantsLayer = true
        box.layer?.cornerRadius = 7
        box.layer?.backgroundColor = NSColor.windowBackgroundColor.withAlphaComponent(0.95).cgColor
        box.layer?.borderColor = NSColor.separatorColor.cgColor
        box.layer?.borderWidth = 1
        label.isSelectable = false
        box.addSubview(label)
        panel.contentView = box
    }

    private static let chineseRed = NSColor(red: 0.78, green: 0.25, blue: 0.17, alpha: 1)

    /// 中 for a moment, or 英 that stays until Chinese mode comes back.
    func show(english: Bool, client: IMKTextInput) {
        showingEnglish = english
        show(english ? "英" : "中", color: english ? .secondaryLabelColor : Self.chineseRed,
             client: client, seconds: english ? nil : 0.9, big: true)
    }

    /// Move the persistent 英 to where the cursor is now.
    func follow(_ client: IMKTextInput) {
        guard showingEnglish else { return }
        // the app moves its cursor after the key: look a moment later
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [self] in
            guard showingEnglish else { return }
            place(client)
            panel.alphaValue = 1
            panel.orderFrontRegardless()
        }
    }

    /// A message (`seconds` nil: until hide()).
    func show(_ text: String, color: NSColor = .labelColor, client: IMKTextInput, seconds: TimeInterval?, big: Bool = false) {
        if !big { showingEnglish = false }
        label.stringValue = text
        label.textColor = color
        label.font = big ? .systemFont(ofSize: 17, weight: .semibold) : .systemFont(ofSize: 13)
        label.alignment = big ? .center : .left
        label.preferredMaxLayoutWidth = 380
        let size: NSSize
        if big {
            size = NSSize(width: 34, height: 30)
            label.frame = NSRect(x: 0, y: 4, width: 34, height: 22)
        } else {
            let fit = label.sizeThatFits(NSSize(width: 380, height: 1000))
            size = NSSize(width: ceil(fit.width) + 20, height: ceil(fit.height) + 12)
            label.frame = NSRect(x: 10, y: 6, width: ceil(fit.width), height: ceil(fit.height))
        }
        panel.setContentSize(size)
        box.frame = NSRect(origin: .zero, size: size)
        place(client)
        panel.alphaValue = 1
        panel.orderFrontRegardless()
        hideWork?.cancel()
        hideWork = nil
        guard let seconds else { return }
        let work = DispatchWorkItem { [panel] in
            NSAnimationContext.runAnimationGroup({ $0.duration = 0.25; panel.animator().alphaValue = 0 },
                                                 completionHandler: { panel.orderOut(nil) })
        }
        hideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: work)
    }

    func hide() {
        showingEnglish = false
        hideWork?.cancel()
        hideWork = nil
        panel.orderOut(nil)
    }

    private func place(_ client: IMKTextInput) {
        var caret = NSRect.zero
        client.attributes(forCharacterIndex: 0, lineHeightRectangle: &caret)
        let origin = caret == .zero
            ? NSEvent.mouseLocation
            : NSPoint(x: caret.minX, y: caret.minY - panel.frame.height - 4)
        panel.setFrameOrigin(origin)
    }
}

@objc(ZSPInputController)
class ZSPInputController: IMKInputController {
    private let session = zsp_session_new()
    /// candidates of the current page as the core gives them (at most `pageSize`) …
    private var candidates: [String] = []
    /// … and as the window shows them (marks for the sentence and learned words)
    private var shown: [String] = []
    /// all candidates for the focused word (and their kinds), and which page of them is shown
    private var allCandidates: [String] = []
    private var allKinds: [UInt8] = []
    private var page = 0
    private let pageSize = 9
    /// Shift is down and no other key (or mouse click) came since: releasing it is a tap.
    private var shiftTap = false
    private var shiftDownAt = Date.distantPast
    /// ← → moved the focus to another word (Space then opens its candidates instead of committing).
    private var focusMoved = false
    /// The candidate window is "open" (↓, or Space after ← →): ← → move its highlight, Space/Enter
    /// pick, digits pick even when they type tones; ↑ on its first page closes it.
    private var expanded = false
    /// full-width quotes: the next " / ' closes
    private var doubleOpen = false
    private var singleOpen = false
    /// 成對括號: closing brackets still to come, innermost last, and how many characters were typed
    /// inside each. An input method can't move the app's cursor, so they wait as marked text after
    /// it (after the composition, if any): `insert` and `update` put them back every time.
    /// `inside` is nil when only the app knows (after ⌘V or ⌥⌫).
    private var closers: [(open: String, text: String, inside: Int?)] = []
    /// The waiting closers are in the app's marked text now (not for a moment after Delete) …
    private var closersMarked = false
    /// … and the app says it has marked text, so it can be asked whether it still does.
    private var markReported = false
    private var remarkWork: DispatchWorkItem?
    /// ⌘V was let through: until then (or the cursor moves from `pasteAt`) nothing is marked, or
    /// a paste that comes late would replace it.
    private var pasteDeadline: Date?
    private var pasteAt: NSRange?

    deinit { zsp_session_free(session) }

    private var composing: Bool { zsp_session_is_composing(session) != 0 }

    override func recognizedEvents(_ sender: Any!) -> Int {
        // mouse buttons too, only so that Shift + click is not taken for a Shift tap
        Int(NSEvent.EventTypeMask.keyDown.rawValue | NSEvent.EventTypeMask.flagsChanged.rawValue
            | NSEvent.EventTypeMask.leftMouseDown.rawValue | NSEvent.EventTypeMask.rightMouseDown.rawValue
            | NSEvent.EventTypeMask.otherMouseDown.rawValue)
    }

    override func handle(_ event: NSEvent!, client sender: Any!) -> Bool {
        guard let event, let client = sender as? IMKTextInput else { return false }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)

        if [.leftMouseDown, .rightMouseDown, .otherMouseDown].contains(event.type) {
            shiftTap = false
            dropClosersIfGone(client)
            if !closers.isEmpty { finish(client) }  // before the app moves its cursor
            return false
        }
        if event.type == .flagsChanged {
            let modifiers = flags.subtracting([.capsLock, .numericPad, .function])
            if event.keyCode == 56 || event.keyCode == 60 {  // left / right Shift
                if modifiers == .shift {
                    shiftTap = MacSettings.shiftToggles  // pressed alone
                    shiftDownAt = Date()
                } else if modifiers.isEmpty && shiftTap {
                    shiftTap = false  // released quickly with nothing in between: toggle
                    if Date().timeIntervalSince(shiftDownAt) <= shiftTapMaxSeconds {
                        setEnglish(!englishMode, client)
                    }
                } else {
                    shiftTap = false
                }
            } else {
                shiftTap = false
            }
            if flags.contains(.capsLock) && composing { commit(client) }
            return false
        }
        guard event.type == .keyDown else { return false }
        shiftTap = false
        dropClosersIfGone(client)

        // Caps Lock works as macOS's own: the key goes to the app, so letters come out in capitals.
        if flags.contains(.capsLock) {
            if composing { commit(client) }
            return passKey(event, client)
        }

        if englishMode {
            ModeBadge.shared.follow(client)
            return passKey(event, client)
        }

        // Option + digit while composing: forget the learned candidate at that position.
        if flags.contains(.option), !flags.contains(.command), !flags.contains(.control), composing,
           let d = digitKeys[event.keyCode], (1...9).contains(d) {
            let index = page * pageSize + d - 1
            let word = index < allCandidates.count ? allCandidates[index] : ""
            if zsp_session_forget(session, UInt32(index)) != 0 {
                update(client)
                ModeBadge.shared.show("已忘記：\(word)", client: client, seconds: 1.6)
            } else {
                NSSound.beep()
                if index < allCandidates.count {
                    ModeBadge.shared.show("「\(word)」不是學過的詞", color: .secondaryLabelColor, client: client, seconds: 1.4)
                }
            }
            return true
        }

        if flags.contains(.command) || flags.contains(.control) || flags.contains(.option) {
            if composing { commit(client) }
            return passKey(event, client)
        }

        switch event.keyCode {
        case 51:  // delete
            guard composing else { return passKey(event, client) }
            zsp_session_backspace(session)
            focusMoved = false
            update(client)
            return true
        case 53:  // escape: close the candidate window, else cancel
            guard composing else { return passKey(event, client) }
            if expanded { collapse(); return true }
            zsp_session_cancel(session)
            focusMoved = false
            update(client)
            return true
        case 36, 76:  // return commits the Chinese text (or the highlighted candidate); Shift+Return sends the typed letters
            guard composing else { return passKey(event, client) }
            if flags.contains(.shift) {
                insert(take(zsp_session_commit_raw(session)) ?? "", client)
            } else if expanded {
                select(highlighted(), client)
            } else {
                commit(client)
            }
            return true
        case 49:  // space: pick in the open window; after ← → open it; else commit the best conversion
            guard composing else { return passKey(event, client) }
            if expanded {
                select(highlighted(), client)
            } else if focusMoved, !candidates.isEmpty {
                expand()
            } else if zsp_session_input(session, 0x20) != 0 {
                update(client) // 注音: space is the first tone when the last syllable has none
            } else {
                commit(client)
            }
            return true
        case 123, 124:  // ← →: the focused word (window closed) or the highlighted candidate (open)
            guard composing else { return passKey(event, client) }
            if expanded {
                candidatesWindow.interpretKeyEvents([event])
            } else {
                moveFocus(event.keyCode == 123 ? -1 : 1, client)
            }
            return true
        case 125:  // ↓: open the candidate window; in it, the next page
            guard composing else { return passKey(event, client) }
            if !expanded {
                if candidates.isEmpty { NSSound.beep() } else { expand() }
            } else if (page + 1) * pageSize < allCandidates.count {
                showPage(page + 1)
                selectFirst()
            } else {
                NSSound.beep()
            }
            return true
        case 126:  // ↑: in the window, the previous page, or close it on the first
            guard composing else { return passKey(event, client) }
            if expanded {
                if page > 0 { showPage(page - 1); selectFirst() } else { collapse() }
            } else {
                NSSound.beep()
            }
            return true
        case 116, 121:  // page up / down
            guard composing else { return passKey(event, client) }
            let next = page + (event.keyCode == 121 ? 1 : -1)
            if next >= 0, next * pageSize < allCandidates.count {
                showPage(next)
                if expanded { selectFirst() }
            } else {
                NSSound.beep()
            }
            return true
        case 48:  // Tab / Shift+Tab: same as ← → with the window closed
            guard composing else { return passKey(event, client) }
            moveFocus(flags.contains(.shift) ? -1 : 1, client)
            return true
        default:
            break
        }

        guard let chars = event.characters, chars.unicodeScalars.count == 1,
              let scalar = chars.unicodeScalars.first else { return composing || passKey(event, client) }
        let c = Character(scalar)

        // Digits while composing: Shift + digit = tone, plain digit = pick a candidate (the other
        // way round with 數字鍵打聲調 on, or on a 注音 keyboard, until ↓ opens the window).
        if composing, let d = digitKeys[event.keyCode], let base = String(d).unicodeScalars.first {
            let toneDigits = zsp_digit_keys() != 0
            // in the open window every digit picks (its labels), with or without Shift
            if !expanded, flags.contains(.shift) != toneDigits {
                if zsp_session_input(session, base.value) != 0 {
                    focusMoved = false
                    update(client)
                } else if toneDigits {
                    // not a tone here (e.g. one was typed already): send the sentence, then the digit
                    commit(client)
                    return passKey(event, client)
                } else {
                    NSSound.beep()
                }
                return true
            }
            if !candidates.isEmpty {
                if (1...9).contains(d), d <= candidates.count { select(d - 1, client) } else { NSSound.beep() }
                return true
            }
            // no candidates (symbol mode): the digit is input
        }
        // Letters (and, in symbol mode, the whole 大千 keyboard) go to the core.
        if !c.isUppercase, !(c.isNumber && !composing && zsp_digit_keys() == 0), zsp_session_input(session, scalar.value) != 0 {
            focusMoved = false
            update(client)
            return true
        }
        let full = MacSettings.fullWidthPunctuation
        // 注音 keyboards have ㄝ ㄡ on , . : Shift gives the comma and full stop
        if (c == "<" || c == ">"), zsp_is_scheme_key(c == "<" ? 0x2C : 0x2E) != 0 {
            if composing { commit(client) }
            insert(full ? (c == "<" ? "，" : "。") : (c == "<" ? "," : "."), client)
            return true
        }
        if full, MacSettings.pairBrackets, pairPunctuation(c, client) { return true }
        if full, let p = punctuation(c) {
            if composing { commit(client) }
            insert(p, client)
            return true
        }
        if flags.contains(.shift) || c.isUppercase {
            if composing { commit(client) }
            return passKey(event, client)
        }
        // a letter the scheme can't take here (a second key that makes no syllable): say which can
        if composing, c.isASCII, c.isLetter {
            NSSound.beep()
            if zsp_session_awaiting_final(session) != 0 { showAcceptedKeys(client) }
            return true
        }
        // any other key: send the sentence, then let the key through (like the system's Zhuyin)
        if composing { commit(client) }
        return passKey(event, client)
    }

    /// Full-width punctuation for `c` (quotes alternate between opening and closing).
    private func punctuation(_ c: Character) -> String? {
        switch c {
        case "\"":
            doubleOpen.toggle()
            return doubleOpen ? "「" : "」"
        case "'":
            singleOpen.toggle()
            return singleOpen ? "『" : "』"
        default:
            return fullWidth[c]
        }
    }

    // MARK: 成對括號

    /// Brackets and quotes with 成對括號 on; false = not one of them, or nothing to pair or close.
    private func pairPunctuation(_ c: Character, _ client: IMKTextInput) -> Bool {
        var p = fullWidth[c] ?? ""
        if c == "\"" || c == "'" {
            let (open, close, unpaired) = c == "\"" ? ("「", "」", doubleOpen) : ("『", "』", singleOpen)
            // an opening quote that got no pair (text after the cursor) is closed the old way
            p = unpaired || closers.contains { $0.text == close } ? close : open
        }
        if let i = closers.lastIndex(where: { $0.text == p }) {
            if composing { commit(client) }
            close(from: i, client)  // 」 inside 「『 closes both
            return true
        }
        guard let closer = bracketPairs[p], roomForPair(client) else { return false }
        if composing { commit(client) }
        insert(p, client)
        closers.append((p, closer, 0))
        markClosers(client)
        return true
    }

    /// Nothing, a space, a line end or closing punctuation follows the cursor (or the app can't tell).
    private func roomForPair(_ client: IMKTextInput) -> Bool {
        guard closers.isEmpty else { return true }
        // asked before anything is committed: some apps apply that only after the key
        let marked = client.markedRange(), selected = client.selectedRange()
        let at = marked.location != NSNotFound && marked.length > 0 ? marked : selected
        guard at.location != NSNotFound, at.length != NSNotFound,
              let next = client.attributedSubstring(from: NSRange(location: at.location + at.length, length: 1))?
                .string.unicodeScalars.first else { return true }
        if next.properties.isWhitespace { return true }
        switch next.properties.generalCategory {
        case .closePunctuation, .finalPunctuation, .otherPunctuation, .control: return true
        default: return false
        }
    }

    /// Type the waiting closers from the innermost out to `i`; the cursor is then after them.
    private func close(from i: Int, _ client: IMKTextInput) {
        let done = closers[i...]
        closers.removeSubrange(i...)
        addInside(done.reduce(0) { sum, c in sum.flatMap { n in c.inside.map { n + $0 } } })
        insert(done.reversed().map(\.text).joined(), client)
    }

    /// The innermost pair got `n` more characters (nil: unknown).
    private func addInside(_ n: Int?) {
        guard let top = closers.indices.last else { return }
        closers[top].inside = closers[top].inside.flatMap { old in n.map { old + $0 } }
    }

    /// Nothing is left between the innermost opening bracket and the cursor.
    private func insideIsEmpty(_ client: IMKTextInput) -> Bool {
        guard let top = closers.last else { return false }
        if let n = top.inside { return n == 0 }
        guard pasteDeadline == nil, let before = textBeforeCursor(client) else { return false }
        return before == top.open || before.isEmpty
    }

    /// The character before the cursor ("" at the start of the text), nil if the app can't tell.
    private func textBeforeCursor(_ client: IMKTextInput) -> String? {
        let at = client.selectedRange().location
        guard at != NSNotFound else { return nil }
        return at == 0 ? "" : client.attributedSubstring(from: NSRange(location: at - 1, length: 1))?.string
    }

    /// End everything: the composition and all waiting closers become ordinary text.
    private func finish(_ client: IMKTextInput) {
        let text = composing ? take(zsp_session_commit(session)) ?? "" : ""
        let tail = closers.reversed().map(\.text).joined()
        closers = []
        insert(text + tail, client)
    }

    /// A key that isn't for the composition (there is none now): the app's, unless closers wait.
    private func passKey(_ event: NSEvent, _ client: IMKTextInput) -> Bool {
        guard !closers.isEmpty else { return false }
        let flags = event.modifierFlags
        if flags.contains(.command), !flags.contains(.control), event.charactersIgnoringModifiers?.lowercased() == "v" {
            // ⌘V (⇧⌘V, ⌥⇧⌘V): goes inside the pair
            clearMark(client)
            // the cursor tells when it arrived, unless something else is still moving it
            let at = client.selectedRange()
            pasteAt = pasteDeadline != nil || at.location == NSNotFound || closers.last?.inside != 0 ? nil : at
            pasteDeadline = Date().addingTimeInterval(0.25)
            addInside(nil)
            remarkLater(client)
            return false
        }
        if event.keyCode == 51, flags.contains(.option), !flags.contains(.command), !flags.contains(.control) {
            // ⌥⌫: a word, sometimes with the opening bracket (「， goes at once)
            var starts: [Int] = []
            if pasteDeadline == nil, var start = Optional(client.selectedRange().location), start != NSNotFound {
                for c in closers.reversed() {
                    guard let n = c.inside else { break }
                    start -= n
                    starts.append(start)
                }
            }
            if insideIsEmpty(client) { closers.removeLast(); starts = Array(starts.dropFirst()) }
            addInside(nil)
            clearMark(client)
            remarkLater(client, starts: starts)
            return false
        }
        if flags.contains(.command) || flags.contains(.control) || flags.contains(.option) {
            finish(client)
            return false
        }
        switch event.keyCode {
        case 51:  // delete: the app deletes what is before the cursor; with nothing typed inside, the pair goes
            if insideIsEmpty(client) { closers.removeLast() }
            addInside(-1)
            pasteAt = nil
            clearMark(client)
            remarkLater(client)
            return false
        case 53:  // escape: only the opening bracket was wanted
            closers = []
            clearMark(client)
            return true
        case 124 where !flags.contains(.shift):  // →: past the next closer
            close(from: closers.count - 1, client)
            return true
        default:
            // typed characters go inside the pair; the app would put them over the marked closers
            if let chars = event.characters, !chars.isEmpty, chars.unicodeScalars.allSatisfy({
                $0.properties.generalCategory != .control && !(0xF700...0xF8FF).contains($0.value)
            }) {
                insert(chars, client)
                return true
            }
            finish(client)
            return false
        }
    }

    private func markClosers(_ client: IMKTextInput) {
        guard pasteDeadline == nil else { return }
        let tail = NSAttributedString(string: closers.reversed().map(\.text).joined(),
                                      attributes: [.underlineStyle: NSUnderlineStyle.single.rawValue])
        client.setMarkedText(tail, selectionRange: NSRange(location: 0, length: 0), replacementRange: noRange)
        closersWereMarked(client)
    }

    private func closersWereMarked(_ client: IMKTextInput) {
        closersMarked = true
        markReported = hasMark(client)
    }

    private func hasMark(_ client: IMKTextInput) -> Bool {
        let r = client.markedRange()
        return r.location != NSNotFound && r.length > 0
    }

    private func clearMark(_ client: IMKTextInput) {
        guard closersMarked else { return }
        closersMarked = false
        client.setMarkedText("", selectionRange: NSRange(location: 0, length: 0), replacementRange: noRange)
    }

    /// Show the closers again once the app has handled the Delete or ⌘V it was just given. A key
    /// typed before that needs no mark: it inserts at the cursor and marks them itself.
    /// `starts`: where the inside of each pair began before ⌥⌫, innermost first.
    private func remarkLater(_ client: IMKTextInput, starts: [Int] = []) {
        remarkWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            if let deadline = pasteDeadline {
                let arrived = pasteAt.map { $0 != client.selectedRange() } ?? false
                if !closers.isEmpty, !arrived, Date() < deadline { return remarkLater(client) }
                pasteDeadline = nil
                pasteAt = nil
            }
            guard !closers.isEmpty, !closersMarked, !composing else { return }
            for start in starts {  // the cursor is before it now: that opening bracket was deleted too
                guard let top = closers.last, let before = textBeforeCursor(client), before != top.open,
                      client.selectedRange().location < start else { break }
                closers.removeLast()
                addInside(nil)
            }
            if !closers.isEmpty { markClosers(client) }
        }
        remarkWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.03, execute: work)
    }

    /// The app ended the marked text by itself (kept it as text, or cleared the field): nothing to add.
    private func dropClosersIfGone(_ client: IMKTextInput) {
        if !closers.isEmpty, closersMarked, markReported, !hasMark(client) { closers = [] }
    }

    private func setEnglish(_ on: Bool, _ client: IMKTextInput) {
        englishMode = on
        if englishMode && composing { commit(client) }
        ModeBadge.shared.show(english: englishMode, client: client)
    }

    private func moveFocus(_ delta: Int32, _ client: IMKTextInput) {
        var before: UInt32 = 0, len: UInt32 = 0
        _ = zsp_session_inline(session, &before, &len).map { zsp_string_free($0) }
        guard zsp_session_move(session, delta) != 0 else { NSSound.beep(); return }
        var after: UInt32 = 0
        _ = zsp_session_inline(session, &after, &len).map { zsp_string_free($0) }
        if after == before && focusMoved { NSSound.beep() } // at the first / last word already
        focusMoved = true
        update(client)
    }

    /// After a first key the core refused: show the second keys it would take.
    private func showAcceptedKeys(_ client: IMKTextInput) {
        guard let ok = take(zsp_session_accepted_keys(session, secondKeyCandidates)), !ok.isEmpty else { return }
        let map = SchemeMap.current()
        let items = ok.map { k -> String in
            let fins = map?.finals[k] ?? []
            let key = k.uppercased()
            return fins.isEmpty ? key : "\(key) \(fins.joined(separator: "/"))"
        }
        var lines: [String] = []
        var line = ""
        for item in items {
            if !line.isEmpty, line.count + item.count > 34 { lines.append(line); line = "" }
            line += line.isEmpty ? item : "　" + item
        }
        if !line.isEmpty { lines.append(line) }
        ModeBadge.shared.show("可以接的第二鍵：\n" + lines.joined(separator: "\n"), client: client, seconds: 3.5)
    }

    private func update(_ client: IMKTextInput) {
        expanded = false
        var text = ""
        var start: UInt32 = 0, len: UInt32 = 0
        var focus = false
        if !MacSettings.zhuyinInline, let t = take(zsp_session_inline(session, &start, &len)) {
            text = t
            focus = len > 0
        } else {
            text = take(zsp_session_preedit(session)) ?? ""
            focus = zsp_session_focus(session, &start, &len) != 0 && len > 0
        }
        let marked = NSMutableAttributedString(string: text, attributes: [.underlineStyle: NSUnderlineStyle.single.rawValue])
        let n = text.utf16.count
        var caret = n
        if focus, Int(start + len) <= n {
            marked.addAttribute(.underlineStyle, value: NSUnderlineStyle.thick.rawValue,
                                range: NSRange(location: Int(start), length: Int(len)))
            // after ← →, the cursor (and the candidate window) sits at the focused word
            if focusMoved { caret = Int(start + len) }
        }
        closersMarked = false
        if !closers.isEmpty, pasteDeadline == nil {
            marked.append(NSAttributedString(string: closers.reversed().map(\.text).joined(),
                                             attributes: [.underlineStyle: NSUnderlineStyle.single.rawValue]))
        }
        client.setMarkedText(marked, selectionRange: NSRange(location: caret, length: 0), replacementRange: noRange)
        if !closers.isEmpty, pasteDeadline == nil { closersWereMarked(client) }
        let limit = UInt32(pageSize * 10)
        allCandidates = text.isEmpty ? [] : (take(zsp_session_candidates(session, limit)) ?? "")
            .split(separator: "\n", omittingEmptySubsequences: false).map(String.init).filter { !$0.isEmpty }
        allKinds = allCandidates.isEmpty ? [] : Array((take(zsp_session_candidate_kinds(session, limit)) ?? "").utf8)
        showPage(0)
    }

    /// How a candidate looks in the window: ⏎ marks the whole sentence (cut with … when long),
    /// • a word the user taught.
    private func label(_ word: String, kind: UInt8?) -> String {
        switch kind {
        case UInt8(ascii: "s"):
            let cut = word.count > sentenceMaxLength ? String(word.prefix(sentenceMaxLength - 1)) + "…" : word
            return "⏎" + cut
        case UInt8(ascii: "l"):
            return word + "•"
        default:
            // the sentence again with ？ or ！: keep its end, where the mark is
            return word.count > sentenceMaxLength ? "…" + String(word.suffix(sentenceMaxLength - 1)) : word
        }
    }

    private func showPage(_ p: Int) {
        page = p
        let from = p * pageSize
        candidates = Array(allCandidates.dropFirst(from).prefix(pageSize))
        shown = candidates.enumerated().map { i, w in
            label(w, kind: from + i < allKinds.count ? allKinds[from + i] : nil)
        }
        // keep labels unique so a picked string maps back to one candidate
        var seen = Set<String>()
        for i in shown.indices {
            while seen.contains(shown[i]) { shown[i] += "\u{200B}" }
            seen.insert(shown[i])
        }
        if candidates.isEmpty {
            expanded = false
            candidatesWindow.hide()
        } else {
            candidatesWindow.update()
            candidatesWindow.show()
            // closed: no highlight, so ← → visibly move the word, not a candidate
            if !expanded { candidatesWindow.clearSelection() }
        }
    }

    private func expand() {
        expanded = true
        candidatesWindow.update()
        candidatesWindow.show()
        selectFirst()
    }

    private func collapse() {
        expanded = false
        if page != 0 { showPage(0) } else { candidatesWindow.clearSelection() }
    }

    private func selectFirst() {
        let id = candidatesWindow.candidateIdentifier(atLineNumber: 0)
        if id != NSNotFound { candidatesWindow.selectCandidate(withIdentifier: id) }
    }

    /// The highlighted candidate on this page (the first if none).
    private func highlighted() -> Int {
        if let s = candidatesWindow.selectedCandidateString()?.string, let i = shown.firstIndex(of: s) { return i }
        return 0
    }

    private func insert(_ text: String, _ client: IMKTextInput) {
        focusMoved = false
        expanded = false
        client.insertText(text, replacementRange: noRange)
        closersMarked = false
        if !closers.isEmpty {
            addInside(text.count)
            pasteAt = nil
            markClosers(client)
        }
        candidates = []
        shown = []
        allCandidates = []
        allKinds = []
        page = 0
        candidatesWindow.hide()
    }

    private func commit(_ client: IMKTextInput) {
        insert(take(zsp_session_commit(session)) ?? "", client)
    }

    private func select(_ index: Int, _ client: IMKTextInput) {
        // `index` is on the current page
        focusMoved = false
        if let text = take(zsp_session_select(session, UInt32(page * pageSize + index))) {
            insert(text, client)
        } else {
            update(client)
        }
    }

    // MARK: input menu (the menu-bar icon's menu)

    private func item(_ title: String, _ action: Selector?, on: Bool? = nil, indent: Int = 0) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        if action != nil { item.target = self } else { item.isEnabled = false }
        if let on { item.state = on ? .on : .off }
        item.indentationLevel = indent
        return item
    }

    override func menu() -> NSMenu! {
        let menu = NSMenu()
        if englishMode {
            menu.addItem(item("目前：英文（單按 Shift 切回中文）", #selector(backToChinese(_:))))
            menu.addItem(.separator())
        }
        menu.addItem(item("鍵位方案", nil))
        let current = take(zsp_current_scheme()) ?? ""
        for line in (take(zsp_schemes()) ?? "").split(separator: "\n") {
            let parts = line.split(separator: "\t", maxSplits: 1).map(String.init)
            guard parts.count == 2 else { continue }
            // 大千式's digit keys collide with digit candidate selection for now
            let title = parts[0] == "daqian" ? "大千式（實驗）" : parts[1]
            let it = item(title, #selector(pickScheme(_:)), on: parts[0] == current, indent: 1)
            it.representedObject = parts[0]
            menu.addItem(it)
        }
        menu.addItem(item("鍵位圖…", #selector(openKeymap(_:))))
        menu.addItem(.separator())
        menu.addItem(item("數字鍵打聲調（Shift＋數字選字）", #selector(toggleToneDigits(_:)), on: zsp_tone_digits() != 0))
        menu.addItem(item("單按 Shift 切換中英", #selector(toggleShiftSwitch(_:)), on: MacSettings.shiftToggles))
        menu.addItem(item("組字區顯示注音", #selector(toggleInlineZhuyin(_:)), on: MacSettings.zhuyinInline))
        menu.addItem(item("標點：全形", #selector(pickFullWidth(_:)), on: MacSettings.fullWidthPunctuation))
        menu.addItem(item("標點：半形", #selector(pickHalfWidth(_:)), on: !MacSettings.fullWidthPunctuation))
        menu.addItem(item("成對括號", #selector(togglePairBrackets(_:)), on: MacSettings.pairBrackets))
        menu.addItem(.separator())
        menu.addItem(item("學過的詞…", #selector(openLearnedWords(_:))))
        menu.addItem(item(SyncController.shared.needsLogin ? "同步…（需要重新登入）" : "同步…", #selector(openSync(_:))))
        menu.addItem(item("打開資料夾", #selector(openDataFolder(_:))))
        menu.addItem(.separator())
        menu.addItem(item("⌥＋數字：忘記學過的詞", nil))
        menu.addItem(item("Tab／←→：換詞，↓ 或空白：展開候選", nil))
        menu.addItem(item("Shift＋Enter：送出英文字母", nil))
        return menu
    }

    /// IMK calls menu actions with a dictionary holding the menu item, not the item itself.
    private func menuItem(_ sender: Any?) -> NSMenuItem? {
        if let item = sender as? NSMenuItem { return item }
        return (sender as? [AnyHashable: Any])?[kIMKCommandMenuItemName] as? NSMenuItem
    }

    private func commitIfComposing() {
        guard let client = self.client() else { return }
        dropClosersIfGone(client)
        if composing || !closers.isEmpty { finish(client) }
    }

    @objc func pickScheme(_ sender: Any?) {
        guard let id = menuItem(sender)?.representedObject as? String else { return }
        commitIfComposing()
        zsp_session_cancel(session)
        if zsp_set_scheme(id) == 0 { NSSound.beep() }
        KeymapController.shared.reloadIfVisible()
    }

    @objc func toggleToneDigits(_ sender: Any?) {
        zsp_set_tone_digits(zsp_tone_digits() != 0 ? 0 : 1)
        KeymapController.shared.reloadIfVisible()
    }

    @objc func toggleShiftSwitch(_ sender: Any?) {
        MacSettings.shiftToggles.toggle()
        if !MacSettings.shiftToggles, englishMode {  // don't leave it stuck in English
            englishMode = false
            ModeBadge.shared.hide()
        }
    }

    @objc func backToChinese(_ sender: Any?) {
        englishMode = false
        ModeBadge.shared.hide()
    }

    @objc func toggleInlineZhuyin(_ sender: Any?) {
        MacSettings.zhuyinInline.toggle()
        if composing, let client = self.client() { update(client) }
    }

    @objc func pickFullWidth(_ sender: Any?) { MacSettings.fullWidthPunctuation = true }

    @objc func pickHalfWidth(_ sender: Any?) {
        if !closers.isEmpty { commitIfComposing() }
        MacSettings.fullWidthPunctuation = false
    }

    @objc func togglePairBrackets(_ sender: Any?) {
        if !closers.isEmpty { commitIfComposing() }
        MacSettings.pairBrackets.toggle()
    }

    @objc func openSync(_ sender: Any?) {
        commitIfComposing()
        SyncController.shared.showWindow()
    }

    @objc func openLearnedWords(_ sender: Any?) {
        commitIfComposing()
        LearnedWordsController.shared.showWindow()
    }

    @objc func openKeymap(_ sender: Any?) {
        commitIfComposing()
        KeymapController.shared.showWindow(welcome: false)
    }

    override func activateServer(_ sender: Any!) {
        super.activateServer(sender)
        SyncController.shared.autoSyncIfDue()
        if englishMode, let client = sender as? IMKTextInput { ModeBadge.shared.show(english: true, client: client) }
        if !MacSettings.welcomed {
            MacSettings.welcomed = true
            // first use (someone updating already has learned words): welcome + key map, after the switch finishes
            if !FileManager.default.fileExists(atPath: dataDir.appendingPathComponent("user.json").path) {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { KeymapController.shared.showWindow(welcome: true) }
            }
        }
    }

    @objc func openDataFolder(_ sender: Any?) {
        NSWorkspace.shared.open(dataDir)
    }

    override func candidates(_ sender: Any!) -> [Any]! {
        shown
    }

    override func candidateSelected(_ candidateString: NSAttributedString!) {
        guard let s = candidateString?.string, let i = shown.firstIndex(of: s),
              let client = self.client() else { return }
        select(i, client)
    }

    override func commitComposition(_ sender: Any!) {
        guard let client = sender as? IMKTextInput else { return }
        dropClosersIfGone(client)
        if composing || !closers.isEmpty { finish(client) }
    }

    override func deactivateServer(_ sender: Any!) {
        commitComposition(sender)
        candidatesWindow.hide()
        if ModeBadge.shared.showingEnglish { ModeBadge.shared.hide() }
        super.deactivateServer(sender)
    }
}
