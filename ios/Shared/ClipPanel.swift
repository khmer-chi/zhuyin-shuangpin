// The 📋 panel over the keys: paste the clipboard or a recent clip, and 常用語.
// iOS lets a keyboard read the clipboard only with 「允許完整取用」, and shows a paste
// notice when it does, so it is read only when the user taps 「貼上剪貼簿」.
import UIKit

final class ClipPanel: UIView {
    private let logic: KeyboardLogic
    let clips: Clips
    var onClose: (() -> Void)?

    private let tabs = UISegmentedControl(items: ["剪貼簿", "常用語"])
    private let back = UIButton(type: .system)
    private let scroll = UIScrollView()
    private let list = UIStackView()
    /// 「＋ 把游標前的文字存成常用語」 shows the text first: this is it until 存起來 / 取消
    private var phraseDraft: String?
    /// just removed with ✕: shown with 復原 for a few seconds
    private var removed: (text: String, restore: () -> Void)?
    private var removedGeneration = 0
    static let undoSeconds: Double = 5

    init(logic: KeyboardLogic, clips: Clips = Clips()) {
        self.logic = logic
        self.clips = clips
        super.init(frame: .zero)
        backgroundColor = Palette.board
        tabs.selectedSegmentIndex = 0
        tabs.addTarget(self, action: #selector(reload), for: .valueChanged)
        addSubview(tabs)
        back.setTitle("⌨ 鍵盤", for: .normal)
        back.tintColor = Palette.ink
        back.backgroundColor = Palette.special
        back.layer.cornerRadius = 6
        back.titleLabel?.font = .systemFont(ofSize: 15)
        back.addTarget(self, action: #selector(close), for: .touchUpInside)
        addSubview(back)
        list.axis = .vertical
        list.spacing = 4
        scroll.addSubview(list)
        scroll.contentInsetAdjustmentBehavior = .never
        addSubview(scroll)
    }

    required init?(coder: NSCoder) { fatalError() }

    /// The keyboard may read the clipboard: the app always, the keyboard with full access.
    private var canReadClipboard: Bool { !ZspPaths.isKeyboard || ZspPaths.keyboardFullAccess == true }

    override func layoutSubviews() {
        super.layoutSubviews()
        let w = bounds.width
        back.frame = CGRect(x: w - 84, y: 6, width: 78, height: 32)
        tabs.frame = CGRect(x: 6, y: 6, width: w - 96, height: 32)
        scroll.frame = CGRect(x: 0, y: 44, width: w, height: max(0, bounds.height - 44))
        let size = list.systemLayoutSizeFitting(CGSize(width: w - 12, height: 0),
                                                withHorizontalFittingPriority: .required,
                                                verticalFittingPriority: .fittingSizeLevel)
        list.frame = CGRect(x: 6, y: 0, width: w - 12, height: size.height)
        scroll.contentSize = CGSize(width: w, height: size.height + 6)
    }

    @objc private func close() { onClose?() }

    @objc func reload() {
        list.arrangedSubviews.forEach { $0.removeFromSuperview() }
        if let r = removed { undoRow(r.text, r.restore) }
        if tabs.selectedSegmentIndex == 0 {
            if !canReadClipboard {
                note("到「設定 › 一般 › 鍵盤 › 鍵盤 › 注音雙拼」打開「允許完整取用」，才能貼上剪貼簿。常用語不受影響。")
            } else if UIPasteboard.general.hasStrings {
                action("📋 貼上剪貼簿") { [weak self] in
                    guard let self, let s = UIPasteboard.general.string, !s.isEmpty else { return }
                    self.clips.add(s)
                    self.paste(s)
                }
            } else {
                note("剪貼簿裡沒有文字。")
            }
            let recent = clips.recent
            for s in recent {
                row(s, star: true) { [weak self] in
                    self?.clips.remove(s)
                    return { self?.clips.add(s) }
                }
            }
            // without full access nothing is kept, so there's nothing to say about keeping it
            if canReadClipboard {
                note("貼上過的文字只存在這台裝置，1 小時後自動刪除。按 ☆ 存成常用語。")
            }
        } else {
            if let draft = phraseDraft {
                confirmDraft(draft)
            } else {
                action("＋ 把游標前的文字存成常用語") { [weak self] in
                    guard let self else { return }
                    let text = self.logic.host?.textBeforeCursor?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                    if text.isEmpty {
                        self.phraseDraft = nil
                        self.reload()
                        self.note("游標前沒有文字。先打好一句話再按「＋」。", at: 0)
                        return
                    }
                    self.phraseDraft = String(text.suffix(500))
                    self.reload()
                }
            }
            let phrases = clips.phrases
            if phrases.isEmpty {
                note("還沒有常用語。先打好一句話再按上面的「＋」，或在「剪貼簿」按 ☆。")
            }
            for (i, s) in phrases.enumerated() {
                row(s, star: false) { [weak self] in
                    self?.clips.removePhrase(s)
                    return { self?.clips.addPhrase(s, at: i) }
                }
            }
            if !phrases.isEmpty {
                note(ZspPaths.isKeyboard ? "要修改或排順序，到「注音雙拼」App 的「常用語」。" : "要修改或排順序，到「關於 › 常用語」。")
            }
        }
        setNeedsLayout()
        scroll.contentOffset = .zero
    }

    private func paste(_ s: String) {
        UIDevice.current.playInputClick()
        logic.tap(.paste(s))
        onClose?()
    }

    /// The text to save as a phrase, with 存起來 / 取消.
    private func confirmDraft(_ draft: String) {
        note("存成常用語？")
        let box = UILabel()
        box.text = draft
        box.numberOfLines = 4
        box.lineBreakMode = .byTruncatingHead
        box.font = .systemFont(ofSize: 15)
        box.textColor = Palette.ink
        box.backgroundColor = Palette.key
        box.layer.cornerRadius = 6
        box.layer.masksToBounds = true
        let wrap = UIView()
        box.translatesAutoresizingMaskIntoConstraints = false
        wrap.addSubview(box)
        NSLayoutConstraint.activate([
            box.leadingAnchor.constraint(equalTo: wrap.leadingAnchor),
            box.trailingAnchor.constraint(equalTo: wrap.trailingAnchor),
            box.topAnchor.constraint(equalTo: wrap.topAnchor),
            box.bottomAnchor.constraint(equalTo: wrap.bottomAnchor),
            box.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
        list.addArrangedSubview(wrap)
        var save = UIButton.Configuration.filled()
        save.title = "存起來"
        save.baseBackgroundColor = Palette.initial
        save.baseForegroundColor = .white
        var cancel = UIButton.Configuration.filled()
        cancel.title = "取消"
        cancel.baseBackgroundColor = Palette.key
        cancel.baseForegroundColor = Palette.ink
        let row = UIStackView(arrangedSubviews: [
            UIButton(configuration: cancel, primaryAction: UIAction { [weak self] _ in
                self?.phraseDraft = nil
                self?.reload()
            }),
            UIButton(configuration: save, primaryAction: UIAction { [weak self] _ in
                guard let self else { return }
                self.clips.addPhrase(draft)
                self.phraseDraft = nil
                self.reload()
            }),
        ])
        row.distribution = .fillEqually
        row.spacing = 8
        row.heightAnchor.constraint(equalToConstant: 44).isActive = true
        list.addArrangedSubview(row)
    }

    /// 「已刪除…」 with 復原, for `undoSeconds`.
    private func undoRow(_ text: String, _ restore: @escaping () -> Void) {
        var cfg = UIButton.Configuration.filled()
        cfg.title = "已刪除「\(text.prefix(12))\(text.count > 12 ? "…" : "")」・復原"
        cfg.baseBackgroundColor = Palette.key
        cfg.baseForegroundColor = Palette.initial
        cfg.titleLineBreakMode = .byTruncatingMiddle
        let b = UIButton(configuration: cfg, primaryAction: UIAction { [weak self] _ in
            restore()
            self?.removed = nil
            self?.reload()
        })
        b.heightAnchor.constraint(equalToConstant: 44).isActive = true
        list.addArrangedSubview(b)
    }

    private func note(_ text: String, at index: Int? = nil) {
        let l = UILabel()
        l.text = text
        l.numberOfLines = 0
        l.font = .systemFont(ofSize: 13)
        l.textColor = Palette.muted
        let wrap = UIView()
        l.translatesAutoresizingMaskIntoConstraints = false
        wrap.addSubview(l)
        NSLayoutConstraint.activate([
            l.leadingAnchor.constraint(equalTo: wrap.leadingAnchor, constant: 8),
            l.trailingAnchor.constraint(equalTo: wrap.trailingAnchor, constant: -8),
            l.topAnchor.constraint(equalTo: wrap.topAnchor, constant: 8),
            l.bottomAnchor.constraint(equalTo: wrap.bottomAnchor, constant: -8),
        ])
        if let index { list.insertArrangedSubview(wrap, at: min(index, list.arrangedSubviews.count)) } else { list.addArrangedSubview(wrap) }
        setNeedsLayout()
    }

    private func action(_ title: String, _ run: @escaping () -> Void) {
        var cfg = UIButton.Configuration.filled()
        cfg.title = title
        cfg.baseBackgroundColor = Palette.key
        cfg.baseForegroundColor = Palette.initial
        let b = UIButton(configuration: cfg, primaryAction: UIAction { _ in run() })
        b.heightAnchor.constraint(equalToConstant: 44).isActive = true
        list.addArrangedSubview(b)
    }

    /// One clip or phrase: tap the text to type it; ☆ saves it as a phrase; ✕ removes it
    /// (`remove` returns how to put it back).
    private func row(_ text: String, star: Bool, remove: @escaping () -> (() -> Void)) {
        var cfg = UIButton.Configuration.plain()
        cfg.title = text
        cfg.baseForegroundColor = Palette.ink
        cfg.titleLineBreakMode = .byTruncatingTail
        cfg.contentInsets = NSDirectionalEdgeInsets(top: 8, leading: 10, bottom: 8, trailing: 6)
        let paste = UIButton(configuration: cfg, primaryAction: UIAction { [weak self] _ in self?.paste(text) })
        paste.contentHorizontalAlignment = .leading
        paste.titleLabel?.numberOfLines = 2
        paste.accessibilityLabel = "貼上：\(text)"
        let stack = UIStackView(arrangedSubviews: [paste])
        stack.axis = .horizontal
        stack.backgroundColor = Palette.key
        stack.layer.cornerRadius = 6
        func small(_ label: String, _ name: String, _ run: @escaping () -> Void) {
            let b = UIButton(type: .system, primaryAction: UIAction { _ in run() })
            b.setTitle(label, for: .normal)
            b.titleLabel?.font = .systemFont(ofSize: 18)
            b.tintColor = Palette.muted
            b.accessibilityLabel = name
            b.widthAnchor.constraint(equalToConstant: 44).isActive = true
            stack.addArrangedSubview(b)
        }
        if star {
            small("☆", "存成常用語") { [weak self] in
                self?.clips.addPhrase(text)
                self?.tabs.selectedSegmentIndex = 1
                self?.reload()
            }
        }
        small("✕", "刪除") { [weak self] in
            guard let self else { return }
            let restore = remove()
            self.removed = (text, restore)
            self.removedGeneration += 1
            let g = self.removedGeneration
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.undoSeconds) { [weak self] in
                guard let self, self.removedGeneration == g, self.removed != nil else { return }
                self.removed = nil
                if !self.isHidden { self.reload() }
            }
            self.reload()
        }
        stack.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        list.addArrangedSubview(stack)
    }
}
