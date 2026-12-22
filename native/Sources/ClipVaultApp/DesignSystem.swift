import SwiftUI

enum VaultAccent: String, CaseIterable, Identifiable {
    case mint
    case blue
    case violet
    case coral
    case amber

    var id: String { rawValue }

    var name: String {
        switch self {
        case .mint: return "Mint"
        case .blue: return "Blue"
        case .violet: return "Violet"
        case .coral: return "Coral"
        case .amber: return "Amber"
        }
    }

    var color: Color {
        switch self {
        case .mint: return Color(red: 0.20, green: 0.78, blue: 0.62)
        case .blue: return Color(red: 0.25, green: 0.55, blue: 0.96)
        case .violet: return Color(red: 0.55, green: 0.40, blue: 0.94)
        case .coral: return Color(red: 0.94, green: 0.38, blue: 0.32)
        case .amber: return Color(red: 0.94, green: 0.64, blue: 0.16)
        }
    }
}

private struct VaultAccentKey: EnvironmentKey {
    static let defaultValue = VaultAccent.mint.color
}

extension EnvironmentValues {
    var vaultAccent: Color {
        get { self[VaultAccentKey.self] }
        set { self[VaultAccentKey.self] = newValue }
    }
}

enum VaultMotion {
    static let press = Animation.spring(duration: 0.2, bounce: 0)
}

/// Feedback on press for a whole card, without moving its neighbours.
struct VaultCardButtonStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.98 : 1)
            .opacity(configuration.isPressed ? 0.85 : 1)
            .animation(VaultMotion.press, value: configuration.isPressed)
    }
}

enum VaultSurface {
    static func adaptive(_ light: NSColor, _ dark: NSColor) -> Color {
        Color(nsColor: NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light })
    }
    /// A vault with the lights down, or cool paper in light mode.
    static let page = adaptive(NSColor(srgbRed: 0.945, green: 0.957, blue: 0.949, alpha: 1),
                               NSColor(srgbRed: 0.055, green: 0.071, blue: 0.067, alpha: 1))
    /// Opaque on purpose. Overlapping shapes in the mark must not show through.
    static let ink = adaptive(NSColor(srgbRed: 0.055, green: 0.071, blue: 0.067, alpha: 1),
                              NSColor(srgbRed: 0.914, green: 0.937, blue: 0.925, alpha: 1))
    static let raised = adaptive(.white, NSColor(srgbRed: 0.090, green: 0.114, blue: 0.106, alpha: 1))
}

extension Font {
    /// Wide headings give the library its voice. Body text stays standard.
    static func vaultHeading(_ style: Font.TextStyle) -> Font {
        .system(style, weight: .bold).width(.expanded)
    }
}

/// A clip at a glance. Each bar is a slice of the recording and tall bars are
/// detected moments, colored by EventStyle. A flat strip means nothing was detected.
struct MomentStrip: View {
    let moments: [ClipMoment]
    let duration: Double
    var barWidth: CGFloat = 3
    var gap: CGFloat = 3
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Canvas { context, size in
            let count = max(1, Int((size.width + gap) / (barWidth + gap)))
            var strongest: [Int: EventStyle] = [:]
            for moment in moments where duration > 0 && moment.kind != "buy phase" {
                let bar = min(count - 1, max(0, Int(moment.start / duration * Double(count))))
                let style = EventStyle(moment)
                if style.height > strongest[bar]?.height ?? 0 { strongest[bar] = style }
            }
            for bar in 0..<count {
                let style = strongest[bar]
                let height = max(barWidth, size.height * (style?.height ?? 0.18))
                let rect = CGRect(x: CGFloat(bar) * (barWidth + gap), y: (size.height - height) / 2,
                                  width: barWidth, height: height)
                EventBar.draw(style ?? .other, in: rect, color: style?.color(accent: accent) ?? .primary.opacity(0.16),
                              context: context)
            }
        }
        .accessibilityHidden(true)
    }
}

enum VaultMetrics {
    static let cornerRadius: CGFloat = 14
    static let hairline = Color.primary.opacity(0.10)
    static let subtleFill = Color.primary.opacity(0.045)
}

struct VaultPanel<Content: View>: View {
    let content: Content

    init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    var body: some View {
        content
            .background(Color(nsColor: .controlBackgroundColor).opacity(0.72))
            .clipShape(RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous)
                    .stroke(VaultMetrics.hairline, lineWidth: 1)
            }
    }
}

struct VaultSectionHeader: View {
    let title: String
    var detail: String? = nil

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title)
                .font(.vaultHeading(.largeTitle))
            Spacer(minLength: 16)
            if let detail {
                Text(detail)
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
        }
    }
}
