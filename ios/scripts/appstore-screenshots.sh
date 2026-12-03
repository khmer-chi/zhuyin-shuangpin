#!/bin/bash
# App Store screenshots (6.9", 1320×2868) for the iPhone app → fastlane/screenshots/zh-Hant/
#
#   ios/scripts/appstore-screenshots.sh [simulator-udid]   (default: an "iPhone 17 Pro Max")
#   PREFIX=ipad- ios/scripts/appstore-screenshots.sh <iPad Pro 13-inch udid>   (13" iPad, 2064×2752)
#
# Builds the Debug app (the screenshot launch arguments are DEBUG-only), sets the simulator to
# zh-Hant-TW with a clean 9:41 status bar, then:
#   01-keyboard     試打 tab, `-demo <keys>` types 今天天氣很好 我們去公園散步 (自然碼)
#   02-practice     練習 → 詞語, driven by a throwaway XCUITest (generated below) that types a few
#                   keys right, then a wrong one, and grabs the screen while red/green marks show
#   03-schemes      鍵位 tab
#   04-sync-join    `-syncDemo join`  (demo state, nothing goes to the server)
#   05-sync-ready   `-syncDemo ready`
# Needs: xcodegen, cargo (for build_rust.sh). Work files go to a temp dir that is removed at the end.
set -euo pipefail
cd "$(dirname "$0")/../.."
REPO=$PWD
OUT=$REPO/fastlane/screenshots/zh-Hant
U=${1:-$(xcrun simctl list devices available | grep -m1 'iPhone 17 Pro Max (' | grep -oE '[0-9A-F-]{36}')}
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$OUT"

export PATH="$HOME/.cargo/bin:$PATH"
ZSP_DATA=$REPO/data/generated ./ios/build_rust.sh
(cd ios && xcodegen generate)
xcodebuild -quiet -project ios/ZhuyinShuangpin.xcodeproj -scheme ZhuyinApp -configuration Debug \
  -destination "id=$U" -derivedDataPath "$TMP/DD" CODE_SIGNING_ALLOWED=NO build

xcrun simctl boot "$U" 2>/dev/null || true
xcrun simctl bootstatus "$U" >/dev/null
xcrun simctl spawn "$U" defaults write -g AppleLanguages -array zh-Hant-TW
xcrun simctl spawn "$U" defaults write -g AppleLocale zh_TW
xcrun simctl shutdown "$U"; xcrun simctl boot "$U"; xcrun simctl bootstatus "$U" >/dev/null  # language takes effect
xcrun simctl install "$U" "$TMP/DD/Build/Products/Debug-iphonesimulator/ZhuyinApp.app"
xcrun simctl status_bar "$U" override --time 9:41 --batteryState charged --batteryLevel 100 --cellularBars 4 --wifiBars 3

shot() { # shot <name> <launch args…>
  local name=$1; shift
  xcrun simctl terminate "$U" im.taiwan.zhuyin 2>/dev/null || true
  xcrun simctl launch "$U" im.taiwan.zhuyin "$@" >/dev/null
  sleep 5
  xcrun simctl io "$U" screenshot "$OUT/${PREFIX:-}$name.png" >/dev/null 2>&1
}
shot 01-keyboard -tab preview -demo "jntmtmqihfhk womfqvgsyrsjbu"
shot 03-schemes -tab scheme
shot 04-sync-join -tab sync -syncDemo join
shot 05-sync-ready -tab sync -syncDemo ready
xcrun simctl terminate "$U" im.taiwan.zhuyin 2>/dev/null || true

# 02: a tiny UI-test project that drives the installed app by bundle id
P=$TMP/shots; mkdir -p "$P/Host" "$P/UITests"
cat > "$P/project.yml" <<'EOF'
name: Shots
options: {bundleIdPrefix: im.taiwan.shots}
settings: {base: {SWIFT_VERSION: "5.0", CODE_SIGNING_ALLOWED: NO, GENERATE_INFOPLIST_FILE: YES}}
targets:
  Host:
    type: application
    platform: iOS
    deploymentTarget: "16.0"
    sources: [Host]
    settings: {base: {INFOPLIST_KEY_UILaunchScreen_Generation: YES}}
  UITests:
    type: bundle.ui-testing
    platform: iOS
    deploymentTarget: "16.0"
    sources: [UITests]
    dependencies: [{target: Host}]
    settings: {base: {TEST_TARGET_NAME: Host}}
