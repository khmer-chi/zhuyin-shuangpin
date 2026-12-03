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
        let sources = TISCreateInputSourceList(filter, true)?.takeRetainedValue() as? [TISInputSource] ?? []
        for s in sources { TISEnableInputSource(s) }
    }
    exit(status == noErr ? 0 : 1)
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
