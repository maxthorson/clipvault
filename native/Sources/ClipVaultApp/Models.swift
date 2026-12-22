import Foundation

struct ClipPropertyGroup: Hashable {
    struct Field: Hashable {
        let label: String
        let value: String
    }
    let title: String
    let fields: [Field]

    init?(_ value: [String: Any]) {
        guard let name = value["title"] as? String,
              let items = value["fields"] as? [[String: String]] else { return nil }
        title = name
        fields = items.compactMap { pair in
            guard let label = pair["label"], let text = pair["value"] else { return nil }
            return Field(label: label, value: text)
        }
    }
}

struct ClipBookmark: Hashable {
    let name: String
    let start: Double

    init?(_ value: [String: Any]) {
        guard let name = value["name"] as? String,
              let time = value["start"] as? NSNumber, time.doubleValue.isFinite,
              time.doubleValue >= 0 else { return nil }
        self.name = name
        start = time.doubleValue
    }
}

struct ClipRecord: Identifiable, Hashable {
    let id: Int
    let title: String
    let filename: String
    let game: String
    let summary: String
    let filepath: String
    let thumbnailPath: String
    let duration: Double
    let tags: [String]
    let transcript: String
    let transcriptSegments: [TranscriptSegment]
    let moments: [ClipMoment]
    let notable: [String]
    let updatedAt: String
    let matchLabel: String
    let matchStart: Double?
    let recordedAt: String
    let mapName: String
    let mapInferred: Bool
    let propertyGroups: [ClipPropertyGroup]
    let landmarks: [ClipBookmark]
    let recorderMarkers: [ClipBookmark]
    let audioTracks: [String]
    let hudAvailable: Bool?
    var mapLabel: String {
        if mapName.isEmpty { return "" }
        return mapName + (mapInferred ? " (inferred)" : "")
    }
    var captureLabel: String {
        recordedAt.isEmpty ? "Date unknown" : String(recordedAt.prefix(19)).replacingOccurrences(of: "T", with: "  ")
    }

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int else { return nil }
        self.id = id
        filename = value["filename"] as? String ?? "Untitled clip"
        let generated = (value["title"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        title = generated.isEmpty ? filename : generated
        game = value["game"] as? String ?? "Unknown"
        summary = value["summary"] as? String ?? ""
        filepath = value["filepath"] as? String ?? ""
        thumbnailPath = value["thumbnail_path"] as? String ?? ""
        duration = (value["duration"] as? NSNumber)?.doubleValue ?? 0
        tags = (value["tags"] as? String ?? "")
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        transcript = value["transcript"] as? String ?? ""
        transcriptSegments = (value["transcript_segments"] as? [[String: Any]] ?? [])
            .compactMap(TranscriptSegment.init)
        // Lists carry raw events. Only the detail response renames them.
        moments = (value["moments"] as? [[String: Any]] ?? value["events"] as? [[String: Any]] ?? [])
            .compactMap(ClipMoment.init)
        notable = (value["notable"] as? String ?? "")
            .split(separator: "|")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        updatedAt = value["updated_at"] as? String ?? ""
        recordedAt = value["recorded_at"] as? String ?? ""
        mapName = value["map_name"] as? String ?? ""
        mapInferred = ["callouts", "minimap", "minimap + callouts", "objective"].contains(value["map_source"] as? String ?? "")
        propertyGroups = (value["detail_sections"] as? [[String: Any]] ?? []).compactMap(ClipPropertyGroup.init)
        landmarks = (value["areas"] as? [[String: Any]] ?? []).compactMap(ClipBookmark.init)
        let media = value["media"] as? [String: Any]
        recorderMarkers = (media?["markers"] as? [[String: Any]] ?? []).compactMap(ClipBookmark.init)
        audioTracks = value["audio_tracks"] as? [String] ?? []
        hudAvailable = value["hud_available"] as? Bool
        matchStart = (value["match_start"] as? NSNumber)?.doubleValue
        let matches = value["matched_by"] as? [String] ?? []
        if let start = matchStart, let title = value["match_title"] as? String, start.isFinite, start >= 0 {
            matchLabel = title + String(format: " · %d:%02d", Int(start) / 60, Int(start) % 60)
        } else if matches.contains("metadata") {
            matchLabel = "Metadata"
        } else if value["matched_speech"] as? Bool == true {
            matchLabel = "Spoken phrase"
        } else if matches.contains("keyword") {
            matchLabel = "Keyword"
        } else if matches.contains("semantic") {
            matchLabel = "Similar meaning"
        } else {
            matchLabel = ""
        }
    }

    private static let recorderDate: DateFormatter = {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.dateFormat = "yyyy-MM-dd'T'HH:mm:ss"
        return format
    }()

    /// Wall-clock time where the clip was recorded, ignoring any UTC offset.
    var recordedDate: Date? {
        Self.recorderDate.date(from: recordedAt.prefix(19).replacingOccurrences(of: " ", with: "T"))
    }

    /// The engine titles a clip with its capture time when it found nothing
    /// better. The card already shows the date, so keep the time of day. It
    /// tells several clips from one evening apart.
    var displayTitle: String {
        let short = title.replacingOccurrences(
            of: #" · \d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$"#, with: "", options: .regularExpression)
        guard short != title, !short.isEmpty else { return title }
        guard let recordedDate else { return short }
        return "\(short) at \(recordedDate.formatted(date: .omitted, time: .shortened))"
    }

    var playerKills: Int { moments.filter { $0.kind == "kill" && $0.scope == "player" }.count }

    /// What happened, in order, with repeats counted.
    var momentSummary: String {
        var order: [String] = []
        var counts: [String: Int] = [:]
        for moment in moments where moment.kind != "buy phase" {
            if counts[moment.title] == nil { order.append(moment.title) }
            counts[moment.title, default: 0] += 1
        }
        return order.prefix(3).map { counts[$0]! > 1 ? "\($0) ×\(counts[$0]!)" : $0 }.joined(separator: ", ")
    }

    /// The game, map and date, leaving out whatever the title already says.
    var cardSubtitle: String {
        let date = recordedDate.map { $0.formatted(.dateTime.month(.abbreviated).day().year()) }
        let context = [game == "Unknown" ? "" : game, mapName].filter {
            !$0.isEmpty && !displayTitle.localizedCaseInsensitiveContains($0)
        }
        return (context + [date ?? "Date unknown"]).joined(separator: " · ")
    }

    var preview: String {
        let text = summary.replacingOccurrences(of: "\(game) clip. ", with: "", options: .anchored)
        let scene = text.components(separatedBy: " Action:").first ?? text
        return scene.components(separatedBy: " | ").prefix(2).joined(separator: " · ")
    }

    func matchingPassage(_ query: String) -> TranscriptSegment? {
        func normalized(_ text: String) -> String {
            text.lowercased().split(whereSeparator: { !$0.isLetter && !$0.isNumber }).joined(separator: " ")
        }
        let words = normalized(query)
        guard !words.isEmpty else { return nil }
        return transcriptSegments.first { (" " + normalized($0.text) + " ").contains(" " + words + " ") }
    }

    var durationLabel: String {
        guard duration > 0 else { return "—:—" }
        let total = Int(duration.rounded())
        return String(format: "%d:%02d", total / 60, total % 60)
    }
}

struct TranscriptSegment: Identifiable, Hashable {
    let id: String
    let start: Double
    let end: Double
    let text: String
    let track: Int
    let channel: String

    init?(_ value: [String: Any]) {
        guard let start = (value["start"] as? NSNumber)?.doubleValue,
              let end = (value["end"] as? NSNumber)?.doubleValue,
              let text = value["text"] as? String,
              !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return nil }
        self.start = start
        self.end = max(start, end)
        self.text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        track = (value["track"] as? NSNumber)?.intValue ?? 0
        channel = value["channel"] as? String ?? "Track \(track + 1)"
        id = "\(track)-\(start)-\(end)-\(self.text)"
    }
}

struct ClipMoment: Identifiable, Hashable {
    let id: String
    let start: Double
    let end: Double
    let title: String
    let kind: String
    let scope: String

