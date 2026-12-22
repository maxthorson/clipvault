import SwiftUI

/// What kind of thing happened, so a timeline can be read at a glance.
/// Checked for color blindness against both surfaces. Height, the cut in a
/// death bar and the labelled chips carry the same meaning without color.
enum EventStyle: String, CaseIterable {
    case kill, death, highlight, win, loss, objective, driving, other

    init(_ moment: ClipMoment) {
        let mine = moment.scope != "match"
        self = switch moment.kind.lowercased() {
        case "kill", "knockdown": mine ? .kill : .other
        case "death": mine ? .death : .other
        case "ace", "team ace", "clutch", "team wipe", "double kill", "triple kill", "quad kill", "penta kill": .highlight
        case "victory", "round won", "first place", "personal best": .win
        case "defeat", "round lost": .loss
        case "drift", "near miss", "timed challenge", "finish": .driving
        case let kind where kind.hasSuffix("planted") || kind.hasSuffix("defused") || kind.hasPrefix("objective"): .objective
        default: .other
        }
    }

    var name: String {
        switch self {
        case .kill: "Your kill"
        case .death: "Your death"
        case .highlight: "Big play"
        case .win: "Win"
        case .loss: "Loss"
        case .objective: "Objective"
        case .driving: "Driving"
        case .other: "Other"
        }
    }

    /// Relative to the strip. The taller bar wins when two share a slot.
    var height: CGFloat {
        switch self {
        case .highlight: 1
        case .kill: 0.92
        case .death: 0.84
        case .win, .loss: 0.76
        case .driving: 0.68
        case .objective: 0.6
        case .other: 0.46
        }
    }

    func color(accent: Color) -> Color {
        switch self {
        case .kill: accent
        case .death: Self.adaptive(0xCF3546, 0xD9505A)
        // Big plays and wins step aside when the accent is close to their color.
        case .highlight:
            [VaultAccent.violet.color, VaultAccent.blue.color].contains(accent) ? Self.spare : Self.adaptive(0xA955DF, 0x8F70EC)
        case .win: accent == VaultAccent.amber.color ? Self.spare : Self.adaptive(0xB08012, 0xE5C226)
        case .loss: Self.adaptive(0x3F487E, 0x99BCF5)
        case .objective: Self.adaptive(0x04869C, 0x1393B2)
        case .driving: Self.adaptive(0x8F4A0C, 0xEB7C33)
        case .other: .primary.opacity(0.5)
        }
    }

    private static let spare = adaptive(0x129272, 0x33C79E)

    static func adaptive(_ light: UInt32, _ dark: UInt32) -> Color { VaultSurface.adaptive(rgb(light), rgb(dark)) }
    private static func rgb(_ hex: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat(hex >> 16 & 0xFF) / 255, green: CGFloat(hex >> 8 & 0xFF) / 255,
                blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
    }

    /// The styles a clip uses, in a fixed order, for its legend.
    static func used(in moments: [ClipMoment]) -> [EventStyle] {
        let found = Set(moments.filter { $0.kind != "buy phase" }.map(EventStyle.init))
        return allCases.filter(found.contains)
    }
}

struct EventLegend: View {
    let moments: [ClipMoment]
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        let styles = EventStyle.used(in: moments)
        if styles.count > 1 {
            HStack(spacing: 14) {
                ForEach(styles, id: \.self) { style in
                    HStack(spacing: 6) {
                        EventBar(style: style).frame(width: 4, height: 13)
                        Text(style.name)
                    }
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .accessibilityElement(children: .combine)
        }
    }
}

/// One bar, drawn the same way everywhere it appears.
struct EventBar: View {
    let style: EventStyle
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Canvas { context, size in
            Self.draw(style, in: CGRect(origin: .zero, size: size), color: style.color(accent: accent), context: context)
        }
        .accessibilityHidden(true)
    }

    static func draw(_ style: EventStyle, in rect: CGRect, color: Color, context: GraphicsContext) {
        let radius = rect.width / 2
        guard style == .death else {
            context.fill(Path(roundedRect: rect, cornerRadius: radius), with: .color(color))
            return
        }
        // Cut in two, so a death reads as one without its color.
        let gap = max(2, rect.height * 0.16)
        let half = (rect.height - gap) / 2
        for y in [rect.minY, rect.maxY - half] {
            context.fill(Path(roundedRect: CGRect(x: rect.minX, y: y, width: rect.width, height: half), cornerRadius: radius),
                         with: .color(color))
        }
    }
}
