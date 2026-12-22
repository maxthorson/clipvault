import SwiftUI

/// A next step the engine suggests, turned into a button.
enum EngineAction: String {
    case retryClip, openClip, downloadModels, chooseFolder, rescan, installTesseract, installFFmpeg, unloadModels

    var title: String {
        switch self {
        case .retryClip: "Try again"
        case .openClip: "Open clip"
        case .downloadModels: "Download models"
        case .chooseFolder: "Choose folder…"
        case .rescan: "Scan library"
        case .installTesseract, .installFFmpeg: "Copy install command"
        case .unloadModels: "Unload models"
        }
    }
    /// Clipvault never installs system tools. It hands over the exact command.
    var command: String? {
        switch self {
        case .installTesseract: "brew install tesseract"
        case .installFFmpeg: "brew install ffmpeg"
        default: nil
        }
    }
}

struct JobRecord: Identifiable, Hashable {
    let id: Int
    let clipID: Int
    let filename: String
    let title: String
    let game: String
    let thumbnailPath: String
    let state: String
    let errorMessage: String
    let momentCount: Int
    let seconds: Double?
    let finishedAt: Date?
    let help: String
    let action: EngineAction?

    enum Group: CaseIterable { case running, attention, queued, done }

    var processing: Bool {
        ["probing", "extracting_frames", "analyzing_vision", "extracting_audio",
         "transcribing", "synthesizing", "embedding"].contains(state)
    }
    var group: Group {
        if processing { return .running }
        switch state {
        case "complete": return .done
        case "failed_retryable", "failed_terminal", "unavailable", "cancelled": return .attention
        default: return .queued
        }
    }
    var canRetry: Bool { group == .attention }

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int else { return nil }
        self.id = id
        clipID = value["clip_id"] as? Int ?? 0
        filename = value["filename"] as? String ?? "Unknown clip"
        let name = (value["title"] as? String ?? "").trimmingCharacters(in: .whitespaces)
        title = name.isEmpty ? filename : name
        game = value["game"] as? String ?? ""
        thumbnailPath = value["thumbnail_path"] as? String ?? ""
        state = value["state"] as? String ?? "unknown"
        errorMessage = value["error_message"] as? String ?? ""
        momentCount = (value["moment_count"] as? NSNumber)?.intValue ?? 0
        seconds = (value["seconds"] as? NSNumber)?.doubleValue
        finishedAt = engineDate(value["finished_at"])
        let advice = value["help"] as? [String: Any]
        help = advice?["text"] as? String ?? ""
        action = (advice?["action"] as? String).flatMap(EngineAction.init)
    }

    var stateLabel: String {
        switch state {
        case "probing": "Reading the file"
        case "extracting_frames": "Picking frames to watch"
        case "analyzing_vision": "Watching the video"
        case "extracting_audio": "Separating the audio"
        case "transcribing": "Listening for speech"
        case "synthesizing": "Writing the title and tags"
        case "embedding": "Preparing search"
        case "complete": "Finished"
        case "cancelled": "Stopped"
        case "unavailable": "File not available"
        case "failed_retryable", "failed_terminal": "Did not finish"
        default: "Waiting"
        }
    }

    var summary: String {
        guard group == .done else { return stateLabel }
        var parts = [seconds.map { "Finished in \(spokenTime($0))" } ?? "Finished"]
        parts.append(momentCount == 0 ? "no moments" : "\(momentCount) \(momentCount == 1 ? "moment" : "moments")")
        if let finishedAt { parts.append(finishedAt.formatted(.relative(presentation: .named))) }
        return parts.joined(separator: " · ")
    }
}

struct JobActivity {
    struct Stage: Identifiable {
        let id: String
        let label: String
        let state: String
        let seconds: Double?
        let note: String
    }
    struct Fact: Hashable { let label: String; let value: String }
    struct Run: Hashable { let startedAt: Date?; let seconds: Double?; let outcome: String }

