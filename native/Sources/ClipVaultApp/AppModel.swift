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
    @Published var modelStatuses: [ModelStatusRecord] = []
    @Published var modelDownloadStatus = ""
    @Published var isDownloadingModels = false

    private let backend = BackendClient()
    private let gameMonitor = GameActivityMonitor()
    private var started = false

    init() {
        backend.onDiagnostic = { [weak self] text in self?.diagnostic.append(text) }
        backend.onTermination = { [weak self] code in self?.status = "Backend stopped (\(code))" }
        backend.onEvent = { [weak self] event, payload in
            guard let self else { return }
            if ["libraryChanged", "jobChanged", "batchFinished"].contains(event) { self.refresh() }
            if event == "batchFinished" { self.status = "Indexing finished" }
            if event == "modelDownloadProgress" { self.receiveModelProgress(payload) }
            if event == "indexProgress" { self.receiveIndexProgress(payload) }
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
                case .success:
                    self?.status = "Ready"
                    self?.loadSettings()
                    self?.refreshModelStatus()
                    self?.refresh()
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

    func refreshModelStatus() {
        backend.send(method: "getModelStatus") { [weak self] result in
            if case let .success(values as [[String: Any]]) = result {
                self?.modelStatuses = values.compactMap(ModelStatusRecord.init)
            }
        }
    }

    func downloadModels() {
        guard !isDownloadingModels else { return }
        isDownloadingModels = true
        modelDownloadStatus = "Preparing download…"
        backend.send(method: "downloadModels") { [weak self] result in
            guard let self else { return }
            self.isDownloadingModels = false
            switch result {
            case .success:
                self.modelDownloadStatus = "All models are ready."
                self.refreshModelStatus()
            case let .failure(error):
                self.modelDownloadStatus = error.localizedDescription
            }
        }
    }

    private func receiveModelProgress(_ payload: [String: Any]) {
        let phase = payload["phase"] as? String ?? ""
        let name = payload["displayName"] as? String ?? "models"
        let index = (payload["modelIndex"] as? NSNumber)?.intValue ?? 0
        let count = (payload["modelCount"] as? NSNumber)?.intValue ?? modelStatuses.count
        switch phase {
        case "planned": modelDownloadStatus = "Download plan ready for \(count) models."
        case "downloading": modelDownloadStatus = "Downloading \(name) (\(index) of \(count))…"
        case "retrying": modelDownloadStatus = "Retrying \(name)…"
        case "fileProgress":
            let description = payload["description"] as? String ?? "model file"
            let completed = (payload["completedUnits"] as? NSNumber)?.int64Value ?? 0
            let total = (payload["totalUnits"] as? NSNumber)?.int64Value ?? 0
            modelDownloadStatus = total > 0
                ? "Downloading \(description): \(completed) of \(total)"
                : "Downloading \(description)…"
        case "modelComplete": modelDownloadStatus = "Downloaded \(name) (\(index) of \(count))."
        case "complete": modelDownloadStatus = "All models are ready."
        case "failed": modelDownloadStatus = payload["message"] as? String ?? "Model download failed."
        default: break
        }
    }

    private func receiveIndexProgress(_ payload: [String: Any]) {
        guard payload["phase"] as? String == "visionSegment" else { return }
        let completed = (payload["completed"] as? NSNumber)?.intValue ?? 0
        let total = (payload["total"] as? NSNumber)?.intValue ?? 0
        let samples = (payload["sampleCount"] as? NSNumber)?.intValue ?? 0
        status = "Analyzing timeline segment \(completed) of \(total) (\(samples) samples)"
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
