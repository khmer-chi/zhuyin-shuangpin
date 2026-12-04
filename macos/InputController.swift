import Cocoa
import InputMethodKit
import IOKit.hidsystem

/// Top-row digit keys by key code (Shift changes the characters, not the key code).
private let digitKeys: [UInt16: Int] = [29: 0, 18: 1, 19: 2, 20: 3, 21: 4, 23: 5, 22: 6, 26: 7, 28: 8, 25: 9]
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

/// English mode (toggled by Caps Lock or, if turned on, a single Shift tap); shared by every client.
private var englishMode = false

/// Menu setting: a single Shift tap switches 中／英 (off by default). Off = Shift does nothing; Caps Lock still types capitals.
private let shiftToggleKey = "shiftTogglesEnglish"
private var shiftToggles: Bool {
    get { UserDefaults.standard.object(forKey: shiftToggleKey) as? Bool ?? false }
    set { UserDefaults.standard.set(newValue, forKey: shiftToggleKey) }
}

/// Menu setting: Caps Lock switches 中／英 like the ABC switch of Apple's own input methods (on by default).
/// Shift + Caps Lock still locks capitals.
private let capsToggleKey = "capsLockTogglesEnglish"
private var capsToggles: Bool {
    get { UserDefaults.standard.object(forKey: capsToggleKey) as? Bool ?? true }
    set { UserDefaults.standard.set(newValue, forKey: capsToggleKey) }
}

/// Turns the Caps Lock state (and its light) off, so a Caps Lock press used as a switch leaves no capitals behind.
private func turnCapsLockOff() {
    let service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching(kIOHIDSystemClass))
    guard service != 0 else { return }
    defer { IOObjectRelease(service) }
    var connect: io_connect_t = 0
    guard IOServiceOpen(service, mach_task_self_, UInt32(kIOHIDParamConnectType), &connect) == KERN_SUCCESS else { return }
    defer { IOServiceClose(connect) }
    IOHIDSetModifierLockState(connect, Int32(kIOHIDCapsLockState), false)
}

/// A Shift held longer than this is not a tap (pressed, then the user changed their mind).
private let shiftTapMaxSeconds: TimeInterval = 0.4

/// Shows 中 or 英 next to the text cursor for a moment after a switch.
private final class ModeBadge {
    static let shared = ModeBadge()
    private let panel: NSPanel
    private let label = NSTextField(labelWithString: "")
    private var hideWork: DispatchWorkItem?

    private init() {
        panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 34, height: 30),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: true)
        panel.level = .popUpMenu
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.ignoresMouseEvents = true
        panel.hasShadow = true
        let box = NSView(frame: panel.contentLayoutRect)
        box.wantsLayer = true
        box.layer?.cornerRadius = 7
        box.layer?.backgroundColor = NSColor.windowBackgroundColor.withAlphaComponent(0.95).cgColor
        box.layer?.borderColor = NSColor.separatorColor.cgColor
        box.layer?.borderWidth = 1
        label.font = .systemFont(ofSize: 17, weight: .semibold)
        label.alignment = .center
        label.frame = NSRect(x: 0, y: 4, width: 34, height: 22)
        box.addSubview(label)
        panel.contentView = box
    }

    func show(english: Bool, client: IMKTextInput) {
        label.stringValue = english ? "英" : "中"
        label.textColor = english ? .secondaryLabelColor : NSColor(red: 0.78, green: 0.25, blue: 0.17, alpha: 1)
        var caret = NSRect.zero
        client.attributes(forCharacterIndex: 0, lineHeightRectangle: &caret)
        let origin = caret == .zero
            ? NSEvent.mouseLocation
            : NSPoint(x: caret.minX, y: caret.minY - panel.frame.height - 4)
        panel.setFrameOrigin(origin)
        panel.alphaValue = 1
        panel.orderFrontRegardless()
        hideWork?.cancel()
        let work = DispatchWorkItem { [panel] in
            NSAnimationContext.runAnimationGroup({ $0.duration = 0.25; panel.animator().alphaValue = 0 },
                                                 completionHandler: { panel.orderOut(nil) })
        }
        hideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.9, execute: work)
    }
}

