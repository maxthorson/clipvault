import SwiftUI

struct FolderRecord: Identifiable, Hashable {
    let id: Int
    var name: String
    var icon: String
    var color: String
    let kind: String
    let group: String
    let clipCount: Int

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int else { return nil }
        self.id = id
        name = value["name"] as? String ?? "Untitled folder"
        kind = value["kind"] as? String ?? "manual"
        group = value["group"] as? String ?? "mine"
        let saved = value["icon"] as? String ?? ""
        icon = saved.isEmpty ? "folder" : saved
        color = value["color"] as? String ?? ""
        clipCount = (value["clip_count"] as? NSNumber)?.intValue ?? 0
    }

    var isFavorites: Bool { kind == "favorites" }
    /// Clips can only be filed by hand into folders that do not fill themselves.
    var acceptsClips: Bool { kind == "manual" }
}

enum FolderLook {
    static let icons = [
        "folder", "star", "heart", "trophy", "medal", "crown", "flag.checkered", "target",
        "scope", "bolt", "flame", "shield", "figure.fall", "airplane", "car.side", "steeringwheel",
        "gamecontroller", "dpad", "cube", "hammer", "map", "mountain.2", "moon.stars", "sun.max",
        "person.2", "person.3", "face.smiling", "bubble.left", "music.note", "film", "camera", "bookmark",
    ]
    static let colors: [(id: String, name: String)] = [
        ("", "Accent"), ("mint", "Mint"), ("lime", "Lime"), ("amber", "Amber"), ("coral", "Coral"),
        ("pink", "Pink"), ("violet", "Violet"), ("blue", "Blue"), ("sky", "Sky"), ("slate", "Slate"),
    ]

    static func color(_ id: String, accent: Color) -> Color {
        switch id {
        case "pink": EventStyle.adaptive(0xD13F86, 0xEF75AE)
        case "sky": EventStyle.adaptive(0x1583AD, 0x5CC3EA)
        case "lime": EventStyle.adaptive(0x5B8A12, 0xA5D143)
        case "slate": EventStyle.adaptive(0x5C6B78, 0x9AA9B5)
        case "mint": EventStyle.adaptive(0x129272, 0x33C79E)
        case "amber": EventStyle.adaptive(0xB9770A, 0xF0A329)
        default: VaultAccent(rawValue: id)?.color ?? accent
        }
    }

    /// An icon from a newer version may not exist on this Mac.
    static func symbol(_ name: String) -> String {
        // Every card asks for each folder's icon, so remember the answers.
        if let known = knownSymbols.object(forKey: name as NSString) { return known as String }
        let symbol = NSImage(systemSymbolName: name, accessibilityDescription: nil) == nil ? "folder" : name
        knownSymbols.setObject(symbol as NSString, forKey: name as NSString)
        return symbol
    }

    private static let knownSymbols = NSCache<NSString, NSString>()
}

struct FolderIcon: View {
    let icon: String
    let color: String
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Image(systemName: FolderLook.symbol(icon))
            .resizable()
            .scaledToFit()
            .symbolVariant(.fill)
            .foregroundStyle(FolderLook.color(color, accent: accent))
    }
}

struct FolderRow: View {
    let folder: FolderRecord
    let edit: () -> Void
    let restyle: (_ icon: String, _ color: String) -> Void
    let delete: () -> Void

    var body: some View {
        HStack {
            Label { Text(folder.name).lineLimit(1) } icon: {
                // Symbols differ in width. A fixed box keeps the names in one line.
                FolderIcon(icon: folder.icon, color: folder.color).frame(width: 18, height: 15)
            }
            Spacer(minLength: 6)
            Text("\(folder.clipCount)")
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
        }
        .font(.system(size: 13, weight: .medium))
        .padding(.vertical, 3)
        .help(folder.kind == "auto" ? "\(folder.name) fills itself as clips are indexed" : folder.name)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(folder.name), \(folder.clipCount) \(folder.clipCount == 1 ? "clip" : "clips")")
        .contextMenu {
            Button("Edit folder…", systemImage: "pencil", action: edit)
            Menu("Color", systemImage: "paintpalette") {
                ForEach(FolderLook.colors, id: \.id) { option in
                    Button { restyle(folder.icon, option.id) } label: {
                        Label(option.name, systemImage: folder.color == option.id ? "checkmark" : "")
                    }
                }
            }
            if !folder.isFavorites {
                Divider()
                Button("Delete folder…", systemImage: "trash", role: .destructive, action: delete)
            }
        }
    }
}

