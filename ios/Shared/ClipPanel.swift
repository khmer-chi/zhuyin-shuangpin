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
                row(s, star: true) { [weak self] in self?.clips.remove(s) }
            }
            note("貼上過的文字只存在這台手機，1 小時後自動刪除。按 ☆ 存成常用語。")
        } else {
            action("＋ 把游標前的文字存成常用語") { [weak self] in
                guard let self, let text = self.logic.host?.textBeforeCursor?
                    .trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else { return }
                self.clips.addPhrase(String(text.suffix(500)))
                self.reload()
            }
            let phrases = clips.phrases
            if phrases.isEmpty {
                note("還沒有常用語。先打好一句話再按上面的「＋」，或在「剪貼簿」按 ☆。")
            }
            for s in phrases {
                row(s, star: false) { [weak self] in self?.clips.removePhrase(s) }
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

    private func note(_ text: String) {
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
        list.addArrangedSubview(wrap)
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

    /// One clip or phrase: tap the text to type it; ☆ saves it as a phrase; ✕ removes it.
    private func row(_ text: String, star: Bool, remove: @escaping () -> Void) {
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
            remove()
            self?.reload()
        }
        stack.heightAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        list.addArrangedSubview(stack)
    }
}
