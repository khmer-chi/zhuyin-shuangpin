import XCTest
@testable import ZhuyinApp

final class UXTests: XCTestCase {
    override func setUp() {
        super.setUp()
        XCTAssertTrue(ZspEngine.start())
        ZspEngine.setScheme("ziranma")
    }

    private func logic() -> (FakeHost, KeyboardLogic) {
        let host = FakeHost()
        let l = KeyboardLogic()
        l.host = host
        return (host, l)
    }

    func testChinesePunctuationOn123GoesBackToLetters() {
        let (host, l) = logic()
        l.tap(.layer(.symbols))
        l.tap(.char("1"))
        XCTAssertEqual(l.layer, .symbols, "digits stay on 123")
        l.tap(.char(","))
        XCTAssertEqual(host.text, "1，")
        XCTAssertEqual(l.layer, .letters)
    }

    func testEnglishPunctuationThenSpaceGoesBackToLetters() {
        let (host, l) = logic()
        l.tap(.toggleLanguage)
        l.tap(.layer(.symbols))
        l.tap(.char("@"))
        XCTAssertEqual(l.layer, .symbols)
        l.tap(.space)
        XCTAssertEqual(host.text, "@ ")
        XCTAssertEqual(l.layer, .letters)
    }

    func testSecondSymbolPageTypesWholeSymbols() {
        let (host, l) = logic()
        l.tap(.layer(.symbols))
        l.tap(.layer(.symbols2))
        l.tap(.symbol("%"))
        XCTAssertEqual(l.layer, .symbols2)
        l.tap(.symbol("……"))
        XCTAssertEqual(host.text, "%……")
        XCTAssertEqual(l.layer, .letters)
    }

    func testToggleSchemeAndBack() {
        let (_, l) = logic()
        ZspEngine.setScheme("xiaohe")
        l.tap(.toggleScheme)
        XCTAssertEqual(ZspEngine.currentScheme, "zhuyin")
        l.tap(.toggleScheme)
        XCTAssertEqual(ZspEngine.currentScheme, "xiaohe", "back to the 雙拼 used before")
        ZspEngine.setScheme("ziranma")
    }

    func testKindsAndRejectedKeys() {
        let (host, l) = logic()
        defer { withExtendedLifetime(host) {} }
        for c in "vswf" { l.tap(.char(c)) }
        XCTAssertEqual(l.candidateKinds.count, l.candidates.count)
        XCTAssertTrue(l.candidateKinds.allSatisfy { "slw".contains($0) })
        l.tap(.space)
        for c in "womfui" { l.tap(.char(c)) }
        XCTAssertEqual(l.candidates.first, "我們是")
        XCTAssertEqual(l.candidateKinds.first, "s", "the whole sentence")
        l.tap(.space)
        l.tap(.char("b"))
        let rejected = l.rejectedKeys(among: "abcdefghijklmnopqrstuvwxyz")
        XCTAssertTrue(rejected.contains("r"), "b + r is not a syllable")
        XCTAssertFalse(rejected.contains("z"), "ㄅㄟ")
        l.tap(.backspace)
        XCTAssertTrue(l.rejectedKeys(among: "abc").isEmpty, "nothing faded before a first key")
    }

    func testForgetLearnedWordSticksAfterMerge() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let local = UserDefaults(suiteName: "UXTests.local")!, shared = UserDefaults(suiteName: "UXTests.shared")!
        local.removePersistentDomain(forName: "UXTests.local")
        shared.removePersistentDomain(forName: "UXTests.shared")
        let saved = (Tombstones.fileURL, Tombstones.local)
        Tombstones.fileURL = dir.appendingPathComponent("forgotten.json")
        Tombstones.local = local
        Tombstones.overrideShared = shared
        defer {
            Tombstones.fileURL = saved.0
            Tombstones.local = saved.1
            Tombstones.overrideShared = nil
        }

