// The keyboard extension: hosts KeyboardView and sends text to the app being typed in.
import UIKit

final class KeyboardViewController: UIInputViewController, KeyboardHost {
    // lazy: the engine must not start before we know whether full access is on
    private lazy var logic = KeyboardLogic()
    private lazy var keyboard = KeyboardView(logic: logic)
    private var heightConstraint: NSLayoutConstraint?

    override func viewDidLoad() {
        super.viewDidLoad()
        ZspPaths.keyboardFullAccess = hasFullAccess
        logic.host = self
        keyboard.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(keyboard)
        NSLayoutConstraint.activate([
            keyboard.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            keyboard.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            keyboard.topAnchor.constraint(equalTo: view.topAnchor),
            keyboard.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        let h = view.heightAnchor.constraint(equalToConstant: keyboard.preferredHeight)
        h.priority = .defaultHigh
        h.isActive = true
        heightConstraint = h
        // 雙拼 ↔ 注音 on the keyboard: 注音 has five rows
        keyboard.onPreferredHeightChange = { [weak self] in self?.heightConstraint?.constant = $0 }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        Prefs.keyboardDidAppear(fullAccess: hasFullAccess) // for the app's 開始使用 checklist
        KeyFeedback.reload()
        logic.pairBrackets = Prefs.pairBrackets
        logic.forgetPair()
        // the scheme may have been changed in the app
        let schemeChanged = ZspEngine.syncSchemeFromSettings()
        if schemeChanged { logic.reset() }
        ZspEngine.reloadUserWords() // words the app synced from other devices, words forgotten there
        keyboard.globeTarget = self
        keyboard.showsGlobe = needsInputModeSwitchKey
        keyboard.rebuild()
        keyboard.closeClipPanel()
        heightConstraint?.constant = keyboard.preferredHeight // 注音 has five rows
    }

    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        heightConstraint?.constant = keyboard.preferredHeight
    }

    override func textDidChange(_ textInput: UITextInput?) {
        super.textDidChange(textInput)
        logic.hostTextChanged()
        keyboard.refresh()
    }

    // MARK: KeyboardHost

    func setMarked(_ text: String) {
        textDocumentProxy.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0))
    }

    func commitMarked(_ text: String) {
        textDocumentProxy.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0))
        textDocumentProxy.unmarkText()
    }

    func insert(_ text: String) {
        textDocumentProxy.insertText(text)
    }

    func deleteBackward() {
        textDocumentProxy.deleteBackward()
    }

    var textBeforeCursor: String? { textDocumentProxy.documentContextBeforeInput }
    var textAfterCursor: String? { textDocumentProxy.documentContextAfterInput }
    var returnKeyType: UIReturnKeyType? { textDocumentProxy.returnKeyType }

    var allowsPairs: Bool {
        let p = textDocumentProxy
        if p.isSecureTextEntry == true || p.keyboardType == .URL || p.keyboardType == .emailAddress { return false }
        let plain: [UITextContentType] = [.URL, .emailAddress, .username, .password, .newPassword, .oneTimeCode]
        return !plain.contains { $0 == p.textContentType }
    }

    func moveCursor(by offset: Int) {
        textDocumentProxy.adjustTextPosition(byCharacterOffset: offset)
    }
}
