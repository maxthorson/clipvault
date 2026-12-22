import AppKit
import SwiftUI

/// One icon at an exact pixel size, on the macOS grid: an 824-point tile
/// centered on a 1024-point canvas.
private struct AppIcon: View {
    let pixels: CGFloat

    var body: some View {
        let unit = pixels / 1024
        let small = pixels <= 32
        RoundedRectangle(cornerRadius: 185 * unit, style: .continuous)
            .fill(VaultSurface.page)
            .overlay { FilmSafe(small: small).padding((small ? 90 : 130) * unit) }
            .padding(small ? 60 * unit : 100 * unit)
            .frame(width: pixels, height: pixels)
            .environment(\.colorScheme, .dark)
    }
}

@MainActor private func draw(into folder: URL) throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    for points in [16, 32, 128, 256, 512] {
        for scale in [1, 2] {
            let renderer = ImageRenderer(content: AppIcon(pixels: CGFloat(points * scale)))
            guard let image = renderer.cgImage,
                  let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
            else { throw CocoaError(.fileWriteUnknown) }
            let name = "icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"
            try png.write(to: folder.appendingPathComponent(name))
        }
    }
}

try MainActor.assumeIsolated { try draw(into: URL(fileURLWithPath: CommandLine.arguments[1])) }
