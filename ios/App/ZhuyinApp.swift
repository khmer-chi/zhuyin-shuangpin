// Container app: how to turn the keyboard on, scheme choice, a place to try it, credits.
import SwiftUI
import UIKit

@main
struct ZhuyinApp: App {
    @Environment(\.scenePhase) private var phase

    init() {
        ZspEngine.start()
        Store.shared.start() // renewals, refunds, purchases from other devices → the sync server
    }

    var body: some Scene {
        WindowGroup { RootView() }
            .onChange(of: phase) { p in
                // pick up what the keyboard learned (and forgot) and what other devices synced, quietly
                if p == .active {
                    ZspEngine.reloadUserWords()
                    Task { await SyncModel.shared.sync(quiet: true) }
                }
            }
    }
}

enum Tab: String { case start, scheme, preview, practice, about }

struct RootView: View {
    /// `-tab preview` opens a given tab (used for screenshots); `-tab sync` opens 關於 → 同步
    static let launchTab: String? = {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-tab"), i + 1 < args.count else { return nil }
        return args[i + 1]
    }()

    @State private var tab: Tab = launchTab == "sync" ? .about : launchTab.flatMap(Tab.init(rawValue:)) ?? .start

    var body: some View {
        TabView(selection: $tab) {
            StartView(tab: $tab).tabItem { Label("開始使用", systemImage: "keyboard") }.tag(Tab.start)
            SchemeView().tabItem { Label("鍵位", systemImage: "square.grid.3x3") }.tag(Tab.scheme)
            PreviewScreen().tabItem { Label("試打", systemImage: "character.cursor.ibeam") }.tag(Tab.preview)
            PracticeScreen().tabItem { Label("練習", systemImage: "graduationcap") }.tag(Tab.practice)
            AboutView(showSync: Self.launchTab == "sync").tabItem { Label("關於", systemImage: "info.circle") }
                .tag(Tab.about)
        }
        .tint(Color(Palette.initial))
    }
}

struct StartView: View {
    @Binding var tab: Tab
    @Environment(\.scenePhase) private var phase
    @State private var text = ""
    @State private var added = Prefs.keyboardAdded
    @State private var fullAccess = Prefs.keyboardReportedFullAccess
    @State private var showFullAccess = false

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 14) {
                        Image("Logo").resizable().frame(width: 60, height: 60)
                            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 4) {
                            Text("注音雙拼").font(.title2.bold())
                            Text("每個字只按兩下：第一鍵聲母，第二鍵韻母。").font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 6)
                }
                Section {
                    StatusRow(done: added, title: added ? "已加入鍵盤" : "還沒加入鍵盤")
                    if !added {
                        Step(n: 1, text: "點下方「打開設定」")
                        Step(n: 2, text: "點「鍵盤」")
                        Step(n: 3, text: "打開「注音雙拼」")
                        Step(n: 4, text: "回來這裡，打字時按 🌐 切換到注音雙拼")
                    }
                    StatusRow(done: fullAccess, title: fullAccess ? "已開「完整取用」" : "「完整取用」（可不開）",
                              optional: true)
                    Button("什麼是「完整取用」？") { showFullAccess = true }
                    Button("打開設定") {
                        if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                    }
                    .bold()
                } header: {
                    Text("加入鍵盤")
                } footer: {
                    Text("「打開設定」會到這個 App 的設定頁，「鍵盤」就在裡面。")
                }
                Section {
                    TextField(added ? "在這裡試打，按 🌐 換到注音雙拼" : "加好鍵盤後，在這裡試打", text: $text, axis: .vertical)
                        .lineLimit(3...6)
                } header: {
                    Text("試試看")
                }
                Section {
                    Button { tab = .scheme } label: {
                        Label("看鍵位：每個鍵代表哪個聲母、韻母", systemImage: "square.grid.3x3")
                    }
                    Button { tab = .practice } label: {
                        Label(added ? "下一步：去練習" : "還沒加鍵盤也能先練習", systemImage: "graduationcap")
                    }
                } header: {
                    Text("開始上手")
                } footer: {
                    Text("剛開始會比較慢，每天練 3 分鐘，約一兩週就順手。")
                }
            }
            .navigationTitle("開始使用")
            .onAppear(perform: refreshStatus)
            .onChange(of: phase) { if $0 == .active { refreshStatus() } }
            .sheet(isPresented: $showFullAccess) { FullAccessInfo() }
        }
    }

    private func refreshStatus() {
        added = Prefs.keyboardAdded
        fullAccess = Prefs.keyboardReportedFullAccess
    }
}

private struct Step: View {
    let n: Int
    let text: String
    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("\(n)").font(.footnote.bold()).foregroundStyle(Color(.systemBackground))
                .frame(width: 22, height: 22).background(Circle().fill(Color.primary))
            Text(text)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct StatusRow: View {
    let done: Bool
    let title: String
    var optional = false
    var body: some View {
        Label {
            Text(title)
        } icon: {
            Image(systemName: done ? "checkmark.circle.fill" : optional ? "circle.dashed" : "circle")
                .foregroundStyle(done ? Color.green : Color.secondary)
        }
        .accessibilityElement(children: .combine)
    }
}

/// What 「允許完整取用」 does here, before iOS shows its warning.
struct FullAccessInfo: View {
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            List {
                Section("不開也可以") {
                    Text("打字、選字、學詞都照常，學過的詞存在鍵盤自己那邊。")
                }
                Section("開了才有") {
                    Label("📋 貼上剪貼簿", systemImage: "doc.on.clipboard")
                    Label("鍵盤和 App 共用學過的詞、常用語，並能同步到其他裝置", systemImage: "arrow.triangle.2.circlepath")
                    Label("按鍵觸覺", systemImage: "hand.tap")
                }
                Section("iOS 會跳出的警告") {
                    Text("打開時 iOS 會說「完整取用可讓開發者傳送你輸入的任何內容，包含信用卡號碼與地址」。這是 iOS 對所有第三方鍵盤一律顯示的文字。")
                    Text("注音雙拼的鍵盤本身不連網路，打的字不會離開這台裝置；選字與學詞都在裝置上進行。同步是在 App 裡、端對端加密。")
                }
                Section("怎麼開") {
                    Text("設定 → 注音雙拼 → 鍵盤 → 打開「允許完整取用」")
                }
            }
            .navigationTitle("完整取用")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("好") { dismiss() } } }
        }
    }
}

