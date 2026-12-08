// 試打: the real keyboard view inside the app, typing into a preview line. Lets people try
// the keyboard before enabling it, and lets us screenshot/test it on the simulator.
import SwiftUI
import UIKit

final class PreviewHost: ObservableObject, KeyboardHost {
    @Published var committed = ""
    @Published var marked = ""

    func setMarked(_ text: String) { marked = text }
    func commitMarked(_ text: String) {
        committed += text
        marked = ""
    }
    func insert(_ text: String) { committed += text }
    func deleteBackward() {
        if !committed.isEmpty { committed.removeLast() }
    }
    // the preview's cursor is always at the end
    var textBeforeCursor: String? { committed }
}

struct PreviewScreen: View {
    @StateObject private var host = PreviewHost()

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    Text("在下面的鍵盤上打字試試：每個字兩鍵，打字時顯示注音，第一個候選字是整句，空白送出。詞庫沒有的詞，一個字一個字選，下次就會記成詞。")
                        .font(.footnote).foregroundStyle(.secondary)
                    (Text(host.committed)
                        + Text(host.marked).underline().foregroundColor(Color(Palette.initial)))
                        .font(.title2)
                        .frame(maxWidth: .infinity, minHeight: 120, alignment: .topLeading)
                        .padding(12)
                        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
                        .accessibilityIdentifier("preview-text")
                    HStack {
                        Text("記憶體 \(memoryMB()) MB").font(.caption2).foregroundStyle(.secondary)
                        Spacer()
                        Button("清除") { host.committed = ""; host.marked = "" }.font(.footnote)
                    }
                }
                .padding()
            }
            KeyboardRepresentable(host: host)
                .frame(height: KeyboardRepresentable.height)
        }
        .background(Color(.systemBackground))
    }
}

struct KeyboardRepresentable: UIViewRepresentable {
    static let height: CGFloat = KeyboardView.barHeight + 4 * 52 + 6
    let host: PreviewHost

    func makeUIView(context: Context) -> KeyboardView {
        let logic = KeyboardLogic()
        logic.host = host
        let v = KeyboardView(logic: logic)
        v.showsGlobe = false
        // `-demo vswf` types those keys (screenshots / quick checks)
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-demo"), i + 1 < args.count {
            for c in args[i + 1] { logic.tap(c == " " ? .space : .char(c)) }
        }
        context.coordinator.logic = logic
        return v
    }

    func updateUIView(_ uiView: KeyboardView, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator() }
    final class Coordinator { var logic: KeyboardLogic? }
}

/// This process's physical memory footprint, in MB.
func memoryMB() -> Int {
    var info = task_vm_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
    let r = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
            task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
        }
    }
    return r == KERN_SUCCESS ? Int(info.phys_footprint / 1_048_576) : 0
}
