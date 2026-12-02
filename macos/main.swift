import Cocoa
import InputMethodKit

// Data lives in ~/Library/Application Support/ZhuyinShuangpin (dict.tsv, static_lm.arpa, user.json, scheme.json, settings.json).
let dataDir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
    .appendingPathComponent("ZhuyinShuangpin")
try? FileManager.default.createDirectory(at: dataDir, withIntermediateDirectories: true)
let initStatus = zsp_init(dataDir.path)
NSLog("ZhuyinShuangpin: zsp_init=%d data=%@", initStatus, dataDir.path)

let connectionName = Bundle.main.infoDictionary?["InputMethodConnectionName"] as? String ?? "ZhuyinShuangpin_Connection"
guard let server = IMKServer(name: connectionName, bundleIdentifier: Bundle.main.bundleIdentifier) else {
    fatalError("ZhuyinShuangpin: cannot start IMKServer")
}
let candidatesWindow = IMKCandidates(server: server, panelType: kIMKSingleColumnScrollingCandidatePanel)!

NSApplication.shared.run()