    let stages: [Stage]
    let found: [Fact]
    let models: [Fact]
    let runs: [Run]
    let logs: [LogEntry]

    init(_ value: [String: Any]) {
        func rows(_ key: String) -> [[String: Any]] { value[key] as? [[String: Any]] ?? [] }
        stages = rows("stages").compactMap { row in
            guard let key = row["key"] as? String else { return nil }
            return Stage(id: key, label: row["label"] as? String ?? key, state: row["state"] as? String ?? "",
                         seconds: (row["seconds"] as? NSNumber)?.doubleValue, note: row["note"] as? String ?? "")
        }
        found = rows("found").compactMap { row in
            guard let label = row["label"] as? String, let text = row["value"] as? String, !text.isEmpty else { return nil }
            return Fact(label: label, value: text)
        }
        models = rows("models").compactMap { row in
            guard let role = row["role"] as? String, let name = row["name"] as? String else { return nil }
            return Fact(label: role, value: name)
        }
        runs = rows("runs").map { row in
            Run(startedAt: engineDate(row["started_at"]), seconds: (row["seconds"] as? NSNumber)?.doubleValue,
                outcome: row["outcome"] as? String ?? "")
        }
        logs = rows("logs").compactMap(LogEntry.init)
    }
}

private let engineDates: [ISO8601DateFormatter] = {
    let precise = ISO8601DateFormatter()
    precise.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    return [precise, ISO8601DateFormatter()]
}()

func engineDate(_ value: Any?) -> Date? {
    guard let text = value as? String, !text.isEmpty else { return nil }
    return engineDates.lazy.compactMap { $0.date(from: text) }.first
}

func spokenTime(_ seconds: Double) -> String {
    guard seconds.isFinite, seconds >= 0 else { return "" }
    if seconds < 1 { return "under 1s" }
    if seconds < 60 { return "\(Int(seconds.rounded()))s" }
    let total = Int(seconds.rounded())
    return total < 3600 ? "\(total / 60)m \(total % 60)s" : "\(total / 3600)h \(total % 3600 / 60)m"
}

struct JobsView: View {
    @ObservedObject var model: AppModel
    @State private var filter: JobRecord.Group?
    @State private var expanded: Int?

    private static let titles: [(group: JobRecord.Group, title: String)] =
        [(.running, "Working"), (.attention, "Needs attention"), (.queued, "Waiting"), (.done, "Finished")]

    /// One flat list, so a clip that moves from Working to Finished is the same row moving.
    private enum Entry: Identifiable {
        case heading(String), job(JobRecord)
        var id: String {
            switch self {
            case let .heading(title): title
            case let .job(job): "job-\(job.id)"
            }
        }
    }

    private func entries(_ groups: [JobRecord.Group: [JobRecord]]) -> [Entry] {
        Self.titles.flatMap { item -> [Entry] in
            guard let jobs = groups[item.group], filter == nil || filter == item.group else { return [] }
            return [.heading(item.title)] + sorted(jobs, in: item.group).map(Entry.job)
        }
    }

    private func sorted(_ jobs: [JobRecord], in group: JobRecord.Group) -> [JobRecord] {
        guard group == .done else { return jobs }
        return jobs.sorted { ($0.finishedAt ?? .distantPast, $0.id) > ($1.finishedAt ?? .distantPast, $1.id) }
    }