        // learn 種瘟 (a word the dictionary doesn't have) by picking it character by character
        let (host, l) = logic()
        func learn() {
            for c in "vswf" { l.tap(.char(c)) }
            l.tap(.candidate(try! XCTUnwrap(l.candidates.firstIndex(of: "種"))))
            l.tap(.candidate(try! XCTUnwrap(l.candidates.firstIndex(of: "瘟"))))
        }
        learn()
        XCTAssertTrue(host.text.hasSuffix("種瘟"))
        let e = try XCTUnwrap(LearnedWords.list().first { $0.word == "種瘟" })
        XCTAssertTrue(LearnedWords.forget(e))
        XCTAssertFalse(LearnedWords.list().contains { $0.word == "種瘟" })
        XCTAssertEqual(Tombstones.load().last?.word, "種瘟")

        // the other process (never acknowledged) still has it: merging it back is undone
        learn()
        XCTAssertTrue(LearnedWords.list().contains { $0.word == "種瘟" })
        Tombstones.applyAfterMerge()
        XCTAssertFalse(LearnedWords.list().contains { $0.word == "種瘟" })

        // once the other process has applied it, a word learned again stays
        shared.set(Tombstones.now() + 1, forKey: "tomb.ack.\(Tombstones.otherRole)")
        learn()
        Tombstones.applyAfterMerge()
        XCTAssertTrue(LearnedWords.list().contains { $0.word == "種瘟" })
        LearnedWords.forget(try XCTUnwrap(LearnedWords.list().first { $0.word == "種瘟" }))
    }

    func testPhraseEditMoveAndMigration() {
        let d = UserDefaults(suiteName: "UXTests.clips")!
        d.removePersistentDomain(forName: "UXTests.clips")
        let c = Clips(defaults: d)
        c.addPhrase("a"); c.addPhrase("b")
        XCTAssertTrue(c.editPhrase("a", to: "甲"))
        XCTAssertFalse(c.editPhrase("b", to: "甲"), "no duplicates")
        c.removePhrase("甲")
        c.addPhrase("甲", at: 0)
        XCTAssertEqual(c.phrases, ["甲", "b"])

        let old = UserDefaults(suiteName: "UXTests.old")!, new = UserDefaults(suiteName: "UXTests.new")!
        old.removePersistentDomain(forName: "UXTests.old")
        new.removePersistentDomain(forName: "UXTests.new")
        old.set(["x", "y"], forKey: "zsp.clips.phrases")
        new.set(["y", "z"], forKey: "zsp.clips.phrases")
        Clips.movePhrases(from: old, to: new)
        XCTAssertEqual(new.stringArray(forKey: "zsp.clips.phrases"), ["y", "z", "x"])
        XCTAssertNil(old.stringArray(forKey: "zsp.clips.phrases"))
    }

    func testPracticePlan() {
        XCTAssertEqual(PracticePlan.final(of: "ㄐㄧㄡˋ"), "ㄧㄡ")
        XCTAssertEqual(PracticePlan.final(of: "ㄓ"), "")
        XCTAssertEqual(PracticePlan.final(of: "ㄨㄛˇ"), "ㄨㄛ")
        let ranked = PracticePlan.rankFinals([("一", "ㄧ"), ("你", "ㄋㄧˇ"), ("我", "ㄨㄛˇ")])
        XCTAssertEqual(ranked, ["ㄧ", "ㄨㄛ"])
        XCTAssertTrue(PracticePlan.unlocked(ranked, level: 1).contains(""))
        XCTAssertFalse(PracticePlan.passed(Array(repeating: (2, 2), count: 19)))
        XCTAssertTrue(PracticePlan.passed(Array(repeating: (10, 9), count: 20)))
        XCTAssertFalse(PracticePlan.passed(Array(repeating: (10, 8), count: 20)))
        XCTAssertEqual(PracticePlan.decayed(4, from: 0, to: PracticePlan.halfLife), 2, accuracy: 0.001)

        let d = UserDefaults(suiteName: "UXTests.practice")!
        d.removePersistentDomain(forName: "UXTests.practice")
        let m = PracticeModel(defaults: d)
        XCTAssertEqual(m.levelCount, 6, "35 finals, 6 a level")
        m.begin()
        XCTAssertEqual(m.level, 1)
        XCTAssertFalse(m.item.isEmpty)
        let open = m.openFinals
        XCTAssertTrue(m.item.allSatisfy { open.contains(PracticePlan.final(of: $0.zhuyin)) }, "level 1 only uses its finals")
    }
}
