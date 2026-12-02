// Registers the input method bundle with the system. Usage: swift register.swift /path/to/App.app
import Carbon
let url = URL(fileURLWithPath: CommandLine.arguments[1]) as CFURL
let status = TISRegisterInputSource(url)
print(status == noErr ? "已登錄輸入法" : "登錄失敗：\(status)")