    init?(_ value: [String: Any]) {
        guard let start = (value["start"] as? NSNumber)?.doubleValue,
              let end = (value["end"] as? NSNumber)?.doubleValue,
              let title = value["title"] as? String,
              !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return nil }
        self.start = start
        self.end = max(start, end)
        self.title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        kind = value["kind"] as? String ?? "visual"
        scope = value["scope"] as? String ?? ""
        id = "\(kind)-\(start)-\(end)-\(self.title)"
    }
}

struct JobRecord: Identifiable, Hashable {
    let id: Int
    let filename: String
    let state: String
    let errorMessage: String

    var processing: Bool {
        ["probing", "extracting_frames", "analyzing_vision", "extracting_audio",
         "transcribing", "synthesizing", "embedding"].contains(state)
    }

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int else { return nil }
        self.id = id
        filename = value["filename"] as? String ?? "Unknown clip"
        state = value["state"] as? String ?? "unknown"
        errorMessage = value["error_message"] as? String ?? ""
    }
}

struct ModelStatusRecord: Identifiable, Hashable {
    let id: String
    let displayName: String
    let repository: String
    let state: String
    let message: String

    init?(_ value: [String: Any]) {
        guard let key = value["key"] as? String else { return nil }
        id = key
        displayName = value["display_name"] as? String ?? key
        repository = value["repo_id"] as? String ?? ""
        state = value["state"] as? String ?? "unknown"
        message = value["message"] as? String ?? ""
    }

    var requiredForIndexing: Bool {
        ["vision", "transcription", "embedding"].contains(id)
    }
}

struct FolderRecord: Identifiable, Hashable {
    let id: Int
    let name: String
    let clipCount: Int

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int else { return nil }
        self.id = id
        name = value["name"] as? String ?? "Untitled folder"
        clipCount = (value["clip_count"] as? NSNumber)?.intValue ?? 0
    }
}

enum SidebarDestination: Hashable {
    case library
    case search
    case jobs
    case settings
    case folder(Int)

    var symbol: String {
        switch self {
        case .library: return "rectangle.stack"
        case .search: return "magnifyingglass"
        case .jobs: return "list.bullet.clipboard"
        case .settings: return "gearshape"
        case .folder: return "folder"
        }
    }
}
