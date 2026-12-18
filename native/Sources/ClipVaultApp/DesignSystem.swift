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

enum VaultMetrics {
    static let cornerRadius: CGFloat = 14
    static let hairline = Color.primary.opacity(0.10)
    static let subtleFill = Color.primary.opacity(0.045)
}

struct VaultMark: View {
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        HStack(alignment: .center, spacing: 3) {
            ForEach([9.0, 18.0, 13.0, 22.0, 11.0], id: \.self) { height in
                Capsule()
                    .fill(accent)
                    .frame(width: 3, height: height)
            }
        }
        .frame(width: 28, height: 28)
        .accessibilityHidden(true)
    }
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
                .font(.system(size: 30, weight: .semibold, design: .rounded))
                .tracking(-0.8)
            Spacer(minLength: 16)
            if let detail {
                Text(detail)
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
        }
    }
}
