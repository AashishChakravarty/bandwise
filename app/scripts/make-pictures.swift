// Draws the pictures the sample-data interface asks for, as the app's `picture` command would: SF Symbols
// (black on clear) and app icons, 132 pixels a side. Writes one JSON file of base64 PNGs keyed by
// "symbol/<name>" or "app/<name>".
// Usage: swift scripts/make-pictures.swift <output-file> symbol:<name>... app:<name>=<path>...
import AppKit

let side: CGFloat = 132

func png(_ image: NSImage) -> Data? {
    guard let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(side), pixelsHigh: Int(side), bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)
    else { return nil }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let scale = min(side / image.size.width, side / image.size.height)
    let size = NSSize(width: image.size.width * scale, height: image.size.height * scale)
    image.draw(in: NSRect(x: (side - size.width) / 2, y: (side - size.height) / 2,
                          width: size.width, height: size.height))
    NSGraphicsContext.restoreGraphicsState()
    return bitmap.representation(using: .png, properties: [:])
}

guard CommandLine.arguments.count >= 2 else {
    FileHandle.standardError.write(Data("Usage: make-pictures.swift <output-file> symbol:<name>... app:<name>=<path>...\n".utf8))
    exit(2)
}
var pictures: [String: String] = [:]
for argument in CommandLine.arguments.dropFirst(2) {
    let parts = argument.split(separator: ":", maxSplits: 1).map(String.init)
    guard parts.count == 2 else { continue }
    var name = parts[1]
    var image: NSImage?
    if parts[0] == "symbol" {
        image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
            .withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: 64, weight: .regular))
    } else {
        let app = name.split(separator: "=", maxSplits: 1).map(String.init)
        guard app.count == 2, FileManager.default.fileExists(atPath: app[1]) else { continue }
        name = app[0]
        image = NSWorkspace.shared.icon(forFile: app[1])
    }
    guard let image, let data = png(image) else {
        FileHandle.standardError.write(Data("Could not draw \(argument)\n".utf8))
        continue
    }
    pictures["\(parts[0])/\(name)"] = data.base64EncodedString()
}
try JSONSerialization.data(withJSONObject: pictures).write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
