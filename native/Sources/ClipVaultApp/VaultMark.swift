import AppKit
import SwiftUI

/// The film safe: a film frame standing on safe feet. The geometry matches
/// `a-film-safe.svg` on a 256-unit square, with a simpler cut for small sizes.
struct FilmSafe: View {
    /// Handle rotation in degrees. The film rolls one hole per third of a turn,
    /// so every 120 degrees looks the same as at rest.
    var turn = 0.0
    /// 0 is locked, 1 is wide open with play showing.
    var open = 0.0
    var small = false
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Canvas { context, size in
            context.scaleBy(x: size.width / 256, y: size.height / 256)
            let ink = GraphicsContext.Shading.color(VaultSurface.ink)
            func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> Path {
                Path(roundedRect: CGRect(x: x, y: y, width: w, height: h), cornerRadius: r)
            }

            // Body, feet and the opening the door sits in.
            let shell = small ? CGRect(x: 16, y: 8, width: 224, height: 224) : CGRect(x: 24, y: 16, width: 208, height: 208)
            let opening = shell.insetBy(dx: 20, dy: 20)
            for x in small ? [48.0, 160] : [60.0, 156] {
                context.fill(small ? box(x, 224, 48, 30, 8) : box(x, 212, 40, 30, 8), with: ink)
            }
            var frame = Path(roundedRect: shell, cornerRadius: small ? 42 : 40)
            frame.addRoundedRect(in: opening, cornerSize: CGSize(width: 22, height: 22))
            context.fill(frame, with: ink, style: FillStyle(eoFill: true))

            let center = CGPoint(x: 128, y: 120)
            if open > 0.01 {
                var play = Path()
                let radius = 46 * (0.6 + 0.4 * open)
                for (index, angle) in [0.0, 120, 240].enumerated() {
                    let point = CGPoint(x: 124 + radius * cos(angle * .pi / 180), y: center.y + radius * sin(angle * .pi / 180))
                    if index == 0 { play.move(to: point) } else { play.addLine(to: point) }
                }
                play.closeSubpath()
                context.fill(play, with: .color(accent))
                context.stroke(play, with: .color(accent), style: StrokeStyle(lineWidth: 16, lineJoin: .round))
            }

            // The door swings on its left edge.
            context.drawLayer { door in
                door.translateBy(x: opening.minX, y: center.y)
                door.concatenate(CGAffineTransform(a: 1 - 0.84 * open, b: -0.14 * open, c: 0, d: 1, tx: 0, ty: 0))
                door.translateBy(x: -opening.minX, y: -center.y)
                // Overlap the frame by a hair so no seam shows when locked.
                let panel = Path(roundedRect: opening.insetBy(dx: -0.8, dy: -0.8), cornerRadius: 22)
                door.fill(panel, with: ink)
                door.clip(to: panel)
                door.blendMode = .destinationOut
                let pitch: CGFloat = small ? 84 : 56
                let roll = (CGFloat(turn) / 120 * pitch).truncatingRemainder(dividingBy: pitch)
                for column in -1...4 {
                    let x = (small ? 64 : 56) + pitch * CGFloat(column) - roll
                    for y in small ? [34.0, 178] : [38.0, 180] {
                        door.fill(small ? box(x, y, 44, 28, 7) : box(x, y, 32, 22, 6), with: .color(.black))
                    }
                }
                let hole = small ? 50.0 : 51
                door.fill(Path(ellipseIn: CGRect(x: 128 - hole, y: center.y - hole, width: hole * 2, height: hole * 2)), with: .color(.black))

                door.blendMode = .normal
                var handle = Path()
                let reach = small ? 27.0 : 29
                for arm in 0..<3 {
                    let angle = (Double(arm) * 120 - 90 + turn) * .pi / 180
                    handle.move(to: CGPoint(x: 128, y: 122))
                    handle.addLine(to: CGPoint(x: 128 + reach * cos(angle), y: 122 + reach * sin(angle)))
                }
                door.stroke(handle, with: .color(accent),
                            style: StrokeStyle(lineWidth: small ? 28 : 21, lineCap: .round, lineJoin: .round))
            }
        }
        .aspectRatio(1, contentMode: .fit)
        .accessibilityHidden(true)
    }
}

/// The mark in the app. It unlocks once on launch and once when indexing ends.
/// While clips are being indexed the handle clicks round and the film rolls.
struct VaultMark: View {
    var working = false
    @State private var unlocks = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private struct Pose {
        var turn = 0.0
        var open = 0.0
    }

    var body: some View {
        Group {
            // Indexing runs for hours. Thirty frames a second looks the same at this size.
            if working && !reduceMotion {
                TimelineView(.animation(minimumInterval: 1.0 / 30)) { timeline in
                    FilmSafe(turn: Self.clicks(at: timeline.date.timeIntervalSinceReferenceDate))
                }
            } else {
                FilmSafe().hidden().overlay {
                    Color.clear.keyframeAnimator(initialValue: Pose(), trigger: unlocks) { _, pose in
                        FilmSafe(turn: pose.turn, open: pose.open)
                    } keyframes: { _ in
                        KeyframeTrack(\.turn) {
                            SpringKeyframe(240, duration: 0.9, spring: .init(duration: 0.8, bounce: 0))
                            LinearKeyframe(240, duration: 1.1)
                            SpringKeyframe(0, duration: 0.8, spring: .init(duration: 0.7, bounce: 0))
                        }
                        KeyframeTrack(\.open) {
                            LinearKeyframe(0, duration: 0.8)
                            SpringKeyframe(1, duration: 0.6, spring: .init(duration: 0.5, bounce: 0))
                            LinearKeyframe(1, duration: 0.4)
                            SpringKeyframe(0, duration: 0.5, spring: .init(duration: 0.4, bounce: 0))
                        }
                    }
                }
            }
        }
        .frame(width: 34, height: 34)
        .onAppear { unlock() }
        .onChange(of: working) { _, isWorking in if !isWorking { unlock() } }
    }

    private func unlock() {
        if !reduceMotion { unlocks += 1 }
    }

    /// The small cut as a template, so macOS colors it to suit the menu bar.
    @MainActor static let menuBarImage: NSImage = {
        let renderer = ImageRenderer(content: FilmSafe(small: true).frame(width: 18, height: 18))
        renderer.scale = 2
        let image = renderer.nsImage ?? NSImage(systemSymbolName: "film.stack", accessibilityDescription: nil) ?? NSImage()
        image.isTemplate = true
        return image
    }()

    /// One third of a turn, then a short rest, like a lock clicking round.
    static func clicks(at time: Double) -> Double {
        let phase = (time / 1.4).truncatingRemainder(dividingBy: 1)
        let step = min(1, phase / 0.6)
        return 120 * step * step * (3 - 2 * step)
    }
}
