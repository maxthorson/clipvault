import Foundation

struct ClipRecord: Identifiable, Hashable {
    let id: Int
    let filename: String
    let game: String
    let summary: String
    let filepath: String
    let thumbnailPath: String

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int else { return nil }
        self.id = id
        filename = value["filename"] as? String ?? "Untitled clip"
        game = value["game"] as? String ?? "Unknown"
        summary = value["summary"] as? String ?? ""
        filepath = value["filepath"] as? String ?? ""
        thumbnailPath = value["thumbnail_path"] as? String ?? ""
    }
}

struct JobRecord: Identifiable, Hashable {
    let id: Int
    let filename: String
    let state: String
    let errorMessage: String

    init?(_ value: [String: Any]) {
        guard let id = value["id"] as? Int else { return nil }
        self.id = id
        filename = value["filename"] as? String ?? "Unknown clip"
        state = value["state"] as? String ?? "unknown"
        errorMessage = value["error_message"] as? String ?? ""
    }
}

enum SidebarPage: String, CaseIterable, Identifiable {
    case library = "Library"
    case search = "Search"
    case jobs = "Jobs"
    case settings = "Settings"

    var id: String { rawValue }
    var symbol: String {
        switch self {
        case .library: return "rectangle.stack"
        case .search: return "magnifyingglass"
        case .jobs: return "list.bullet.clipboard"
        case .settings: return "gearshape"
        }
    }
}
