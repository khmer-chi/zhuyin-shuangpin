import XCTest
@testable import ZhuyinApp

final class ClipsTests: XCTestCase {
    private var defaults: UserDefaults!
    private var clock = Date(timeIntervalSince1970: 1_000_000)

    override func setUp() {
        defaults = UserDefaults(suiteName: "ClipsTests")!
        defaults.removePersistentDomain(forName: "ClipsTests")
    }

    private func clips() -> Clips { Clips(defaults: defaults, now: { [unowned self] in self.clock }) }

    func testRecentNewestFirstWithoutDuplicates() {
        let c = clips()
        c.add("a"); c.add("b"); c.add("a")
        XCTAssertEqual(c.recent, ["a", "b"])
    }

    func testRecentExpiresAfterAnHour() {
        let c = clips()
        c.add("old")
        clock += Clips.keepSeconds - 1
        c.add("new")
        XCTAssertEqual(c.recent, ["new", "old"])
        clock += 2
        XCTAssertEqual(c.recent, ["new"])
    }

    func testRecentKeepsAtMostMaxAndSkipsBlankOrHuge() {
        let c = clips()
        for i in 0..<(Clips.max + 5) { c.add("\(i)") }
        c.add("   ")
        c.add(String(repeating: "x", count: Clips.maxChars + 1))
        XCTAssertEqual(c.recent.count, Clips.max)
        XCTAssertEqual(c.recent.first, "\(Clips.max + 4)")
    }

    func testPhrases() {
        let c = clips()
        XCTAssertTrue(c.addPhrase("你好"))
        XCTAssertFalse(c.addPhrase("你好"))
        XCTAssertFalse(c.addPhrase(" "))
        c.addPhrase("再見")
        XCTAssertEqual(c.phrases, ["你好", "再見"])
        c.removePhrase("你好")
        XCTAssertEqual(c.phrases, ["再見"])
    }

    func testPasteInsertsText() {
        let host = PasteHost()
        let logic = KeyboardLogic()
        logic.host = host
        logic.tap(.paste("地址"))
        XCTAssertEqual(host.text, "地址")
    }
}

private final class PasteHost: KeyboardHost {
    var text = ""
    func setMarked(_ text: String) {}
    func commitMarked(_ t: String) { text += t }
    func insert(_ t: String) { text += t }
    func deleteBackward() { if !text.isEmpty { text.removeLast() } }
}
