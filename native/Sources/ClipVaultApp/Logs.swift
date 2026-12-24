import AppKit
import SwiftUI

struct LogEntry: Identifiable, Hashable {
    let id: Int
    let at: Date?
    let level: String
    let source: String
    let message: String
    let detail: String
    let clipID: Int?
    let filename: String
    let action: EngineAction?
    let count: Int

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int, let message = value["message"] as? String, !message.isEmpty else { return nil }
        self.id = id
        self.message = message
        at = engineDate(value["at"])
        level = value["level"] as? String ?? "info"
        source = value["source"] as? String ?? "engine"
        detail = value["detail"] as? String ?? ""
        clipID = value["clip_id"] as? Int
        filename = value["filename"] as? String ?? ""
        action = (value["action"] as? String).flatMap(EngineAction.init)
        count = (value["count"] as? NSNumber)?.intValue ?? 1
    }

    var sourceName: String {
        switch source {
        case "models": "Models"
        case "pipeline": "Indexing"
        case "media": "Video and audio"
        case "library": "Library"
        default: "Engine"
        }
    }

    /// Plain text for pasting into a bug report.
    var copyText: String {
        let head = "\(at?.formatted(.iso8601) ?? "") [\(level)] \(sourceName): \(message)\(count > 1 ? " (×\(count))" : "")"
        return ([head] + detail.split(separator: "\n").map { "    \($0)" }).joined(separator: "\n")
    }
}

struct LogLevelIcon: View {
    let level: String
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        switch level {
        case "error": Image(systemName: "xmark.octagon.fill").foregroundStyle(EventStyle.death.color(accent: accent)).accessibilityLabel("Error")
        case "warning": Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(EventStyle.adaptive(0xB9770A, 0xF0A329)).accessibilityLabel("Warning")
        default: Image(systemName: "info.circle").foregroundStyle(.secondary).accessibilityLabel("Information")
        }
    }
}

struct LogsView: View {
    let model: AppModel
    @State private var level: String?
    @State private var source: String?
    @State private var find = ""
    @State private var expanded: Int?
    @State private var confirmClear = false
    @State private var copied = false

    private var shown: [LogEntry] {
        model.logs.filter { entry in
            (level == nil || entry.level == level) && (source == nil || entry.source == source)
                && (find.isEmpty || "\(entry.message) \(entry.filename) \(entry.detail)".localizedCaseInsensitiveContains(find))
        }
    }
    private var sources: [(id: String, name: String)] {
        Dictionary(grouping: model.logs, by: \.source).map { (id: $0.key, name: $0.value[0].sourceName) }.sorted { $0.name < $1.name }
    }

    var body: some View {
        let entries = shown
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .center, spacing: 10) {
                    VaultSectionHeader(title: "Logs")
                    Button(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc") {
                        copy(entries.map(\.copyText).joined(separator: "\n"))
                    }
                    .buttonStyle(.vault())
                    .disabled(entries.isEmpty)
                    .help("Copies the entries below. File names are included, speech and on-screen text never are.")
                    Button("Clear", systemImage: "trash") { confirmClear = true }
                        .buttonStyle(.vault())
                        .disabled(model.logs.isEmpty)
                }
                .padding(.bottom, 18)

                HStack(spacing: 8) {
                    FilterPill(title: "All", selected: level == nil) { level = nil }
                    FilterPill(title: "Errors", count: model.logCounts["error"] ?? 0, selected: level == "error") { level = "error" }
                    FilterPill(title: "Warnings", count: model.logCounts["warning"] ?? 0, selected: level == "warning") { level = "warning" }
                    FilterPill(title: "Info", count: model.logCounts["info"] ?? 0, selected: level == "info") { level = "info" }
                    Menu {
                        Button("Everything") { source = nil }
                        ForEach(sources, id: \.id) { item in Button(item.name) { source = item.id } }
                    } label: {
                        FilterPillLabel(title: sources.first { $0.id == source }?.name ?? "From anywhere", selected: source != nil, menu: true)
                    }
                    .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                    Spacer(minLength: 8)
                    VaultField(prompt: "Find in logs", text: $find, symbol: "magnifyingglass").frame(width: 200)
                }
                .padding(.bottom, 16)

                if entries.isEmpty {
                    VStack(spacing: 10) {
                        Image(systemName: "text.page").font(.system(size: 28, weight: .light)).foregroundStyle(.secondary)
                        Text(model.logs.isEmpty ? "No logs yet" : "Nothing matches").font(.headline)
                        Text(model.logs.isEmpty ? "Scans, model problems and anything that needs your attention will be listed here."
                                                : "Try a different filter.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 320)
                } else {
                    ForEach(entries) { entry in
                        LogRow(model: model, entry: entry, expanded: expanded == entry.id) {
                            expanded = expanded == entry.id ? nil : entry.id
                        }
                    }
                    if model.moreLogs {
                        Button("Show older") { model.loadLogs(older: true) }
                            .buttonStyle(.vault())
                            .frame(maxWidth: .infinity)
                            .padding(.top, 16)
                    }
                }

                RawEngineOutput(model: model)
            }
            .padding(28)
        }
        .navigationTitle("Logs")
        .onAppear { model.loadLogs() }
        .confirmationDialog("Clear all logs?", isPresented: $confirmClear, titleVisibility: .visible) {
            Button("Clear logs", role: .destructive, action: model.clearLogs)
        } message: {
            Text("This removes the log history. Your clips and index stay as they are.")
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            if !Task.isCancelled { copied = false }
        }
    }

    private func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        copied = true
    }
}

/// Its own view, because this text can change every second.
private struct RawEngineOutput: View {
    let model: AppModel

    var body: some View {
        let text = model.diagnostic
        if !text.isEmpty {
            DisclosureGroup("Raw engine output") {
                Text(text)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.top, 8)
            }
            .font(.callout)
            .padding(.top, 28)
        }
    }
}

private struct LogRow: View {
    let model: AppModel
    let entry: LogEntry
    let expanded: Bool
    let toggle: () -> Void
    @State private var hovering = false

    private var context: String {
        [entry.at.map { Calendar.current.isDateInToday($0) ? $0.formatted(date: .omitted, time: .standard)
                                                          : $0.formatted(date: .abbreviated, time: .shortened) },
         entry.sourceName, entry.filename.isEmpty || entry.message.contains(entry.filename) ? nil : entry.filename]
            .compactMap { $0 }.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Button(action: toggle) {
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        LogLevelIcon(level: entry.level).frame(width: 18)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(entry.message)
                                .fontWeight(entry.level == "info" ? .regular : .medium)
                                .multilineTextAlignment(.leading)
                                .fixedSize(horizontal: false, vertical: true)
                            Text(context).font(.caption.monospacedDigit()).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer(minLength: 8)
                        if entry.count > 1 {
                            Text("×\(entry.count)").font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                                .help("Happened \(entry.count) times")
                        }
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(entry.detail.isEmpty)
                if let action = entry.action {
                    Button(action.title) { model.perform(action, clipID: entry.clipID) }
                        .buttonStyle(.vault(.secondary, size: .small))
                        .disabled(model.isIndexing && [.retryClip, .rescan, .unloadModels].contains(action))
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 10)

            if expanded {
                Text(entry.detail)
                    .font(.callout.monospaced())
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 40).padding(.trailing, 14).padding(.bottom, 14)
            }
        }
        .background(expanded ? VaultSurface.raised : Color.primary.opacity(hovering ? 0.05 : 0),
                    in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .onHover { hovering = $0 }
    }
}
