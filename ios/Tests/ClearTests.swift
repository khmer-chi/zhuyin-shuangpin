import XCTest
@testable import ZhuyinApp

/// A text field with a cursor, enough to check clearing around it.
final class CursorHost: KeyboardHost {
    var text = ""
    var cursor = 0 // in Characters
    func setMarked(_ t: String) {}
    func commitMarked(_ t: String) { insert(t) }
    func insert(_ t: String) {
        let i = text.index(text.startIndex, offsetBy: cursor)
        text.insert(contentsOf: t, at: i)
        cursor += t.count
    }
    func deleteBackward() {
        guard cursor > 0 else { return }
        text.remove(at: text.index(text.startIndex, offsetBy: cursor - 1))
        cursor -= 1
    }
    var textBeforeCursor: String? { String(text.prefix(cursor)) }
    var textAfterCursor: String? { String(text.dropFirst(cursor)) }
    func moveCursor(by offset: Int) {
        // UTF-16 units, like textDocumentProxy
        let u = Array(text.utf16)
        let before = String(text.prefix(cursor)).utf16.count + offset
        cursor = String(decoding: u.prefix(before), as: UTF16.self).count
    }
}

final class ClearTests: XCTestCase {
    private func setUp(_ text: String, cursor: Int) -> (CursorHost, KeyboardLogic) {
        let host = CursorHost()
        host.text = text
        host.cursor = cursor
        let logic = KeyboardLogic()
        logic.host = host
        return (host, logic)
    }

    func testClearBeforeAndUndo() {
        let (host, logic) = setUp("你好😀世界", cursor: 3)
        logic.tap(.clear(after: false))
        XCTAssertEqual(host.text, "世界")
        XCTAssertEqual(logic.cleared, "你好😀")
        logic.tap(.undoClear)
        XCTAssertEqual(host.text, "你好😀世界")
        XCTAssertEqual(host.cursor, 3)
        XCTAssertNil(logic.cleared)
    }

    func testClearAfterAndUndoKeepsCursor() {
        let (host, logic) = setUp("你好😀世界", cursor: 2)
        logic.tap(.clear(after: true))
        XCTAssertEqual(host.text, "你好")
        XCTAssertTrue(logic.clearedAfter)
        logic.tap(.undoClear)
        XCTAssertEqual(host.text, "你好😀世界")
        XCTAssertEqual(host.cursor, 2)
    }

    func testTypingKeepsUndoAndPutsTextBackInFront() {
        let (host, logic) = setUp("abc", cursor: 3)
        logic.tap(.clear(after: false))
        logic.tap(.char(","))
        XCTAssertTrue(logic.canUndoClear, "typing after a clear keeps 復原")
        logic.tap(.undoClear)
        XCTAssertEqual(host.text, "abc，")
        XCTAssertEqual(host.cursor, 4)
        XCTAssertNil(logic.cleared)
    }

    func testUndoAfterClearAfterAndTyping() {
        let (host, logic) = setUp("ab|cd", cursor: 2)
        logic.tap(.clear(after: true))
        XCTAssertEqual(host.text, "ab")
        logic.tap(.char("!"))
        logic.tap(.undoClear)
        XCTAssertEqual(host.text, "ab！|cd")
        XCTAssertEqual(host.cursor, 3)
    }

    func testUndoHiddenWhenTextMovedOn() {
        let (host, logic) = setUp("abc", cursor: 3)
        logic.tap(.clear(after: false))
        host.text = "xyz"   // e.g. the user moved to another field
        host.cursor = 1
        XCTAssertFalse(logic.canUndoClear)
        logic.tap(.undoClear)
        XCTAssertEqual(host.text, "xyz")
    }

    func testNothingToClear() {
        let (host, logic) = setUp("abc", cursor: 3)
        logic.tap(.clear(after: true))
        XCTAssertEqual(host.text, "abc")
        XCTAssertNil(logic.cleared)
    }
}
