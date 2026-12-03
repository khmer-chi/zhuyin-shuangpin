import Cocoa
import Carbon
import InputMethodKit

// `ZhuyinShuangpin --register`: register this bundle as an input source and enable it, then
// exit. The .pkg postinstall runs this as the logged-in user (the system has no other tool
// for it that works without Xcode).
if CommandLine.arguments.dropFirst().first == "--register" {
    let url = Bundle.main.bundleURL
    let status = TISRegisterInputSource(url as CFURL)
    print(status == noErr ? "已登錄輸入法：\(url.path)" : "登錄失敗：\(status)")
    if status == noErr, let id = Bundle.main.bundleIdentifier {
        let filter = [kTISPropertyBundleID as String: id] as CFDictionary
        // the new source can take a moment to show up after registering
        var sources: [TISInputSource] = []
        for _ in 0..<20 {
            sources = TISCreateInputSourceList(filter, true)?.takeRetainedValue() as? [TISInputSource] ?? []
            if !sources.isEmpty { break }
            usleep(250_000)
        }
        if sources.isEmpty { print("找不到輸入法來源；請登出再登入，或到系統設定 → 鍵盤 → 輸入方式加入") }
        for s in sources { TISEnableInputSource(s) }
    }
    exit(status == noErr ? 0 : 1)
}

// `ZhuyinShuangpin --icloud-keychain-check`: whether this build can reach the recovery code
// shared through iCloud Keychain (only the Developer ID build with its provisioning profile can).
if CommandLine.arguments.dropFirst().first == "--icloud-keychain-check" {
    let (code, status) = SharedCode.read()
    switch status {
    case errSecSuccess where code != nil: print("iCloud 鑰匙圈：可用，已存有復原碼")
    case errSecItemNotFound: print("iCloud 鑰匙圈：可用，還沒有復原碼")
    case errSecMissingEntitlement: print("iCloud 鑰匙圈：這個版本沒有 keychain-access-groups 權限（\(status)）")
    default: print("iCloud 鑰匙圈：無法讀取（\(status)）")
    }
    exit(status == errSecSuccess || status == errSecItemNotFound ? 0 : 1)
}

// `ZhuyinShuangpin --sync-window <state> [--snapshot out.png]`: show the 同步 window in a fake
// state (nothing is stored or sent), for checking the layout. States: signin, progress,
// joining, pair, pair-wait, enter, new, joined, ready, showcode, showqr. With --snapshot,
// render it to a PNG and exit.
if let i = CommandLine.arguments.firstIndex(of: "--sync-window") {
    let args = CommandLine.arguments
    let state = i + 1 < args.count ? args[i + 1] : "signin"
    let app = NSApplication.shared
    _ = zsp_init(NSTemporaryDirectory() + "zsp-sync-demo")
    SyncController.shared.startDemo(state)
    SyncController.shared.showWindow()
    // the window's frame view: title bar and background included
    if let j = args.firstIndex(of: "--snapshot"), j + 1 < args.count,
       let view = NSApp.windows.first(where: \.isVisible)?.contentView?.superview {
        view.layoutSubtreeIfNeeded()
        if let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
            view.cacheDisplay(in: view.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: args[j + 1]))
        }
        exit(0)
    }
    app.run()
    exit(0)
}

// User files (user.json, scheme.json, settings.json) live in
// ~/Library/Application Support/ZhuyinShuangpin. The read-only dictionary and language model
// (dict.bin, lm.bin) ship inside the bundle's Resources in the .pkg build; a development
// build (macos/install.sh) has none there and reads them from the same user folder.
let dataDir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    .appendingPathComponent("ZhuyinShuangpin")
try? FileManager.default.createDirectory(at: dataDir, withIntermediateDirectories: true)
let initStatus: Int32
if let res = Bundle.main.resourceURL,
   ["dict.bin", "lm.bin"].allSatisfy({ FileManager.default.fileExists(atPath: res.appendingPathComponent($0).path) }) {
    initStatus = zsp_init_with(res.path, dataDir.path)
    NSLog("ZhuyinShuangpin: zsp_init_with=%d resources=%@ data=%@", initStatus, res.path, dataDir.path)
} else {
    initStatus = zsp_init(dataDir.path)
    NSLog("ZhuyinShuangpin: zsp_init=%d data=%@", initStatus, dataDir.path)
}

let connectionName = Bundle.main.infoDictionary?["InputMethodConnectionName"] as? String ?? "ZhuyinShuangpin_Connection"
guard let server = IMKServer(name: connectionName, bundleIdentifier: Bundle.main.bundleIdentifier) else {
    fatalError("ZhuyinShuangpin: cannot start IMKServer")
}
let candidatesWindow = IMKCandidates(server: server, panelType: kIMKSingleRowSteppingCandidatePanel)!

NSApplication.shared.run()
