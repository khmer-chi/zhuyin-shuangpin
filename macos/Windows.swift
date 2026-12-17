// The menu's windows besides 同步: 鍵位圖 (also the one-time welcome) and 學過的詞.
import Cocoa

/// The input method is a background-only app: it becomes a (Dock-less) regular one while one
/// of its windows is open, and goes back when the last one closes.
enum AppWindows {
    static func bringUp(_ w: NSWindow) {
        NSApp.setActivationPolicy(.accessory)
        NSApp.activate(ignoringOtherApps: true)
        w.makeKeyAndOrderFront(nil)
    }

    static func closing(_ w: NSWindow) {
        let others = NSApp.windows.contains { $0 !== w && $0.isVisible && !($0 is NSPanel) }
        if !others { NSApp.setActivationPolicy(.prohibited) }
    }
}

/// A scheme's keys, read from its JSON (built-in schemes ship in Resources/schemes; 自訂 is
/// scheme.json in the user folder): key → the initials / finals / zero-initial starts it types.
struct SchemeMap {
    let name: String
    var initials: [Character: [String]] = [:]
    var finals: [Character: [String]] = [:]
    var zero: [Character: [String]] = [:]
    /// tone number 1…5 → key
    var tones: [(Int, Character)] = []

    static func current() -> SchemeMap? {
        let id = take(zsp_current_scheme()) ?? "ziranma"
        let url = id == "custom"
            ? dataDir.appendingPathComponent("scheme.json")
            : Bundle.main.resourceURL?.appendingPathComponent("schemes/\(id).json")
        guard let url, let data = try? Data(contentsOf: url),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        return SchemeMap(json: json)
    }

    init(json: [String: Any]) {
        name = json["name"] as? String ?? "自訂"
        func group(_ key: String) -> [Character: [String]] {
            var out: [Character: [String]] = [:]
            // a stable order: the order of the Zhuyin table
            let pairs = (json[key] as? [String: String] ?? [:]).sorted { Self.order($0.key).lexicographicallyPrecedes(Self.order($1.key)) }
            for (zhuyin, k) in pairs {
                guard let c = k.lowercased().first else { continue }
                out[c, default: []].append(zhuyin.isEmpty ? "ㄭ" : zhuyin)
            }
            return out
        }
        initials = group("init")
        finals = group("fin")
        zero = group("zero")
        tones = (json["tone"] as? [String: String] ?? [:]).compactMap { t, k in
            guard let n = Int(t), let c = k.first else { return nil }
            return (n, c)
        }.sorted { $0.0 < $1.0 }
    }

    private static let table = Array("ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦ")
    private static func order(_ s: String) -> [Int] {
        s.map { table.firstIndex(of: $0) ?? 99 }
    }
}

// MARK: 鍵位圖

final class KeymapController: NSObject, NSWindowDelegate {
    static let shared = KeymapController()
    private var window: NSWindow?
    private var welcome = false