/// One sheet for making and changing a folder: its name, icon and color.
struct FolderEditor: View {
    let folder: FolderRecord?
    let save: (_ name: String, _ icon: String, _ color: String) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.vaultAccent) private var accent
    @State private var name: String
    @State private var icon: String
    @State private var color: String
    @FocusState private var focused: Bool

    init(folder: FolderRecord?, save: @escaping (String, String, String) -> Void) {
        self.folder = folder
        self.save = save
        _name = State(initialValue: folder?.name ?? "")
        _icon = State(initialValue: folder?.icon ?? "folder")
        _color = State(initialValue: folder?.color ?? "")
    }

    private var cleaned: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var tint: Color { FolderLook.color(color, accent: accent) }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            HStack(spacing: 14) {
                FolderIcon(icon: icon, color: color)
                    .frame(width: 32, height: 28)
                    .frame(width: 56, height: 56)
                    .background(tint.opacity(0.16), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 7) {
                    Text(folder == nil ? "New folder" : "Edit folder").font(.headline)
                    VaultField(prompt: "Folder name", text: $name).focused($focused).onSubmit(submit)
                }
            }

            VStack(alignment: .leading, spacing: 9) {
                Text("Color").font(.callout.weight(.medium))
                HStack(spacing: 0) {
                    ForEach(FolderLook.colors, id: \.id) { option in
                        let selected = color == option.id
                        Button { color = option.id } label: {
                            Circle()
                                .fill(FolderLook.color(option.id, accent: accent))
                                .frame(width: 22, height: 22)
                                .overlay { if option.id.isEmpty { Text("A").font(.caption2.weight(.bold)).foregroundStyle(.black.opacity(0.7)) } }
                                .padding(4)
                                .overlay { Circle().strokeBorder(selected ? Color.primary : .clear, lineWidth: 2) }
                                .frame(maxWidth: .infinity)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(option.id.isEmpty ? "Follows the app's accent" : option.name)
                        .accessibilityLabel(option.name)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
            }

            VStack(alignment: .leading, spacing: 9) {
                Text("Icon").font(.callout.weight(.medium))
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 6), count: 8), spacing: 6) {
                    ForEach(FolderLook.icons, id: \.self) { option in
                        let selected = icon == option
                        Button { icon = option } label: {
                            Image(systemName: FolderLook.symbol(option))
                                .symbolVariant(.fill)
                                .font(.system(size: 16))
                                .foregroundStyle(selected ? tint : .secondary)
                                .frame(maxWidth: .infinity)
                                .frame(height: 36)
                                .background(selected ? tint.opacity(0.2) : VaultMetrics.subtleFill,
                                            in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(option.replacingOccurrences(of: ".", with: " "))
                        .accessibilityAddTraits(selected ? .isSelected : [])
                    }
                }
            }

            HStack(spacing: 10) {
                Spacer()
                Button("Cancel") { dismiss() }
                    .buttonStyle(.vault())
                    .keyboardShortcut(.cancelAction)
                Button(folder == nil ? "Create folder" : "Save", action: submit)
                    .buttonStyle(.vault(.primary))
                    .keyboardShortcut(.defaultAction)
                    .disabled(cleaned.isEmpty)
            }
        }
        .padding(24)
        .frame(width: 420)
        .background(VaultSurface.raised)
        .onAppear { focused = true }
    }

    private func submit() {
        guard !cleaned.isEmpty else { return }
        save(cleaned, icon, color)
        dismiss()
    }
}

/// Fills a clip's favorite star in or out. The click never opens the clip.
struct FavoriteButton: View {
    let on: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            Image(systemName: on ? "star.fill" : "star")
                .contentTransition(.symbolEffect(.replace))
        }
        .help(on ? "Remove from Favorites" : "Add to Favorites")
        .accessibilityLabel("Favorite")
        .accessibilityValue(on ? "On" : "Off")
    }

    static let gold = Color(red: 1, green: 0.78, blue: 0.24)
}
