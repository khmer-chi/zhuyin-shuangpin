// 學過的詞 (see, search, forget, reset) and 常用語 (edit, add, reorder, delete) in the app.
// Both are shared with the keyboard: forgetting writes a tombstone the keyboard applies next
// time it appears (Tombstones in Prefs.swift); phrases live in the App Group (Clips).
import SwiftUI

final class LearnedWordsModel: ObservableObject {
    @Published private(set) var words: [LearnedWords.Entry] = []
    @Published var message: String?

    func load() {
        ZspEngine.reloadUserWords() // what the keyboard learned since
        words = LearnedWords.list()
    }

    func forget(_ e: LearnedWords.Entry) {
        if LearnedWords.forget(e) {
            words.removeAll { $0 == e }
            message = "已忘記「\(e.word)」"
        }
    }

    func reset() {
        let n = LearnedWords.reset()
        words = []
        message = "已清除 \(n) 個學過的詞"
    }
}

struct LearnedWordsView: View {
    @StateObject private var model = LearnedWordsModel()
    @State private var query = ""
    @State private var confirmReset = false

    private var shown: [LearnedWords.Entry] {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return model.words }
        let plain = q.replacingOccurrences(of: " ", with: "")
        return model.words.filter { $0.word.contains(q) || $0.zhuyin.replacingOccurrences(of: " ", with: "").contains(plain) }
    }

    var body: some View {
        List {
            Section {
                if model.words.isEmpty {
                    Text("還沒有學過的詞。詞庫沒有的詞，一個字一個字選過一次，下次就會記成詞；常選的字也會排到前面。")
                        .foregroundStyle(.secondary)
                }
                ForEach(shown) { e in
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(e.word).font(.title3)
                            Text(e.zhuyin).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Text("選過 \(e.count) 次").font(.caption).foregroundStyle(.secondary)
                    }
                    .accessibilityElement(children: .combine)
                    .swipeActions {
                        Button("忘記", role: .destructive) { model.forget(e) }
                    }
                    .accessibilityAction(named: "忘記這個詞") { model.forget(e) }
                }
            } footer: {
                if !model.words.isEmpty {
                    Text("往左滑可以忘記一個詞。打字時長按有小圓點的候選字也可以。鍵盤下次出現時會跟著忘記（鍵盤要開「完整取用」才能和 App 共用學過的詞）。")
                }
            }
            if !model.words.isEmpty {
                Section {
                    Button("全部重設…", role: .destructive) { confirmReset = true }
                }
            }
        }
        .navigationTitle("學過的詞")
        .searchable(text: $query, prompt: "搜尋詞或注音")
        .onAppear { model.load() }
        .refreshable { model.load() }
        .confirmationDialog("忘記全部 \(model.words.count) 個學過的詞？", isPresented: $confirmReset, titleVisibility: .visible) {
            Button("全部忘記", role: .destructive) { model.reset() }
            Button("取消", role: .cancel) {}
        } message: {
            Text("選字順序會回到剛安裝時。這台裝置的鍵盤下次出現時也會清掉；有開同步的話，其他裝置不受影響。")
        }
        .overlay(alignment: .bottom) {
            if let m = model.message {
                Text(m).font(.footnote).padding(.horizontal, 14).padding(.vertical, 8)
                    .background(Capsule().fill(Color(.secondarySystemBackground)))
                    .padding(.bottom, 16)
                    .task {
                        try? await Task.sleep(nanoseconds: 2_000_000_000)
                        model.message = nil
                    }
            }
        }
    }
}

struct PhrasesView: View {
    @State private var phrases: [String] = []
    @State private var editing: String?
    @State private var draft = ""
    @State private var adding = false
    @State private var error: String?
    private let clips = Clips()

    var body: some View {
        List {
            Section {
                ForEach(phrases, id: \.self) { p in
                    Button {
                        draft = p
                        editing = p
                    } label: {
                        Text(p).foregroundStyle(.primary).lineLimit(3)
                    }
                    .accessibilityHint("修改")
                }
                .onDelete { idx in
                    for i in idx { clips.removePhrase(phrases[i]) }
                    reload()
                }
                .onMove { from, to in
                    var list = phrases
                    list.move(fromOffsets: from, toOffset: to)
                    clips.phrases = list
                    reload()
                }
                Button {
                    draft = ""
                    adding = true
                } label: {
                    Label("新增常用語", systemImage: "plus")
                }
            } footer: {
                Text("在鍵盤的 📋 → 常用語 點一下就打出來。這裡和試打、鍵盤共用（鍵盤要開「完整取用」才讀得到 App 這邊的常用語）。")
            }
        }
        .navigationTitle("常用語")
        .toolbar { EditButton() }
        .onAppear(perform: reload)
        .sheet(isPresented: Binding(get: { editing != nil || adding }, set: { if !$0 { editing = nil; adding = false } })) {
            NavigationStack {
                Form {
                    TextField("常用語", text: $draft, axis: .vertical).lineLimit(3...8)
                    if let error { Text(error).foregroundStyle(.red).font(.footnote) }
                }
                .navigationTitle(adding ? "新增常用語" : "修改常用語")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("取消") { editing = nil; adding = false; error = nil }
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("儲存") { save() }
                            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
            .presentationDetents([.medium])
        }
    }

    private func reload() { phrases = clips.phrases }

    private func save() {
        let ok: Bool
        if let old = editing {
            ok = clips.editPhrase(old, to: draft)
        } else {
            ok = clips.addPhrase(draft.trimmingCharacters(in: .whitespacesAndNewlines))
        }
        guard ok else {
            error = "已經有一樣的常用語了。"
            return
        }
        error = nil
        editing = nil
        adding = false
        reload()
    }
}

/// 按鍵觸覺、按鍵音、放大預覽、成對括號: saved in the App Group for the keyboard.
struct KeyboardSettingsSection: View {
    @State private var haptics = Prefs.haptics
    @State private var clicks = Prefs.clicks
    @State private var preview = Prefs.keyPreview
    @State private var pairs = Prefs.pairBrackets

    var body: some View {
        Section {
            Toggle("按鍵觸覺", isOn: $haptics).onChange(of: haptics) { Prefs.haptics = $0; KeyFeedback.reload() }
            Toggle("按鍵音", isOn: $clicks).onChange(of: clicks) { Prefs.clicks = $0; KeyFeedback.reload() }
            Toggle("按鍵放大預覽", isOn: $preview).onChange(of: preview) { Prefs.keyPreview = $0; KeyFeedback.reload() }
            Toggle(isOn: $pairs) {
                Text("成對括號")
                Text("打「會自動補上」，游標停在中間；再按一次」就跳出去").font(.footnote).foregroundStyle(.secondary)
            }
            .onChange(of: pairs) { Prefs.pairBrackets = $0 }
            NavigationLink { LearnedWordsView() } label: { Label("學過的詞", systemImage: "text.book.closed") }
            NavigationLink { PhrasesView() } label: { Label("常用語", systemImage: "text.quote") }
        } header: {
            Text("鍵盤")
        } footer: {
            Text("觸覺要開「完整取用」才有（iOS 的限制）。按鍵音也跟著「設定 › 聲音與觸覺 › 鍵盤回饋」。")
        }
    }
}