schemes:
  Shots:
    build: {targets: {Host: all, UITests: [test]}}
    test: {targets: [UITests]}
EOF
cat > "$P/Host/Host.swift" <<'EOF'
import SwiftUI
@main struct HostApp: App { var body: some Scene { WindowGroup { Text("host") } } }
EOF
cat > "$P/UITests/PracticeShot.swift" <<'EOF'
// Drives the 練習 tab of 注音雙拼 (im.taiwan.zhuyin): finishes a word, then presses a wrong key
// and captures the screen while the red (pressed) / green (expected) key marks are showing.
import XCTest

final class PracticeShot: XCTestCase {
    let app = XCUIApplication(bundleIdentifier: "im.taiwan.zhuyin")

    /// Key centres in points on a 440×956 pt iPhone 17 Pro Max (keyboard sits above the tab bar).
    func point(_ k: Character) -> CGVector? {
        let rows: [(String, CGFloat, CGFloat)] = [("qwertyuiop", 23.9, 688), ("asdfghjkl", 45.9, 739.5), ("zxcvbnm", 89.3, 791.5)]
        if k == " " { return CGVector(dx: 228, dy: 843.6) }
        for (r, x0, y) in rows { if let i = r.firstIndex(of: k) { return CGVector(dx: x0 + CGFloat(r.distance(from: r.startIndex, to: i)) * 43.4, dy: y) } }
        return nil
    }
    func tap(_ k: Character) { app.coordinate(withNormalizedOffset: .zero).withOffset(point(k)!).tap() }

    /// The hint line, e.g. "Y R" or "· R" (typed keys shown as ·, space as 空白)
    func hint() -> [String] {
        for t in app.staticTexts.allElementsBoundByIndex {
            let parts = t.label.split(separator: " ").map(String.init)
            if !parts.isEmpty, parts.allSatisfy({ $0 == "·" || $0 == "空白" || ($0.count == 1 && $0.first!.isUppercase) }) { return parts }
        }
        return []
    }
    func nextKey() -> Character? {
        guard let s = hint().first(where: { $0 != "·" }) else { return nil }
        return s == "空白" ? " " : Character(s.lowercased())
    }

    func testPractice() throws {
        app.launchArguments = ["-tab", "practice"]
        app.launch()
        app.buttons["詞語"].tap()
        sleep(1)
        // type correctly for a while (gives speed / accuracy numbers), ending mid-word
        for i in 0..<7 { if let k = nextKey() { tap(k) }; usleep(i % 2 == 1 ? 900_000 : 400_000) }
        guard let want = nextKey() else { return XCTFail("no hint") }
        // a neighbouring key on the same row
        let w = point(want == " " ? "b" : want)!
        let wrong: Character = "qwertyuiopasdfghjklzxcvbnm".first { $0 != want && point($0)!.dy == w.dy && abs(point($0)!.dx - w.dx) < 50 } ?? "a"
        tap(wrong)
        let png = XCUIScreen.main.screenshot().pngRepresentation
        let dir = ProcessInfo.processInfo.environment["SHOT_DIR"] ?? NSTemporaryDirectory()
        try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent((ProcessInfo.processInfo.environment["SHOT_PREFIX"] ?? "") + "02-practice.png"))
    }
}
EOF
(cd "$P" && xcodegen generate -q)
TEST_RUNNER_SHOT_DIR=$OUT TEST_RUNNER_SHOT_PREFIX=${PREFIX:-} xcodebuild -quiet test -project "$P/Shots.xcodeproj" -scheme Shots \
  -destination "id=$U" -derivedDataPath "$TMP/DD2"
ls -l "$OUT"