@objc(ZSPInputController)
class ZSPInputController: IMKInputController {
    private let session = zsp_session_new()
    /// candidates shown on the current page (at most `pageSize`)
    private var candidates: [String] = []
    /// all candidates for the focused word, and which page of them is shown
    private var allCandidates: [String] = []
    private var page = 0
    private let pageSize = 9
    /// Shift is down and no other key (or mouse click) came since: releasing it is a tap.
    private var shiftTap = false
    private var shiftDownAt = Date.distantPast
    /// The user moved the candidate highlight with ↑/↓, so Space picks it.
    private var movedSelection = false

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
            return false
        }
        if event.type == .flagsChanged {
            let modifiers = flags.subtracting([.capsLock, .numericPad, .function])
            if event.keyCode == 56 || event.keyCode == 60 {  // left / right Shift
                if modifiers == .shift {
                    shiftTap = shiftToggles  // pressed alone
                    shiftDownAt = Date()
                } else if modifiers.isEmpty && shiftTap {
                    shiftTap = false  // released quickly with nothing in between: toggle
                    if Date().timeIntervalSince(shiftDownAt) <= shiftTapMaxSeconds {
                        englishMode.toggle()
                        if englishMode && composing { commit(client) }
                        ModeBadge.shared.show(english: englishMode, client: client)
                    }
                } else {
                    shiftTap = false
                }
            } else {
                shiftTap = false
            }
            // Caps Lock alone: switch 中／英 and put the light back off. With Shift: real capitals.
            if event.keyCode == 57, flags.contains(.capsLock), capsToggles, !modifiers.contains(.shift) {
                turnCapsLockOff()
                englishMode.toggle()
                if englishMode && composing { commit(client) }
                ModeBadge.shared.show(english: englishMode, client: client)
                return false
            }
            if flags.contains(.capsLock) && composing { commit(client) }
            return false
        }
        guard event.type == .keyDown else { return false }
        shiftTap = false

        // Caps Lock works as macOS's own: the key goes to the app, so letters come out in capitals.
        if flags.contains(.capsLock) {
            if composing { commit(client) }
            return false
        }

        if englishMode { return false }

        // Option + digit while composing: forget the learned candidate at that position.
        if flags.contains(.option), !flags.contains(.command), !flags.contains(.control), composing,
           let d = event.charactersIgnoringModifiers.flatMap({ Int($0) }), (1...9).contains(d) {
            if zsp_session_forget(session, UInt32(page * pageSize + d - 1)) != 0 { update(client) } else { NSSound.beep() }
            return true
        }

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
        case 49:  // space: pick the highlighted candidate after ← →, else commit the best conversion
            guard composing else { return false }
            if movedSelection, let s = candidatesWindow.selectedCandidateString()?.string,
               let i = candidates.firstIndex(of: s) {
                select(i, client)
            } else if zsp_session_input(session, 0x20) != 0 {
                update(client) // 注音: space is the first tone when the last syllable has none
            } else {
                commit(client)
            }
            return true
        case 123, 124:  // ← → previous / next candidate
            guard composing else { return false }
            if candidates.isEmpty { NSSound.beep(); return true }
            candidatesWindow.interpretKeyEvents([event])
            movedSelection = true
            return true
        case 125, 126:  // ↓ ↑ next / previous page of candidates
            guard composing else { return false }
            let next = page + (event.keyCode == 125 ? 1 : -1)
            if next >= 0, next * pageSize < allCandidates.count { showPage(next) } else { NSSound.beep() }
            return true
        case 48:  // Tab / Shift+Tab: move to the next / previous word of the sentence to fix it
            guard composing else { return false }
            if zsp_session_move(session, flags.contains(.shift) ? -1 : 1) != 0 { update(client) } else { NSSound.beep() }
            return true
        default:
            break
        }

        guard let chars = event.characters, chars.unicodeScalars.count == 1,
              let scalar = chars.unicodeScalars.first else { return composing }
        let c = Character(scalar)

        // Digits while composing: Shift + digit = tone, plain digit = pick a candidate
        // (the other way round with 數字鍵打聲調 on).
        if composing, let d = digitKeys[event.keyCode], let base = String(d).unicodeScalars.first {
            let toneDigits = zsp_digit_keys() != 0
            if flags.contains(.shift) != toneDigits {
                if zsp_session_input(session, base.value) != 0 {
                    update(client)
                } else if toneDigits {
                    // not a tone here (e.g. one was typed already): send the sentence, then the digit
                    commit(client)
                    return false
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
            update(client)
            return true
        }
        // 注音 keyboards have ㄝ ㄡ on , . : Shift gives the comma and full stop
        if (c == "<" || c == ">"), zsp_is_scheme_key(c == "<" ? 0x2C : 0x2E) != 0 {
            if composing { commit(client) }
            insert(c == "<" ? "，" : "。", client)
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
        movedSelection = false
        let pre = take(zsp_session_preedit(session)) ?? ""
        let marked = NSMutableAttributedString(string: pre, attributes: [.underlineStyle: NSUnderlineStyle.single.rawValue])
        var start: UInt32 = 0, len: UInt32 = 0
        if zsp_session_focus(session, &start, &len) != 0, Int(start + len) <= pre.utf16.count, len > 0 {
            marked.addAttribute(.underlineStyle, value: NSUnderlineStyle.thick.rawValue,
                                range: NSRange(location: Int(start), length: Int(len)))
        }
        client.setMarkedText(marked, selectionRange: NSRange(location: pre.utf16.count, length: 0), replacementRange: noRange)
        allCandidates = pre.isEmpty ? [] : (take(zsp_session_candidates(session, UInt32(pageSize * 10))) ?? "")
            .split(separator: "\n").map(String.init)
        showPage(0)
    }

    private func showPage(_ p: Int) {
        page = p
        movedSelection = false
        candidates = Array(allCandidates.dropFirst(p * pageSize).prefix(pageSize))
        if candidates.isEmpty {
            candidatesWindow.hide()
        } else {
            candidatesWindow.update()
            candidatesWindow.show()
        }
    }

    private func insert(_ text: String, _ client: IMKTextInput) {
        movedSelection = false
        client.insertText(text, replacementRange: noRange)
        candidates = []
        allCandidates = []
        page = 0
        candidatesWindow.hide()
    }

    private func commit(_ client: IMKTextInput) {
        insert(take(zsp_session_commit(session)) ?? "", client)
    }

    private func select(_ index: Int, _ client: IMKTextInput) {
        // `index` is on the current page
        if let text = take(zsp_session_select(session, UInt32(page * pageSize + index))) {
            insert(text, client)
        } else {
            update(client)
        }
    }

    // MARK: input menu (the menu-bar icon's menu)

    override func menu() -> NSMenu! {
        let menu = NSMenu()
        let header = NSMenuItem(title: "鍵位方案", action: nil, keyEquivalent: "")
        header.isEnabled = false
        menu.addItem(header)
        let current = take(zsp_current_scheme()) ?? ""
        for line in (take(zsp_schemes()) ?? "").split(separator: "\n") {
            let parts = line.split(separator: "\t", maxSplits: 1).map(String.init)
            guard parts.count == 2 else { continue }
            // 大千式's digit keys collide with digit candidate selection for now
            let title = parts[0] == "daqian" ? "大千式（實驗）" : parts[1]
            let item = NSMenuItem(title: title, action: #selector(pickScheme(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = parts[0]
            item.state = parts[0] == current ? .on : .off
            item.indentationLevel = 1
            menu.addItem(item)
        }
        menu.addItem(.separator())
        let tones = NSMenuItem(title: "數字鍵打聲調（Shift＋數字選字）", action: #selector(toggleToneDigits(_:)), keyEquivalent: "")
        tones.target = self
        tones.state = zsp_tone_digits() != 0 ? .on : .off
        menu.addItem(tones)
        let shift = NSMenuItem(title: "單按 Shift 切換中英", action: #selector(toggleShiftSwitch(_:)), keyEquivalent: "")
        shift.target = self
        shift.state = shiftToggles ? .on : .off
        menu.addItem(shift)
        let caps = NSMenuItem(title: "Caps Lock 切換中英（Shift＋Caps Lock 鎖大寫）", action: #selector(toggleCapsSwitch(_:)), keyEquivalent: "")
        caps.target = self
        caps.state = capsToggles ? .on : .off
        menu.addItem(caps)
        menu.addItem(.separator())
        let sync = NSMenuItem(title: "同步…", action: #selector(openSync(_:)), keyEquivalent: "")
        sync.target = self
        menu.addItem(sync)
        let open = NSMenuItem(title: "打開資料夾", action: #selector(openDataFolder(_:)), keyEquivalent: "")
        open.target = self
        menu.addItem(open)
        return menu
    }

    /// IMK calls menu actions with a dictionary holding the menu item, not the item itself.
    private func menuItem(_ sender: Any?) -> NSMenuItem? {
        if let item = sender as? NSMenuItem { return item }
        return (sender as? [AnyHashable: Any])?[kIMKCommandMenuItemName] as? NSMenuItem
    }

    @objc func pickScheme(_ sender: Any?) {
        guard let id = menuItem(sender)?.representedObject as? String else { return }
        if composing, let client = self.client() { commit(client) }
        zsp_session_cancel(session)
        if zsp_set_scheme(id) == 0 { NSSound.beep() }
    }

    @objc func toggleToneDigits(_ sender: Any?) {
        zsp_set_tone_digits(zsp_tone_digits() != 0 ? 0 : 1)
    }

    @objc func toggleShiftSwitch(_ sender: Any?) {
        shiftToggles.toggle()
        if !shiftToggles && !capsToggles { englishMode = false }  // don't leave it stuck in English
    }

    @objc func toggleCapsSwitch(_ sender: Any?) {
        capsToggles.toggle()
        if !shiftToggles && !capsToggles { englishMode = false }
    }

    @objc func openSync(_ sender: Any?) {
        if composing, let client = self.client() { commit(client) }
        SyncController.shared.showWindow()
    }

    override func activateServer(_ sender: Any!) {
        super.activateServer(sender)
        SyncController.shared.autoSyncIfDue()
    }

    @objc func openDataFolder(_ sender: Any?) {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("ZhuyinShuangpin")
        NSWorkspace.shared.open(dir)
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
