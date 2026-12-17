import XCTest
@testable import ZhuyinApp

/// A field whose context around the cursor is only updated by `settle()`, as iOS does it
/// some time after adjustTextPosition.
private final class LaggyHost: KeyboardHost {
    let field = CursorHost()
    private var seen: (before: String?, after: String?)
    var allowsPairs = true
    init(_ text: String = "", cursor: Int = 0) {
        field.text = text
        field.cursor = cursor
        settle()
    }
    func settle() { seen = (field.textBeforeCursor, field.textAfterCursor) }
    func setMarked(_ t: String) {}
    func commitMarked(_ t: String) { field.insert(t) }
    func insert(_ t: String) { field.insert(t) }
    func deleteBackward() { field.deleteBackward() }
    var textBeforeCursor: String? { seen.before.flatMap { $0.isEmpty ? nil : $0 } }
    var textAfterCursor: String? { seen.after.flatMap { $0.isEmpty ? nil : $0 } }
    func moveCursor(by offset: Int) { field.moveCursor(by: offset) }
    /// the text with | at the cursor
    var shown: String { field.textBeforeCursor! + "|" + field.textAfterCursor! }
}

final class PairTests: XCTestCase {
    private var now: Double = 1000

    override func setUp() {
        super.setUp()
        XCTAssertTrue(ZspEngine.start())
        ZspEngine.setScheme("ziranma")
    }

    private func make(_ text: String = "", cursor: Int = 0, on: Bool = true) -> (LaggyHost, KeyboardLogic) {
        let host = LaggyHost(text, cursor: cursor)
        let l = KeyboardLogic()
        l.host = host
        l.pairBrackets = on
        l.clock = { [unowned self] in self.now }
        return (host, l)
    }

    /// The user pauses: the host's context catches up.
    private func pause(_ host: LaggyHost) {
        now += 1
        host.settle()
    }

    private func type(_ keys: String, into l: KeyboardLogic) {
        for c in keys { l.tap(c == " " ? .space : .char(c)) }
    }

    func testEveryPairAndStepPast() {
        for (open, close) in KeyboardLogic.pairs {
            for slow in [false, true] {
                let (host, l) = make()
                l.tap(.symbol(open))
                XCTAssertEqual(host.shown, "\(open)|\(close)")
                if slow { pause(host) }
                l.tap(.symbol(close))
                XCTAssertEqual(host.shown, "\(open)\(close)|")
                if slow { pause(host) }
                l.tap(.symbol(close))
                XCTAssertEqual(host.shown, "\(open)\(close)\(close)|", "nothing to step past: typed")
            }
        }
    }

    func testWholeSequenceFast() {
        let (host, l) = make() // never settles: the context stays that of the empty field
        l.tap(.layer(.symbols))
        l.tap(.char("["))
        XCTAssertEqual(l.layer, .letters, "back to the letters, as before")
        type("nihk", into: l)
        l.tap(.char("]"))       // also sends 你好
        XCTAssertEqual(host.shown, "「你好」|")
        l.tap(.char("["))
        XCTAssertEqual(host.shown, "「你好」「|」")
    }

    func testWholeSequenceSlow() {
        let (host, l) = make()
        for c in "[nihk ]" {
            type(String(c), into: l)
            pause(host)
            l.hostTextChanged()
        }
        XCTAssertEqual(host.shown, "「你好」|")
    }

    func testOpeningCommitsTheComposition() {
        let (host, l) = make()
        type("nihk(", into: l)
        XCTAssertEqual(host.shown, "你好（|）")
    }

    func testStaleContextAfterSteppingPast() {
        let (host, l) = make()
        l.tap(.char("["))
        host.settle()           // the context says 」 follows…
        l.tap(.char("]"))       // …and still does after this
        l.tap(.char("]"))
        XCTAssertEqual(host.shown, "「」」|")
    }

    func testNested() {
        let (host, l) = make()
        l.tap(.char("["))
        l.tap(.symbol("『"))
        XCTAssertEqual(host.shown, "「『|』」")
        l.tap(.char("]"))
        XCTAssertEqual(host.shown, "「『」|』」", "another bracket is next: typed")
        l.tap(.symbol("』"))
        l.tap(.char("]"))
        XCTAssertEqual(host.shown, "「『」』」|")
    }

