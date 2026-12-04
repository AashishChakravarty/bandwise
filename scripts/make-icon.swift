// make-icon.swift: renders the Bandwise app icon and packs it into an .icns file.
//
// Usage: swift scripts/make-icon.swift <output.icns>
//
// Draws a deep blue squircle tile with white Wi-Fi arcs, a light blue download arrow and an
// orange upload arrow using CoreGraphics only, writes every .iconset size (16 to 512 pt at
// @1x and @2x) into a temporary directory and runs /usr/bin/iconutil to build the .icns.

import AppKit

struct IconError: Error, CustomStringConvertible {
    let description: String
}

/// Returns an sRGB colour for a 0xRRGGBB value.
func srgb(_ hex: UInt32, alpha: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xff) / 255,
        green: CGFloat((hex >> 8) & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255,
        alpha: alpha
    )
}

/// Returns a superellipse ("squircle") path filling `rect`, close to the macOS continuous-corner tile.
func squirclePath(in rect: CGRect, exponent: CGFloat = 5, segments: Int = 720) -> CGPath {
    let path = CGMutablePath()
    for index in 0..<segments {
        let angle = CGFloat(index) / CGFloat(segments) * 2 * .pi
        let cosine = cos(angle), sine = sin(angle)
        let point = CGPoint(
            x: rect.midX + rect.width / 2 * copysign(pow(abs(cosine), 2 / exponent), cosine),
            y: rect.midY + rect.height / 2 * copysign(pow(abs(sine), 2 / exponent), sine)
        )
        if index == 0 { path.move(to: point) } else { path.addLine(to: point) }
    }
    path.closeSubpath()
    return path
}

/// Strokes a rounded arrow centred on `point`, pointing up or down, at `size` times the base arrow, in `color`.
func strokeArrow(in ctx: CGContext, at point: CGPoint, up: Bool, size: CGFloat, color: CGColor) {
    let halfLength = 90 * size, head = 50 * size, direction: CGFloat = up ? 1 : -1
    let tip = CGPoint(x: point.x, y: point.y + direction * halfLength)
    ctx.move(to: CGPoint(x: point.x, y: point.y - direction * halfLength))
    ctx.addLine(to: tip)
    ctx.move(to: CGPoint(x: tip.x - head, y: tip.y - direction * head))
    ctx.addLine(to: tip)
    ctx.addLine(to: CGPoint(x: tip.x + head, y: tip.y - direction * head))
    ctx.setStrokeColor(color)
    ctx.setLineWidth(52 * size)
    ctx.strokePath()
}

/// Draws the icon, designed on a 1024-unit canvas, into `ctx`, a bitmap `pixels` wide.
/// At 16 px it draws a simpler, pixel-aligned glyph (two arcs, 1 px strokes) so it stays legible.
func drawIcon(in ctx: CGContext, pixels: Int) {
    let scale = CGFloat(pixels) / 1024
    ctx.scaleBy(x: scale, y: scale)

    let tileRect = CGRect(x: 100, y: 100, width: 824, height: 824)
    let tile = squirclePath(in: tileRect)

    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -10 * scale), blur: 28 * scale, color: srgb(0x000000, alpha: 0.35))
    ctx.addPath(tile)
    ctx.setFillColor(srgb(0x0e3d7e))
    ctx.fillPath()
    ctx.restoreGState()

    ctx.saveGState()
    ctx.addPath(tile)
    ctx.clip()
    let gradient = CGGradient(
        colorsSpace: CGColorSpace(name: CGColorSpace.sRGB),
        colors: [srgb(0x1b64be), srgb(0x0e3d7e)] as CFArray,
        locations: [0, 1]
    )!
    ctx.drawLinearGradient(
        gradient,
        start: CGPoint(x: tileRect.midX, y: tileRect.maxY),
        end: CGPoint(x: tileRect.midX, y: tileRect.minY),
        options: []
    )
    ctx.restoreGState()

    let compact = pixels <= 16
    let center = CGPoint(x: 512, y: compact ? 448 : 373)
    let dotRadius: CGFloat = compact ? 64 : 52
    let arrowSize: CGFloat = compact ? 64.0 / 52 : 1
    let white = srgb(0xffffff)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -6 * scale), blur: 16 * scale, color: srgb(0x04173a, alpha: 0.35))
    ctx.beginTransparencyLayer(auxiliaryInfo: nil)
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)
    ctx.setStrokeColor(white)
    ctx.setLineWidth(compact ? 64 : 68)
    for radius: CGFloat in compact ? [160, 288] : [132, 246, 360] {
        ctx.addArc(center: center, radius: radius, startAngle: .pi / 4, endAngle: 3 * .pi / 4, clockwise: false)
        ctx.strokePath()
    }
    ctx.setFillColor(white)
    ctx.fillEllipse(in: CGRect(x: center.x - dotRadius, y: center.y - dotRadius, width: dotRadius * 2, height: dotRadius * 2))
    strokeArrow(in: ctx, at: CGPoint(x: center.x - 224, y: center.y), up: false, size: arrowSize, color: srgb(0x7fd0ff))
    strokeArrow(in: ctx, at: CGPoint(x: center.x + 224, y: center.y), up: true, size: arrowSize, color: srgb(0xf47230))
    ctx.endTransparencyLayer()
    ctx.restoreGState()
}

/// Renders the icon as a `pixels` × `pixels` PNG.
func pngData(pixels: Int) throws -> Data {
    guard
        let space = CGColorSpace(name: CGColorSpace.sRGB),
        let ctx = CGContext(
            data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
            space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )
    else { throw IconError(description: "could not create a \(pixels) px bitmap") }
    drawIcon(in: ctx, pixels: pixels)
    guard let image = ctx.makeImage(),
          let data = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    else { throw IconError(description: "could not encode the \(pixels) px PNG") }
    return data
}

/// Writes every iconset PNG into a temporary .iconset, converts it to `output` with iconutil and removes the temporary files.
func makeIcon(output: URL) throws {
    let fileManager = FileManager.default
    let workDir = fileManager.temporaryDirectory.appendingPathComponent("make-icon-\(UUID().uuidString)")
    let iconset = workDir.appendingPathComponent("AppIcon.iconset")
    try fileManager.createDirectory(at: iconset, withIntermediateDirectories: true)
    defer { try? fileManager.removeItem(at: workDir) }

    for points in [16, 32, 128, 256, 512] {
        try pngData(pixels: points).write(to: iconset.appendingPathComponent("icon_\(points)x\(points).png"))
        try pngData(pixels: points * 2).write(to: iconset.appendingPathComponent("icon_\(points)x\(points)@2x.png"))
    }

    try fileManager.createDirectory(at: output.deletingLastPathComponent(), withIntermediateDirectories: true)
    let iconutil = Process()
    iconutil.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
    iconutil.arguments = ["-c", "icns", iconset.path, "-o", output.path]
    try iconutil.run()
    iconutil.waitUntilExit()
    guard iconutil.terminationStatus == 0 else {
        throw IconError(description: "iconutil exited with status \(iconutil.terminationStatus)")
    }
}

let arguments = CommandLine.arguments
guard arguments.count == 2, arguments[1].hasSuffix(".icns") else {
    FileHandle.standardError.write(Data("usage: swift scripts/make-icon.swift <output.icns>\n".utf8))
    exit(64)
}
do {
    let output = URL(fileURLWithPath: arguments[1])
    try makeIcon(output: output)
    print("Wrote \(output.path)")
} catch {
    FileHandle.standardError.write(Data("make-icon: \(error)\n".utf8))
    exit(1)
}