struct SchemeView: View {
    @State private var scheme = ZspEngine.currentScheme

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Picker("鍵位方案", selection: $scheme) {
                        ForEach(iosSchemes) { Text($0.name).tag($0.id) }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                } footer: {
                    Text("換了之後，下次叫出鍵盤時就會換過來。鍵盤上的「⇄注音」也能隨時切到注音（大千），再按一次切回。學過的字詞每種鍵位都通用。")
                }
                Section("鍵位圖") {
                    KeyMapGrid(scheme: scheme)
                        .listRowInsets(EdgeInsets(top: 8, leading: 8, bottom: 8, trailing: 8))
                }
            }
            .navigationTitle("鍵位")
            .onChange(of: scheme) { id in ZspEngine.setScheme(id) }
            .onAppear { scheme = ZspEngine.currentScheme } // may have been switched with ⇄ in 試打
        }
    }
}

/// Static map of the scheme: letter, 聲母 and 韻母 per key (sizes follow Dynamic Type).
struct KeyMapGrid: View {
    let scheme: String
    @ScaledMetric(relativeTo: .caption2) private var letterSize: CGFloat = 10
    @ScaledMetric(relativeTo: .body) private var initialSize: CGFloat = 16
    @ScaledMetric(relativeTo: .caption) private var finalSize: CGFloat = 12

    var body: some View {
        let labels = SchemeLabels.labels(for: scheme)
        VStack(spacing: 6) {
            ForEach(["qwertyuiop", "asdfghjkl;", "zxcvbnm"], id: \.self) { row in
                HStack(spacing: 3) {
                    ForEach(Array(row), id: \.self) { k in
                        if k != ";" || labels[";"] != nil {
                            let l = labels[k] ?? KeyLabels()
                            VStack(spacing: 1) {
                                Text(String(k).uppercased()).font(.system(size: letterSize)).foregroundStyle(.secondary)
                                Text(l.initials.joined(separator: " ")).font(.system(size: initialSize, weight: .semibold))
                                    .foregroundStyle(Color(Palette.initial)).minimumScaleFactor(0.6).lineLimit(1)
                                // one final per line, so two on a key stay readable
                                Text(l.finals.joined(separator: "\n")).font(.system(size: finalSize))
                                    .foregroundStyle(Color(Palette.final)).minimumScaleFactor(0.7)
                                    .lineLimit(3).multilineTextAlignment(.center)
                            }
                            .frame(maxWidth: .infinity, minHeight: 64)
                            .padding(.vertical, 2)
                            .background(RoundedRectangle(cornerRadius: 6).fill(Color(Palette.key)))
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel("\(String(k).uppercased())：聲母 \(l.initials.joined(separator: "、"))，韻母 \(l.finals.joined(separator: "、"))")
                        }
                    }
                }
            }
        }
        .padding(6)
        .background(RoundedRectangle(cornerRadius: 10).fill(Color(Palette.board)))
    }
}

struct AboutView: View {
    @State var showSync = false
    @ObservedObject private var sync = SyncModel.shared

    var body: some View {
        NavigationStack {
            List {
                Section {
                    NavigationLink {
                        SyncView()
                    } label: {
                        LabeledContent {
                            Text(sync.ready ? "已開啟" : "未開啟")
                        } label: {
                            Label("同步學過的詞", systemImage: "arrow.triangle.2.circlepath")
                        }
                    }
                } footer: {
                    Text("在 iPhone、iPad、Mac 之間同步，端對端加密。")
                }
                KeyboardSettingsSection()
                Section("資料來源與授權") {
                    Credit(title: "詞頻", detail: "國家教育研究院〈通用詞頻表〉，CC BY")
                    Credit(title: "讀音", detail: "McBopomofo 小麥注音輸入法資料，MIT License")
                    Credit(title: "語言模型", detail: "libchewing 新酷音資料（static_lm），CC BY 4.0")
                    Credit(title: "雙拼鍵位", detail: "參考 RIME rime-double-pinyin 的鍵位規則")
                }
                Section("隱私") {
                    Text("選字與學詞都在裝置上進行，鍵盤本身不連網路。打開「完整取用」是為了讓鍵盤能貼上剪貼簿、震動回饋，並和 App 共用學過的詞與常用語（以便同步）。")
                }
                Section {
                    Link("zhuyin.taiwan.im", destination: URL(string: "https://zhuyin.taiwan.im")!)
                    Text("版本 \(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")")
                        .foregroundStyle(.secondary)
                }
            }
            .navigationTitle("關於")
            .navigationDestination(isPresented: $showSync) { SyncView() }
        }
    }
}

private struct Credit: View {
    let title: String
    let detail: String
    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.subheadline.bold())
            Text(detail).font(.footnote).foregroundStyle(.secondary)
        }
    }
}
