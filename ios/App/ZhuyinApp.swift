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
                // pick up what the keyboard learned and what other devices synced, quietly
                if p == .active { Task { await SyncModel.shared.sync(quiet: true) } }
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
            StartView().tabItem { Label("開始使用", systemImage: "keyboard") }.tag(Tab.start)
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
    @State private var text = ""

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 14) {
                        Image("Logo").resizable().frame(width: 60, height: 60)
                            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                        VStack(alignment: .leading, spacing: 4) {
                            Text("注音雙拼").font(.title2.bold())
                            Text("每個字只按兩下：第一鍵聲母，第二鍵韻母。").font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 6)
                }
                Section("加入鍵盤") {
                    Step(n: 1, text: "打開「設定」App")
                    Step(n: 2, text: "一般 → 鍵盤 → 鍵盤 → 新增鍵盤…")
                    Step(n: 3, text: "在「第三方鍵盤」選「注音雙拼」")
                    Step(n: 4, text: "打字時按 🌐 切換到注音雙拼")
                    Button("打開設定") {
                        if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                    }
                }
                Section {
                    TextField("加好鍵盤後，在這裡試打", text: $text, axis: .vertical)
                        .lineLimit(3...6)
                } header: {
                    Text("試試看")
                } footer: {
                    Text("「完整取用」可以不開：不開也會學詞，只是學到的詞不會同步到其他裝置。鍵盤本身不連網路。")
                }
            }
            .navigationTitle("開始使用")
        }
    }
}

private struct Step: View {
    let n: Int
    let text: String
    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("\(n)").font(.footnote.bold()).foregroundStyle(.white)
                .frame(width: 22, height: 22).background(Circle().fill(Color.primary))
            Text(text)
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
                    Text("換了之後，下次叫出鍵盤時生效。學過的字詞每種鍵位都通用。")
                }
                Section("鍵位圖") {
                    KeyMapGrid(scheme: scheme)
                        .listRowInsets(EdgeInsets(top: 8, leading: 8, bottom: 8, trailing: 8))
                }
            }
            .navigationTitle("鍵位")
            .onChange(of: scheme) { id in ZspEngine.setScheme(id) }
        }
    }
}

/// Static map of the scheme: letter, 聲母 and 韻母 per key.
struct KeyMapGrid: View {
    let scheme: String
    var body: some View {
        let labels = SchemeLabels.labels(for: scheme)
        VStack(spacing: 6) {
            ForEach(["qwertyuiop", "asdfghjkl;", "zxcvbnm"], id: \.self) { row in
                HStack(spacing: 4) {
                    ForEach(Array(row), id: \.self) { k in
                        if k != ";" || labels[";"] != nil {
                            let l = labels[k] ?? KeyLabels()
                            VStack(spacing: 1) {
                                Text(String(k).uppercased()).font(.system(size: 9)).foregroundStyle(.secondary)
                                Text(l.initials.joined(separator: " ")).font(.system(size: 15, weight: .semibold))
                                    .foregroundStyle(Color(Palette.initial)).minimumScaleFactor(0.5)
                                Text(l.finals.joined(separator: " ")).font(.system(size: 8))
                                    .foregroundStyle(Color(Palette.final)).minimumScaleFactor(0.4).lineLimit(2)
                            }
                            .frame(maxWidth: .infinity, minHeight: 54)
                            .background(RoundedRectangle(cornerRadius: 6).fill(Color(Palette.key)))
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
                Section("資料來源與授權") {
                    Credit(title: "詞頻", detail: "國家教育研究院〈通用詞頻表〉，CC BY")
                    Credit(title: "讀音", detail: "McBopomofo 小麥注音輸入法資料，MIT License")
                    Credit(title: "語言模型", detail: "libchewing 新酷音資料（static_lm），CC BY 4.0")
                    Credit(title: "雙拼鍵位", detail: "參考 RIME rime-double-pinyin 的鍵位規則")
                }
                Section("隱私") {
                    Text("選字與學詞都在手機上進行，鍵盤本身不連網路。打開「完整取用」只是讓 App 讀得到鍵盤學的詞，以便同步。")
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
