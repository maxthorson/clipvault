import AppKit
import Foundation
import UniformTypeIdentifiers

@MainActor
final class AppModel: ObservableObject {
    @Published var selectedPage: SidebarPage? = .library
    @Published var clips: [ClipRecord] = []
    @Published var jobs: [JobRecord] = []
    @Published var searchText = ""
    @Published var status = "Starting ClipVault…"
    @Published var diagnostic = ""
    @Published var clipsFolder = ""
    @Published var gameApplications: [URL] = []
    @Published var isGameRunning = false

    private let backend = BackendClient()
    private let gameMonitor = GameActivityMonitor()
    private var started = false

    init() {
        backend.onDiagnostic = { [weak self] text in self?.diagnostic.append(text) }
        backend.onTermination = { [weak self] code in self?.status = "Backend stopped (\(code))" }
        backend.onEvent = { [weak self] event, _ in
            guard let self else { return }
            if ["libraryChanged", "jobChanged", "batchFinished"].contains(event) { self.refresh() }
            if event == "batchFinished" { self.status = "Indexing finished" }
        }
        gameMonitor.onActivityChanged = { [weak self] active in
            guard let self else { return }
            self.isGameRunning = active
            self.backend.send(method: "setGameActivity", params: ["active": active]) { _ in }
            self.status = active ? "Game running — new clips will remain queued" : "Ready"
        }
    }

    func start() {
        guard !started else { return }
        started = true
        let environment = ProcessInfo.processInfo.environment
        let repository = environment["CLIPVAULT_REPO"] ?? FileManager.default.currentDirectoryPath
        let bundledPython = Bundle.main.url(
            forResource: "python", withExtension: nil, subdirectory: "backend/bin"
        )?.path
        let developmentPython = URL(fileURLWithPath: repository)
            .appendingPathComponent(".venv/bin/python").path
        let python = environment["CLIPVAULT_ENGINE_PYTHON"]
            ?? bundledPython
            ?? (FileManager.default.isExecutableFile(atPath: developmentPython)
                ? developmentPython : "/usr/bin/python3")
        do {
            try backend.launch(
                executable: URL(fileURLWithPath: python), arguments: ["-m", "clipvault"],
                environment: [
                    "PYTHONPATH": URL(fileURLWithPath: repository).appendingPathComponent("src").path,
                    "CLIPVAULT_FAKE_PROVIDERS": environment["CLIPVAULT_FAKE_PROVIDERS"] ?? "0",
                ]
            )
            backend.send(method: "handshake", params: ["protocolVersion": BackendClient.protocolVersion]) { [weak self] result in
                switch result {
                case .success: self?.status = "Ready"; self?.loadSettings(); self?.refresh()
                case let .failure(error): self?.status = error.localizedDescription
                }
            }
        } catch {
            status = error.localizedDescription
        }
    }

    func loadSettings() {
        backend.send(method: "getSettings") { [weak self] result in
            guard case let .success(settings as [String: Any]) = result else { return }
            self?.clipsFolder = settings["clipsFolder"] as? String ?? ""
            let ids = settings["gameBundleIDs"] as? [String] ?? []
            self?.gameMonitor.configure(bundleIDs: ids)
        }
    }

    func refresh() {
        backend.send(method: "listClips") { [weak self] result in
            if case let .success(values as [[String: Any]]) = result {
                self?.clips = values.compactMap(ClipRecord.init)
            }
        }
        backend.send(method: "listJobs") { [weak self] result in
            if case let .success(values as [[String: Any]]) = result {
                self?.jobs = values.compactMap(JobRecord.init)
            }
        }
    }

    func chooseClipsFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        clipsFolder = url.path
        backend.send(method: "updateSettings", params: ["clipsFolder": url.path]) { [weak self] result in
            if case let .failure(error) = result { self?.status = error.localizedDescription }
        }
    }

    func chooseGameApplications() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.application]
        panel.allowsMultipleSelection = true
        guard panel.runModal() == .OK else { return }
        gameApplications = panel.urls
        let identifiers = panel.urls.compactMap { Bundle(url: $0)?.bundleIdentifier }
        gameMonitor.configure(bundleIDs: identifiers)
        backend.send(method: "updateSettings", params: ["gameBundleIDs": identifiers]) { _ in }
    }

    func scanAndIndex() {
        guard !clipsFolder.isEmpty else { status = "Choose a clips folder first"; return }
        guard !isGameRunning else { status = "Indexing waits until the game closes"; return }
        status = "Scanning…"
        backend.send(method: "scanLibrary", params: ["folder": clipsFolder, "assumeStable": true]) { [weak self] result in
            if case let .failure(error) = result { self?.status = error.localizedDescription; return }
            self?.status = "Indexing…"
            self?.backend.send(method: "startInitialIndex") { outcome in
                switch outcome {
                case .success: self?.status = "Indexing finished"; self?.refresh()
                case let .failure(error): self?.status = error.localizedDescription
                }
            }
        }
    }

    func search() {
        backend.send(method: "search", params: ["query": searchText]) { [weak self] result in
            switch result {
            case let .success(values as [[String: Any]]): self?.clips = values.compactMap(ClipRecord.init)
            case let .failure(error): self?.status = error.localizedDescription
            default: break
            }
        }
    }

    func shutdown() { backend.shutdown() }
}