    func showWindow(welcome: Bool) {
        self.welcome = welcome
        if window == nil {
            let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 400),
                             styleMask: [.titled, .closable], backing: .buffered, defer: false)
            w.isReleasedWhenClosed = false
            w.delegate = self
            window = w
        }
        rebuild()
        window?.center()
        if let window { AppWindows.bringUp(window) }
    }

    func reloadIfVisible() {
        if window?.isVisible == true { rebuild() }
    }

    func windowWillClose(_ notification: Notification) {
        if let window { AppWindows.closing(window) }
    }

    private static let initialColor = NSColor(red: 0.78, green: 0.25, blue: 0.17, alpha: 1)
    private static let finalColor = NSColor.systemBlue

    private func rebuild() {
        guard let window else { return }
        let map = SchemeMap.current()
        window.title = welcome ? "歡迎使用注音雙拼" : "鍵位圖 — \(map?.name ?? "")"
        var views: [NSView] = []
        func text(_ s: String, size: CGFloat = 13, bold: Bool = false, secondary: Bool = false) -> NSTextField {
            let l = NSTextField(wrappingLabelWithString: s)
            l.font = bold ? .boldSystemFont(ofSize: size) : .systemFont(ofSize: size)
            if secondary { l.textColor = .secondaryLabelColor }
            l.preferredMaxLayoutWidth = 640
            return l
        }
        if welcome {
            views.append(text("注音雙拼已經可以用了", size: 17, bold: true))
            views.append(text("每個字打兩鍵：第一鍵是聲母，第二鍵是韻母。打完一句按空白或 Enter 送出；數字 1–9 選字。"
                + "\n← → 或 Tab 移到句子裡的其他詞，↓ 或空白展開那個詞的候選；⌥＋數字忘記選錯學到的詞。"
                + (MacSettings.shiftToggles ? "\n單按一下 Shift 切換中／英文（英文時游標下方會顯示「英」）。" : "")
                + (MacSettings.pairBrackets && MacSettings.fullWidthPunctuation ? "\n打「會自動補上」，游標停在中間；再按一次」就跳出去。" : "")
                + "\n這張鍵位圖之後可以從選單列的 ㄓ 選單 →「鍵位圖…」再打開。"))
        }
        guard let map else {
            views.append(text("讀不到目前鍵位方案的資料。", secondary: true))
            finish(window, views)
            return
        }
        views.append(text(map.name, size: 15, bold: true))
        let legend = NSMutableAttributedString(string: "每個鍵：")
        legend.append(NSAttributedString(string: "紅字＝聲母（第一鍵）", attributes: [.foregroundColor: Self.initialColor]))
        legend.append(NSAttributedString(string: "，"))
        legend.append(NSAttributedString(string: "藍字＝韻母（第二鍵）", attributes: [.foregroundColor: Self.finalColor]))
        legend.append(NSAttributedString(string: "，灰字＝沒有聲母的字的第一鍵。ㄭ＝空韻（ㄓㄔㄕㄖㄗㄘㄙ 單獨成字）。"))
        legend.addAttribute(.font, value: NSFont.systemFont(ofSize: 12), range: NSRange(location: 0, length: legend.length))
        let legendLabel = NSTextField(wrappingLabelWithString: "")
        legendLabel.attributedStringValue = legend
        legendLabel.preferredMaxLayoutWidth = 640
        views.append(legendLabel)

        let used = Set(map.initials.keys).union(map.finals.keys).union(map.zero.keys)
        var rows = ["qwertyuiop", "asdfghjkl;", "zxcvbnm,./"]
        if used.contains(where: { $0.isNumber || $0 == "-" }) { rows.insert("1234567890-", at: 0) }
        let grid = NSStackView()
        grid.orientation = .vertical
        grid.alignment = .leading
        grid.spacing = 4
        for (r, row) in rows.enumerated() {
            let line = NSStackView()
            line.orientation = .horizontal
            line.spacing = 4
            // staggered like a keyboard
            let indent = NSView()
            indent.widthAnchor.constraint(equalToConstant: CGFloat(r == 0 || rows.count == 3 ? r : r - 1) * 18).isActive = true
            line.addArrangedSubview(indent)
            for k in row { line.addArrangedSubview(keyCell(k, map)) }
            grid.addArrangedSubview(line)
        }
        views.append(grid)

        if !map.tones.isEmpty {
            let marks = [1: "一聲", 2: "二聲ˊ", 3: "三聲ˇ", 4: "四聲ˋ", 5: "輕聲˙"]
            let list = map.tones.map { "\(marks[$0.0] ?? "\($0.0)")＝\($0.1 == " " ? "空白" : String($0.1))" }.joined(separator: "　")
            let how = zsp_digit_keys() != 0
                ? (zsp_tone_digits() != 0 ? "（直接按數字；選字用 Shift＋數字）" : "")
                : "（Shift＋數字，可省略）"
            views.append(text("聲調：\(list)\(how)", size: 12, secondary: true))
        }
        finish(window, views)
    }

    private func keyCell(_ k: Character, _ map: SchemeMap) -> NSView {
        let s = NSMutableAttributedString()
        let para = NSMutableParagraphStyle()
        para.alignment = .center
        para.lineBreakMode = .byWordWrapping
        s.append(NSAttributedString(string: k.uppercased() + "\n", attributes: [
            .font: NSFont.monospacedSystemFont(ofSize: 11, weight: .bold), .foregroundColor: NSColor.tertiaryLabelColor]))
        if let i = map.initials[k] {
            s.append(NSAttributedString(string: i.joined(separator: " ") + "\n", attributes: [
                .font: NSFont.systemFont(ofSize: 15, weight: .semibold), .foregroundColor: Self.initialColor]))
        }
        if let f = map.finals[k] {
            s.append(NSAttributedString(string: f.joined(separator: " ") + "\n", attributes: [
                .font: NSFont.systemFont(ofSize: 12), .foregroundColor: Self.finalColor]))
        }
        if let z = map.zero[k] {
            s.append(NSAttributedString(string: z.joined(), attributes: [
                .font: NSFont.systemFont(ofSize: 10), .foregroundColor: NSColor.secondaryLabelColor]))
        }
        s.addAttribute(.paragraphStyle, value: para, range: NSRange(location: 0, length: s.length))
        let label = NSTextField(labelWithAttributedString: s)
        label.maximumNumberOfLines = 0
        label.lineBreakMode = .byWordWrapping
        label.translatesAutoresizingMaskIntoConstraints = false
        let cell = NSView()
        cell.wantsLayer = true
        cell.layer?.cornerRadius = 6
        cell.layer?.borderWidth = 1
        cell.layer?.borderColor = NSColor.separatorColor.cgColor
        cell.layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
        cell.addSubview(label)
        NSLayoutConstraint.activate([
            cell.widthAnchor.constraint(equalToConstant: 60),
            cell.heightAnchor.constraint(equalToConstant: 92),
            label.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 2),
            label.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -2),
            label.topAnchor.constraint(equalTo: cell.topAnchor, constant: 4),
        ])
        label.preferredMaxLayoutWidth = 56
        return cell
    }

    private func finish(_ window: NSWindow, _ views: [NSView]) {
        var all = views
        let close = NSButton(title: welcome ? "開始打字" : "關閉", target: window, action: #selector(NSWindow.performClose(_:)))
        close.bezelStyle = .rounded
        close.keyEquivalent = "\r"
        all.append(close)
        let stack = NSStackView(views: all)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 20, left: 24, bottom: 20, right: 24)
        stack.translatesAutoresizingMaskIntoConstraints = false
        let content = NSView()
        content.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            stack.topAnchor.constraint(equalTo: content.topAnchor),
            stack.bottomAnchor.constraint(equalTo: content.bottomAnchor),
        ])
        window.contentView = content
        window.setContentSize(content.fittingSize)
    }
}

