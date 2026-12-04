import XCTest
@testable import ZhuyinApp

final class FakeHost: KeyboardHost {
    var text = ""
    var marked = ""
    func setMarked(_ t: String) { marked = t }
    func commitMarked(_ t: String) { text += t; marked = "" }
    func insert(_ t: String) { text += t }
    func deleteBackward() { if !text.isEmpty { text.removeLast() } }
}

final class KeyboardLogicTests: XCTestCase {
    override func setUp() {
        super.setUp()
        XCTAssertTrue(ZspEngine.start(), "engine should load dict.bin / lm.bin from the keyboard extension")
        ZspEngine.setScheme("ziranma")
    }

    private func type(_ keys: String, into logic: KeyboardLogic) {
        for c in keys { logic.tap(c == " " ? .space : .char(c)) }
    }

    func testTypesChineseAndCommitsWithSpace() {
        let host = FakeHost()
        let logic = KeyboardLogic()
        logic.host = host
        type("vswf", into: logic)
        XCTAssertEqual(host.marked, "ㄓㄨㄥ ㄨㄣ")       // Zhuyin until a word is chosen
        XCTAssertEqual(logic.candidates.first, "中文")   // the sentence Space would send
        XCTAssertFalse(logic.candidates.isEmpty)
        logic.tap(.space)
        XCTAssertEqual(host.text, "中文")
        XCTAssertEqual(host.marked, "")
    }

    func testZhuyinSchemeTypesSymbolBySymbol() {
        ZspEngine.setScheme("zhuyin")
        defer { ZspEngine.setScheme("ziranma") }
        let host = FakeHost()
        let logic = KeyboardLogic()
        logic.host = host
        type("5j/ jp6", into: logic)    // ㄓㄨㄥ（一聲）ㄨㄣˊ
        XCTAssertEqual(host.marked, "ㄓㄨㄥ ㄨㄣˊ")
        logic.tap(.space)               // the last syllable has a tone: space sends
        XCTAssertEqual(host.text, "中文")
        XCTAssertNotNil(SchemeLabels.labels(for: "zhuyin")["6"], "tone keys are labelled")
    }

    func testCandidateTapAndBackspace() {
        let host = FakeHost()
        let logic = KeyboardLogic()
        logic.host = host
        type("vs", into: logic)
        let i = try! XCTUnwrap(logic.candidates.firstIndex(of: "中"))
        logic.tap(.candidate(i))
        XCTAssertEqual(host.text, "中")
        logic.tap(.backspace)           // nothing composing: deletes from the document
        XCTAssertEqual(host.text, "")
        type("vsw", into: logic)        // ㄓㄨㄥ + dangling ㄨ
        XCTAssertEqual(host.marked, "ㄓㄨㄥ ㄨ")
        logic.tap(.backspace)
        XCTAssertEqual(host.marked, "ㄓㄨㄥ")
    }

    func testEnglishModeAndPunctuation() {
        let host = FakeHost()
        let logic = KeyboardLogic()
        logic.host = host
        logic.tap(.char(","))
        XCTAssertEqual(host.text, "，")
        logic.tap(.toggleLanguage)
        logic.tap(.shift)
        type("hi", into: logic)
        logic.tap(.char(","))
        XCTAssertEqual(host.text, "，Hi,")
    }

    func testSchemeLabels() {
        let l = SchemeLabels.labels(for: "ziranma")
        XCTAssertEqual(l["v"]?.initials, ["ㄓ"])
        XCTAssertTrue(l["s"]?.finals.contains("ㄨㄥ") ?? false)
        XCTAssertNotNil(SchemeLabels.labels(for: "mspy")[";"])
    }
}
