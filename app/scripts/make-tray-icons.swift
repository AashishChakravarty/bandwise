// Draws the menu bar icons as template images (black on clear, 18 pt at 2x): `tray.png` for normal use
// and `tray-costly.png` for costly connections.
// Usage: swift scripts/make-tray-icons.swift src-tauri/icons
import AppKit

let pixels = 36
let icons = ["tray": "arrow.up.arrow.down", "tray-costly": "personalhotspot"]

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("Usage: make-tray-icons.swift <output-directory>\n".utf8))
    exit(2)
}

for (file, symbol) in icons {
    let configuration = NSImage.SymbolConfiguration(pointSize: 26, weight: .semibold)
    guard let image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
            .withSymbolConfiguration(configuration),
          let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
            bytesPerRow: 0, bitsPerPixel: 0)
    else {
        FileHandle.standardError.write(Data("Could not draw \(symbol)\n".utf8))
        exit(1)
    }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let side = CGFloat(pixels)
    let scale = min((side - 4) / image.size.width, (side - 4) / image.size.height, 1)
    let size = NSSize(width: image.size.width * scale, height: image.size.height * scale)
    image.draw(in: NSRect(x: (side - size.width) / 2, y: (side - size.height) / 2,
                          width: size.width, height: size.height))
    NSGraphicsContext.restoreGraphicsState()
    guard let png = bitmap.representation(using: .png, properties: [:]) else { exit(1) }
    try png.write(to: URL(fileURLWithPath: CommandLine.arguments[1]).appendingPathComponent("\(file).png"))
}