// MARK: 學過的詞

final class LearnedWordsController: NSObject, NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    static let shared = LearnedWordsController()

    private struct Entry {
        let word: String
        let zhuyin: String
        let count: Int
        /// zhuyin without spaces and tone marks, for searching
        let bare: String
    }

    private var window: NSWindow?
    private let table = NSTableView()
    private let search = NSSearchField()
    private let status = NSTextField(labelWithString: "")
    private var deleteButton: NSButton?
    private var all: [Entry] = []
    private var rows: [Entry] = []

    private static func bare(_ s: String) -> String {
        String(s.filter { !" ˊˇˋ˙".contains($0) })
    }

    func showWindow() {
        if window == nil { build() }
        reload()
        if let window {
            window.center()
            AppWindows.bringUp(window)
            window.makeFirstResponder(search)
        }
    }

    func windowWillClose(_ notification: Notification) {
        if let window { AppWindows.closing(window) }
    }

    /// The search field types plain letters (shuangpin keys) even when this input method is the
    /// current one: it can't serve its own process. Chinese can be pasted.
    private lazy var fieldEditor: NSTextView = {
        let t = NSTextView()
        t.isFieldEditor = true
        return t
    }()

    func windowWillReturnFieldEditor(_ sender: NSWindow, to client: Any?) -> Any? {
        fieldEditor.inputContext?.allowedInputSourceLocales = [NSAllRomanInputSourcesLocaleIdentifier]
        return fieldEditor
    }

    private func build() {
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 520, height: 460),
                         styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        w.title = "學過的詞"
        w.isReleasedWhenClosed = false
        w.delegate = self
        w.minSize = NSSize(width: 420, height: 300)

        search.placeholderString = "搜尋：打雙拼鍵（例如 vs），或貼上字詞、注音"
        search.delegate = self
        search.sendsSearchStringImmediately = true
        search.target = self
        search.action = #selector(filter)

        for (id, title, width) in [("word", "詞", 180.0), ("zhuyin", "注音", 200.0), ("count", "次數", 60.0)] {
            let col = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(id))
            col.title = title
            col.width = width
            col.sortDescriptorPrototype = NSSortDescriptor(key: id, ascending: id != "count")
            table.addTableColumn(col)
        }
        table.dataSource = self
        table.delegate = self
        table.allowsMultipleSelection = true
        table.usesAlternatingRowBackgroundColors = true
        table.style = .fullWidth
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder

        let del = NSButton(title: "刪除所選", target: self, action: #selector(deleteSelected))
        del.bezelStyle = .rounded
        del.isEnabled = false
        deleteButton = del
        let reset = NSButton(title: "全部重設…", target: self, action: #selector(resetAll))
        reset.bezelStyle = .rounded
        status.textColor = .secondaryLabelColor
        status.font = .systemFont(ofSize: 12)
        let hint = NSTextField(wrappingLabelWithString: "選字時選過的詞會排到前面。刪掉後就照原本的順序；打字時在候選列表按 ⌥＋數字也能忘記。開著同步的話，其他裝置也會跟著忘記。")
        hint.font = .systemFont(ofSize: 11)
        hint.textColor = .secondaryLabelColor

        let buttons = NSStackView(views: [del, reset, NSView(), status])
        buttons.orientation = .horizontal
        buttons.spacing = 8
        let stack = NSStackView(views: [search, scroll, buttons, hint])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 10
        stack.edgeInsets = NSEdgeInsets(top: 16, left: 16, bottom: 16, right: 16)
        stack.translatesAutoresizingMaskIntoConstraints = false
        let content = NSView()
        content.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            stack.topAnchor.constraint(equalTo: content.topAnchor),
            stack.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            search.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -32),
            scroll.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -32),
            buttons.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -32),
            hint.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -32),
            scroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 200),
        ])
        w.contentView = content
        window = w
    }

    private func reload() {
        all = (take(zsp_user_words(1_000_000)) ?? "").split(separator: "\n").compactMap { line in
            let p = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
            guard p.count == 3 else { return nil }
            return Entry(word: p[0], zhuyin: p[1], count: Int(p[2]) ?? 0, bare: Self.bare(p[1]))
        }
        filter()
    }

    /// Typed shuangpin keys → the Zhuyin they stand for in the current scheme (no learning: a
    /// throwaway session that is never committed).
    private func zhuyin(forKeys keys: String) -> String? {
        guard keys.allSatisfy({ $0.isASCII && ($0.isLetter || $0 == ";") }), let s = zsp_session_new() else { return nil }
        defer { zsp_session_free(s) }
        for k in keys.lowercased().unicodeScalars where zsp_session_input(s, k.value) == 0 { return nil }
        let pre = Self.bare(take(zsp_session_preedit(s)) ?? "").filter { !$0.isASCII } // drop a dangling key
        return pre.isEmpty ? nil : pre
    }

    @objc private func filter() {
        let q = search.stringValue.trimmingCharacters(in: .whitespaces)
        if q.isEmpty {
            rows = all
        } else {
            let bareQ = Self.bare(q)
            let keys = zhuyin(forKeys: q)
            rows = all.filter { e in
                e.word.contains(q) || (!bareQ.isEmpty && e.bare.contains(bareQ)) || (keys.map { e.bare.contains($0) } ?? false)
            }
        }
        sort()
        table.reloadData()
        updateStatus()
    }

    private func sort() {
        guard let d = table.sortDescriptors.first, let key = d.key else { return }
        let asc = d.ascending
        rows.sort { a, b in
            switch key {
            case "word": return asc ? a.word < b.word : a.word > b.word
            case "zhuyin": return asc ? a.zhuyin < b.zhuyin : a.zhuyin > b.zhuyin
            default: return asc ? a.count < b.count : a.count > b.count
            }
        }
    }

    private func updateStatus() {
        status.stringValue = rows.count == all.count ? "共 \(all.count) 個" : "\(rows.count) ／ \(all.count) 個"
        deleteButton?.isEnabled = !table.selectedRowIndexes.isEmpty
    }

    func controlTextDidChange(_ obj: Notification) { filter() }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let id = tableColumn?.identifier, row < rows.count else { return nil }
        let e = rows[row]
        let cell = tableView.makeView(withIdentifier: id, owner: self) as? NSTextField ?? {
            let f = NSTextField(labelWithString: "")
            f.identifier = id
            f.lineBreakMode = .byTruncatingTail
            return f
        }()
        switch id.rawValue {
        case "word": cell.stringValue = e.word; cell.font = .systemFont(ofSize: 14); cell.alignment = .left
        case "zhuyin": cell.stringValue = e.zhuyin; cell.font = .systemFont(ofSize: 13); cell.alignment = .left
        default: cell.stringValue = String(e.count); cell.font = .monospacedDigitSystemFont(ofSize: 13, weight: .regular); cell.alignment = .right
        }
        return cell
    }

    func tableView(_ tableView: NSTableView, sortDescriptorsDidChange oldDescriptors: [NSSortDescriptor]) {
        sort()
        tableView.reloadData()
    }

    func tableViewSelectionDidChange(_ notification: Notification) { updateStatus() }

    @objc private func deleteSelected() {
        let picked = table.selectedRowIndexes.compactMap { $0 < rows.count ? rows[$0] : nil }
        guard !picked.isEmpty else { return }
        for e in picked { _ = zsp_user_forget(e.word, e.zhuyin) }
        reload()
        status.stringValue = "已忘記 \(picked.count) 個詞"
    }

    @objc private func resetAll() {
        guard let window, !all.isEmpty else { NSSound.beep(); return }
        let alert = NSAlert()
        alert.messageText = "忘記全部 \(all.count) 個學過的詞？"
        alert.informativeText = "選字順序會回到剛安裝時的樣子，無法復原。開著同步的話，其他裝置也會跟著忘記。"
        alert.alertStyle = .warning
        alert.addButton(withTitle: "全部重設").hasDestructiveAction = true
        alert.addButton(withTitle: "取消")
        alert.beginSheetModal(for: window) { response in
            guard response == .alertFirstButtonReturn else { return }
            let n = zsp_user_reset()
            self.reload()
            self.status.stringValue = "已忘記 \(n) 個詞"
        }
    }
}
