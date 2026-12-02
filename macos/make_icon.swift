// Draws the menu-bar icon: "ㄓ" knocked out of a rounded square (same style as the
// system's 注 / 雙 icons), as a template image. Usage: swift make_icon.swift out.tiff
import Cocoa
let size = NSSize(width: 16, height: 16)
let image = NSImage(size: size, flipped: false) { rect in
    let tile = rect.insetBy(dx: 0.5, dy: 0.5)
    NSColor.black.setFill()
    NSBezierPath(roundedRect: tile, xRadius: 3, yRadius: 3).fill()
    let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 12.5, weight: .bold), .foregroundColor: NSColor.black]
    let s = NSAttributedString(string: "ㄓ", attributes: attrs)
    let b = s.size()
    NSGraphicsContext.current?.compositingOperation = .destinationOut
    s.draw(at: NSPoint(x: (rect.width - b.width) / 2, y: (rect.height - b.height) / 2 + 0.3))
    return true
}
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 32, pixelsHigh: 32, bitsPerSample: 8, samplesPerPixel: 4,
                           hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
rep.size = size
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
image.draw(in: NSRect(origin: .zero, size: size))
NSGraphicsContext.restoreGraphicsState()
try! rep.tiffRepresentation!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