    var body: some View {
        let groups = Dictionary(grouping: model.jobs, by: \.group)
        let waiting = groups[.queued]?.count ?? 0
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                VaultSectionHeader(title: "Activity", detail: waiting == 0 ? nil : "\(waiting) waiting")
                    .padding(.bottom, 20)
                if model.isIndexing { IndexBanner(model: model).padding(.bottom, 20) }

                if model.jobs.isEmpty && !model.isIndexing {
                    VStack(spacing: 11) {
                        Image(systemName: "tray")
                            .font(.system(size: 30, weight: .light))
                            .foregroundStyle(.secondary)
                        Text("Nothing here yet").font(.headline)
                        Text("Scan your library and each clip will show what was read, how long it took and what was found.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 380)
                } else {
                    HStack(spacing: 8) {
                        FilterPill(title: "All", count: model.jobs.count, selected: filter == nil) { filter = nil }
                        ForEach(Self.titles, id: \.title) { item in
                            if let count = groups[item.group]?.count {
                                FilterPill(title: item.title, count: count, selected: filter == item.group) { filter = item.group }
                            }
                        }
                    }
                    .padding(.bottom, 8)

                    ForEach(entries(groups)) { entry in
                        switch entry {
                        case let .heading(title):
                            Text(title)
                                .font(.vaultHeading(.title3))
                                .padding(.top, 22).padding(.bottom, 8)
                                .accessibilityAddTraits(.isHeader)
                        case let .job(job):
                            JobRow(model: model, job: job, expanded: expanded == job.id) {
                                expanded = expanded == job.id ? nil : job.id
                            }
                        }
                    }
                }
            }
            .padding(28)
        }
        .navigationTitle("Activity")
        .onChange(of: groups[filter ?? .done] == nil) { _, gone in if gone { filter = nil } }
    }
}

struct JobRow: View {
    @ObservedObject var model: AppModel
    let job: JobRecord
    let expanded: Bool
    let toggle: () -> Void
    @State private var hovering = false
    @State private var activity: JobActivity?
    @Environment(\.vaultAccent) private var accent

    private var trouble: Bool { job.group == .attention && job.state != "cancelled" }
    private var symbol: String {
        switch job.group {
        case .done: "checkmark.circle.fill"
        case .running: "waveform"
        case .queued: "clock"
        case .attention: job.state == "cancelled" ? "stop.circle" : "exclamationmark.triangle.fill"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 14) {
                Button(action: toggle) { heading }
                    .buttonStyle(.plain)
                    .accessibilityLabel("\(job.title), \(job.summary)")
                    .accessibilityHint(expanded ? "Hides the details" : "Shows each step and what was found")
                if job.canRetry {
                    Button(job.action?.title ?? "Try again") { model.perform(job.action ?? .retryClip, clipID: job.clipID) }
                        .buttonStyle(.vault(.secondary, size: .small))
                        .disabled(model.isIndexing && (job.action ?? .retryClip) == .retryClip)
                }
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .rotationEffect(.degrees(expanded ? 90 : 0))
                    .animation(VaultMotion.press, value: expanded)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)

            if expanded {
                if let activity {
                    JobDetail(model: model, job: job, activity: activity)
                        .padding(.leading, 88).padding(.trailing, 14)
                        .padding(.top, 6).padding(.bottom, 18)
                } else {
                    ProgressView().controlSize(.small).padding(.leading, 88).padding(.vertical, 14)
                }
            }
        }
        .background(expanded ? VaultSurface.raised : Color.primary.opacity(hovering ? 0.05 : 0),
                    in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .onHover { hovering = $0 }
        // Asks again whenever the job moves on, so an open row stays true.
        .task(id: expanded ? job : nil) {
            if expanded { model.loadActivity(for: job) { activity = $0 } }
        }
    }

    private var heading: some View {
        HStack(spacing: 14) {
            ClipThumbnail(path: job.thumbnailPath)
                .frame(width: 64)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            VStack(alignment: .leading, spacing: 3) {
                Text(job.title).font(.body.weight(.medium)).lineLimit(1).help(job.filename)
                Label {
                    Text(trouble && !job.help.isEmpty ? job.help : job.summary).lineLimit(expanded ? nil : 1)
                } icon: {
                    Image(systemName: symbol)
                        .foregroundStyle(trouble ? EventStyle.death.color(accent: accent) :
                                         job.group == .queued || job.group == .attention ? .secondary : accent)
                }
                .font(.callout)
                .foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
        }
        .contentShape(Rectangle())
    }
}

private struct JobDetail: View {
    @ObservedObject var model: AppModel
    let job: JobRecord
    let activity: JobActivity
    @Environment(\.vaultAccent) private var accent

