// 試打: the real keyboard view inside the app, typing into a preview line. Lets people try
// the keyboard before enabling it, and lets us screenshot/test it on the simulator.
import SwiftUI
import UIKit

/// A small text field: text with a cursor (◀ ▶ move it), so 清前 and 清後 both work.
final class PreviewHost: ObservableObject, KeyboardHost {
    @Published var text = ""
    /// in Characters
    @Published var cursor = 0
    @Published var marked = ""

    /// ◀ ▶ or 清除 (not the keyboard) moved the cursor
    var onUserMove: (() -> Void)?

    var before: String { String(text.prefix(cursor)) }
    var after: String { String(text.dropFirst(cursor)) }

    func setMarked(_ t: String) { marked = t }
    func commitMarked(_ t: String) {
        marked = ""
        insert(t)
    }
    func insert(_ t: String) {
        let i = text.index(text.startIndex, offsetBy: min(cursor, text.count))
        text.insert(contentsOf: t, at: i)
        cursor += t.count
    }
    func deleteBackward() {
        guard cursor > 0, cursor <= text.count else { return }
        text.remove(at: text.index(text.startIndex, offsetBy: cursor - 1))
        cursor -= 1
    }
    var textBeforeCursor: String? { before }
    var textAfterCursor: String? { after }
    func moveCursor(by offset: Int) {
        // UTF-16 units, like textDocumentProxy
        let units = before.utf16.count + offset
        let all = Array(text.utf16)
        let n = max(0, min(units, all.count))
        cursor = String(decoding: all.prefix(n), as: UTF16.self).count
    }
    func userMove(by offset: Int) {
        moveCursor(by: offset)
        onUserMove?()
    }
    func clear() {
        text = ""; cursor = 0; marked = ""
        onUserMove?()
    }
}

struct PreviewScreen: View {
    @StateObject private var host = PreviewHost()
    /// bumped when the tab appears, so the keyboard picks up a scheme changed in 鍵位
    @State private var appeared = 0
    @State private var keyboardHeight = KeyboardView.preferredHeight(for: UITraitCollection.current,
                                                                       zhuyin: ZspEngine.currentScheme == "zhuyin")

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    Text("在下面的鍵盤上打字試試：每個字兩鍵，打字時顯示注音，第一個候選字是整句，空白送出。詞庫沒有的詞，一個字一個字選，下次就會記成詞。")
                        .font(.footnote).foregroundStyle(.secondary)
                    (Text(host.before)
                        + Text(host.marked).underline().foregroundColor(Color(Palette.initial))
                        + Text("|").foregroundColor(Color(Palette.final))
                        + Text(host.after))
                        .font(.title2)
                        .frame(maxWidth: .infinity, minHeight: 120, alignment: .topLeading)
                        .padding(12)
                        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
                        .accessibilityIdentifier("preview-text")
                    HStack(spacing: 16) {
                        Button { host.userMove(by: -(host.before.last.map { String($0).utf16.count } ?? 0)) } label: {
                            Image(systemName: "chevron.left")
                        }
                        .accessibilityLabel("游標左移")
                        .disabled(host.cursor == 0 || !host.marked.isEmpty)
                        Button { host.userMove(by: host.after.first.map { String($0).utf16.count } ?? 0) } label: {
                            Image(systemName: "chevron.right")
                        }
                        .accessibilityLabel("游標右移")
                        .disabled(host.cursor >= host.text.count || !host.marked.isEmpty)
                        Text("移動游標，試試「清前」「清後」（長按）").font(.caption).foregroundStyle(.secondary)
                        Spacer()
                        Button("清除") { host.clear() }.font(.footnote)
                    }
                }
                .padding()
            }
            KeyboardRepresentable(host: host, height: $keyboardHeight, appeared: appeared)
                .frame(height: keyboardHeight)
        }
        .background(Color(.systemBackground))
        .onAppear { appeared += 1 }
    }
}

struct KeyboardRepresentable: UIViewRepresentable {
    let host: PreviewHost
    @Binding var height: CGFloat
    var appeared = 0

    func makeUIView(context: Context) -> KeyboardView {
        let logic = KeyboardLogic()
        logic.host = host
        host.onUserMove = { [weak logic] in logic?.forgetPair() }
        let v = KeyboardView(logic: logic)
        v.showsGlobe = false
        v.onPreferredHeightChange = { h in DispatchQueue.main.async { height = h } }
        // `-demo vswf` types those keys (screenshots / quick checks)
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-demo"), i + 1 < args.count {
            for c in args[i + 1] { logic.tap(c == " " ? .space : .char(c)) }
        }
        context.coordinator.logic = logic
        context.coordinator.scheme = ZspEngine.currentScheme
        return v
    }

    func updateUIView(_ v: KeyboardView, context: Context) {
        // the scheme may have been changed in 鍵位
        let scheme = ZspEngine.currentScheme
        if context.coordinator.scheme != scheme {
            context.coordinator.scheme = scheme
            context.coordinator.logic?.reset()
            v.rebuild()
        }
        KeyFeedback.reload()
        if let logic = context.coordinator.logic, logic.pairBrackets != Prefs.pairBrackets {
            logic.pairBrackets = Prefs.pairBrackets // changed in 關於
            v.refresh()
        }
        let h = v.preferredHeight
        if abs(h - height) > 0.5 { DispatchQueue.main.async { height = h } }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    final class Coordinator {
        var logic: KeyboardLogic?
        var scheme = ""
    }
}
