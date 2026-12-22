import SwiftUI

/// Clipvault's buttons. Primary is the same solid accent as Scan, so there is
/// one look for "do the main thing" and one for everything else.
struct VaultButtonStyle: ButtonStyle {
    enum Role { case primary, secondary, quiet, danger }
    enum Size { case small, regular, large }
    var role = Role.secondary
    var size = Size.regular
    var fills = false

    func makeBody(configuration: Configuration) -> some View {
        Face(configuration: configuration, role: role, size: size, fills: fills)
    }

    private struct Face: View {
        let configuration: Configuration
        let role: Role
        let size: Size
        let fills: Bool
        @State private var hovering = false
        @Environment(\.isEnabled) private var enabled
        @Environment(\.vaultAccent) private var accent
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @Environment(\.colorSchemeContrast) private var contrast

        private var height: CGFloat { switch size { case .small: 26; case .regular: 32; case .large: 38 } }
        private var radius: CGFloat { switch size { case .small: 7; case .regular: 9; case .large: 10 } }
        private var font: Font { size == .small ? .callout.weight(.medium) : size == .large ? .headline : .body.weight(.medium) }

        private var fill: Color {
            let lit = hovering && enabled
            switch role {
            case .primary: return enabled ? accent : .primary.opacity(0.08)
            case .secondary: return .primary.opacity(lit ? 0.13 : 0.08)
            case .quiet: return .primary.opacity(lit ? 0.08 : 0)
            case .danger: return EventStyle.death.color(accent: accent).opacity(lit ? 0.26 : 0.17)
            }
        }

        var body: some View {
            let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
            configuration.label
                .labelStyle(VaultButtonLabel())
                .font(font)
                .lineLimit(1)
                .foregroundStyle(role == .primary && enabled ? AnyShapeStyle(.black.opacity(0.85)) : AnyShapeStyle(.primary))
                .padding(.horizontal, size == .small ? 10 : size == .large ? 16 : 13)
                .frame(maxWidth: fills ? .infinity : nil)
                .frame(height: height)
                .background(fill, in: shape)
                .overlay { shape.strokeBorder(contrast == .increased ? Color.primary.opacity(0.6) : .clear) }
                .contentShape(shape)
                .opacity(enabled ? 1 : 0.45)
                .brightness(configuration.isPressed ? -0.08 : role == .primary && hovering && enabled ? 0.05 : 0)
                .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
                .animation(VaultMotion.press, value: configuration.isPressed)
                .animation(VaultMotion.press, value: hovering)
                .onHover { hovering = $0 }
        }
    }
}

private struct VaultButtonLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 7) {
            configuration.icon.imageScale(.medium)
            configuration.title
        }
    }
}

extension ButtonStyle where Self == VaultButtonStyle {
    static func vault(_ role: VaultButtonStyle.Role = .secondary, size: VaultButtonStyle.Size = .regular,
                      fills: Bool = false) -> VaultButtonStyle {
        VaultButtonStyle(role: role, size: size, fills: fills)
    }
}

/// A square button holding one symbol.
struct VaultIconButtonStyle: ButtonStyle {
    var side: CGFloat = 26

    func makeBody(configuration: Configuration) -> some View { Face(configuration: configuration, side: side) }

    private struct Face: View {
        let configuration: Configuration
        let side: CGFloat
        @State private var hovering = false
        @Environment(\.isEnabled) private var enabled

        var body: some View {
            configuration.label
                .labelStyle(.iconOnly)
                .font(.body.weight(.medium))
                .frame(width: side, height: side)
                .background(Color.primary.opacity(hovering && enabled ? 0.1 : 0),
                            in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .contentShape(Rectangle())
                .opacity(!enabled ? 0.4 : configuration.isPressed ? 0.6 : 1)
                .onHover { hovering = $0 }
        }
    }
}

/// Two or three choices side by side, for switching what a column shows.
struct VaultSegments<Value: Hashable>: View {
    let options: [(value: Value, title: String)]
    @Binding var selection: Value

    var body: some View {
        HStack(spacing: 2) {
            ForEach(options, id: \.value) { option in
                let selected = selection == option.value
                Button { selection = option.value } label: {
                    Text(option.title)
                        .font(.callout.weight(selected ? .semibold : .medium))
                        .foregroundStyle(selected ? .primary : .secondary)
                        .frame(maxWidth: .infinity)
                        .frame(height: 28)
                        .background(selected ? VaultSurface.page : .clear,
                                    in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
        .padding(3)
        .background(VaultMetrics.subtleFill, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

struct VaultField: View {
    let prompt: String
    @Binding var text: String
    var symbol: String?

    var body: some View {
        HStack(spacing: 8) {
            if let symbol { Image(systemName: symbol).foregroundStyle(.secondary) }
            TextField(prompt, text: $text).textFieldStyle(.plain)
        }
        .padding(.horizontal, 11)
        .frame(height: 34)
        .background(VaultMetrics.subtleFill, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: 9, style: .continuous).stroke(VaultMetrics.hairline) }
    }
}