    private var slowest: Double { max(1, activity.stages.compactMap(\.seconds).max() ?? 1) }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 9) {
                ForEach(activity.stages) { stage in
                    GridRow {
                        Image(systemName: symbol(stage.state))
                            .foregroundStyle(stage.state == "failed" ? EventStyle.death.color(accent: accent) :
                                             ["done", "running"].contains(stage.state) ? accent : .secondary)
                            .accessibilityLabel(stage.state)
                        Text(stage.label).fontWeight(.medium)
                        Text(stage.state == "reused" ? ["Kept from last time", stage.note].filter { !$0.isEmpty }.joined(separator: " · ") : stage.note)
                            .foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Capsule().fill(accent.opacity(0.7))
                            .frame(width: stage.seconds.map { max(3, 90 * $0 / slowest) } ?? 0, height: 5)
                            .frame(width: 90, alignment: .leading)
                            .accessibilityHidden(true)
                        Text(stage.seconds.map(spokenTime) ?? "")
                            .monospacedDigit().foregroundStyle(.secondary)
                            .gridColumnAlignment(.trailing)
                    }
                }
            }
            .font(.callout)

            if !activity.found.isEmpty { facts("What was found", activity.found) }
            if !activity.models.isEmpty { facts("Models used", activity.models) }

            if activity.runs.count > 1 {
                VStack(alignment: .leading, spacing: 7) {
                    Text("Earlier tries").font(.callout.weight(.semibold))
                    ForEach(activity.runs.dropFirst(), id: \.self) { run in
                        Text([run.startedAt?.formatted(date: .abbreviated, time: .shortened), run.outcome.replacingOccurrences(of: "_", with: " "),
                              run.seconds.map(spokenTime)].compactMap { $0 }.joined(separator: " · "))
                            .font(.callout).foregroundStyle(.secondary)
                    }
                }
            }
            if !activity.logs.isEmpty {
                VStack(alignment: .leading, spacing: 7) {
                    Text("Log").font(.callout.weight(.semibold))
                    ForEach(activity.logs.prefix(8)) { entry in
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            LogLevelIcon(level: entry.level)
                            Text(entry.message).fixedSize(horizontal: false, vertical: true)
                        }
                        .font(.callout)
                    }
                }
            }

            HStack(spacing: 8) {
                if job.group == .done {
                    Button("Open clip", systemImage: "play.fill") { model.open(clipID: job.clipID) }
                        .buttonStyle(.vault(.secondary, size: .small))
                }
                Button("Show in Finder", systemImage: "folder") { model.reveal(clipID: job.clipID) }
                    .buttonStyle(.vault(.quiet, size: .small))
                Spacer(minLength: 0)
                Text(job.filename).font(.caption).foregroundStyle(.secondary)
                    .lineLimit(1).truncationMode(.middle).textSelection(.enabled)
            }
        }
    }

    private func facts(_ title: String, _ facts: [JobActivity.Fact]) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(title).font(.callout.weight(.semibold))
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 16, verticalSpacing: 5) {
                ForEach(facts, id: \.self) { fact in
                    GridRow {
                        Text(fact.label).foregroundStyle(.secondary)
                        Text(fact.value).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    }
                }
            }
            .font(.callout)
        }
    }

    private func symbol(_ state: String) -> String {
        switch state {
        case "done": "checkmark.circle.fill"
        case "reused": "arrow.uturn.backward.circle"
        case "running": "circle.dotted"
        case "failed": "xmark.circle.fill"
        case "skipped": "minus.circle"
        default: "circle"
        }
    }
}