    func testOnlyOpeningInFrontOfText() {
        for next in ["你", "a", "1", "「", "😀"] {
            let (host, l) = make(next)
            l.tap(.char("["))
            XCTAssertEqual(host.shown, "「|" + next)
        }
        for next in ["，", "。", "！", "？", "、", "；", "：", "」", "』", "）", "》", " ", "\n"] {
            let (host, l) = make(next)
            l.tap(.symbol("《"))
            XCTAssertEqual(host.shown, "《|》" + next)
        }
    }

    func testStepsPastWhatWasAlreadyThere() {
        let (host, l) = make("「你好」", cursor: 3)
        l.tap(.char("]"))
        XCTAssertEqual(host.shown, "「你好」|")
    }

    func testDeleteTakesTheFreshPair() {
        for slow in [false, true] {
            let (host, l) = make("好，", cursor: 1)
            l.tap(.char("["))
            if slow { pause(host) } else { l.hostTextChanged() }
            l.tap(.backspace)
            XCTAssertEqual(host.shown, "好|，")
            l.tap(.backspace)
            XCTAssertEqual(host.shown, "|，", "then one at a time")
        }
    }

    func testDeleteTakesOneOtherwise() {
        // a pair that was there
        let (host, l) = make("「」", cursor: 1)
        l.tap(.backspace)
        XCTAssertEqual(host.shown, "|」")

        // typed in it since
        let (host2, l2) = make()
        l2.tap(.char("["))
        l2.tap(.char(","))
        l2.tap(.backspace)
        l2.tap(.backspace)
        XCTAssertEqual(host2.shown, "|」")

        // the cursor went away and came back
        let (host3, l3) = make()
        l3.tap(.char("["))
        pause(host3)
        l3.hostTextChanged()
        l3.tap(.backspace)
        XCTAssertEqual(host3.shown, "|」")

        // the cursor is elsewhere, and the host didn't say
        let (host4, l4) = make("好")
        host4.field.cursor = 1
        host4.settle()
        l4.tap(.char("["))
        host4.field.cursor = 1
        pause(host4)
        l4.tap(.backspace)
        XCTAssertEqual(host4.shown, "|「」")
    }

    func testBarKey() {
        let (host, l) = make()
        l.tap(.layer(.symbols))
        l.tap(.symbol("「」"))
        XCTAssertEqual(host.shown, "「|」")
        XCTAssertEqual(l.layer, .letters)
        type("nihk", into: l)
        l.tap(.symbol("「」"))
        XCTAssertEqual(host.shown, "「你好」|")
        l.tap(.symbol("（）"))
        XCTAssertEqual(host.shown, "「你好」（|）")

        let (host2, l2) = make("你好")
        l2.tap(.symbol("（）"))
        XCTAssertEqual(host2.shown, "（|你好")
    }

    func testOffEnglishAndPlainFields() {
        let (host, l) = make(on: false)
        XCTAssertFalse(l.pairsActive)
        type("[]", into: l)
        l.tap(.symbol("《"))
        l.tap(.backspace)
        XCTAssertEqual(host.shown, "「」|")
        host.field.cursor = 1
        pause(host)
        l.tap(.char("]"))
        XCTAssertEqual(host.shown, "「」|」", "off: never steps past")

        let (host2, l2) = make()
        l2.tap(.toggleLanguage)
        XCTAssertFalse(l2.pairsActive)
        l2.tap(.char("("))
        l2.tap(.symbol("『"))
        XCTAssertEqual(host2.shown, "(『|")

        let (host3, l3) = make()
        host3.allowsPairs = false
        XCTAssertFalse(l3.pairsActive)
        l3.tap(.char("["))
        XCTAssertEqual(host3.shown, "「|")
    }

    func testPasteIsLeftAlone() {
        let (host, l) = make()
        l.tap(.paste("「"))
        XCTAssertEqual(host.shown, "「|")
    }

    func testUndoClearInsideAPair() {
        for after in [false, true] {
            let (host, l) = (CursorHost(), KeyboardLogic())
            host.text = "甲乙"
            host.cursor = after ? 0 : 2
            l.host = host
            l.pairBrackets = true
            l.tap(.clear(after: after))
            l.tap(.char("["))
            XCTAssertTrue(l.canUndoClear)
            l.tap(.undoClear)
            XCTAssertEqual(host.text, after ? "「」甲乙" : "甲乙「」")
            XCTAssertEqual(host.cursor, after ? 1 : 3)
        }
    }
}
