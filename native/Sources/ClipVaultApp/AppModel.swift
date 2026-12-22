import AppKit
import Foundation
import UniformTypeIdentifiers

@MainActor
final class AppModel: ObservableObject {
    private static let requiredModelKeys: Set<String> = ["vision", "transcription", "embedding"]
    @Published var selectedDestination: SidebarDestination = .library
    @Published var clips: [ClipRecord] = []
    @Published var selectedClip: ClipRecord?
    @Published var jobs: [JobRecord] = []
    @Published var folders: [FolderRecord] = []
    @Published var searchText = "" {
        didSet {
            if oldValue != searchText { invalidateSearch() }
        }
    }
    @Published var searching = false
    @Published var searchResults: [ClipRecord] = []
    @Published var searchNotice = ""
    @Published var searched = false
    @Published var batchNotice = ""
    private var scanNotice = ""
    private var searchRequest = 0
    private var libraryRequest = 0
    @Published var status = "Starting Clipvault…"
    @Published var diagnostic = ""
    @Published var clipsFolder = ""
    @Published var gameApplications: [URL] = []
    @Published var isGameRunning = false
    @Published var indexedClipCount = 0
    @Published var lastScanAt = ""
    @Published var isIndexing = false
    @Published var indexProgress: Double?
    @Published var indexingDetail = ""
    @Published private(set) var scan = ScanProgress()
    @Published var modelStatuses: [ModelStatusRecord] = []
    @Published var modelDownloadStatus = ""
    @Published var isDownloadingModels = false
    @Published var modelRuntimeState = "unloaded"
    @Published var loadedModelCount = 0
    @Published var modelRuntimeMessage = ""
    @Published var isChangingModelRuntime = false

    private let backend = BackendClient()
    private let gameMonitor = GameActivityMonitor()
    private var started = false

    init() {
        backend.onDiagnostic = { [weak self] text in self?.diagnostic.append(text) }
        backend.onTermination = { [weak self] code in
            self?.isIndexing = false
            self?.status = "Backend stopped (\(code))"
        }
        backend.onEvent = { [weak self] event, payload in
            guard let self else { return }
            if event == "libraryChanged" { self.refresh() }
            if event == "batchChanged" { self.receiveBatchChange(payload) }
            if event == "modelDownloadProgress" { self.receiveModelProgress(payload) }
            if event == "indexProgress" { self.receiveIndexProgress(payload) }
            if event == "sourceAvailability" { self.receiveSourceAvailability(payload) }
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
        let bundledPythonCandidate = Bundle.main.resourceURL?
            .appendingPathComponent("backend/bin/python").path
        let bundledPython = bundledPythonCandidate.flatMap {
            FileManager.default.isExecutableFile(atPath: $0) ? $0 : nil
        }
        let developmentPython = URL(fileURLWithPath: repository)
            .appendingPathComponent(".venv/bin/python").path
        let python = environment["CLIPVAULT_ENGINE_PYTHON"]
            ?? bundledPython
            ?? (FileManager.default.isExecutableFile(atPath: developmentPython)
                ? developmentPython : "/usr/bin/python3")
        var backendEnvironment = [
            "PYTHONDONTWRITEBYTECODE": "1",
            "CLIPVAULT_FAKE_PROVIDERS": environment["CLIPVAULT_FAKE_PROVIDERS"] ?? "0",
        ]
        if Bundle.main.object(forInfoDictionaryKey: "ClipvaultPresentation") as? Bool == true {
            let root = Bundle.main.bundleURL.deletingLastPathComponent()
            backendEnvironment["CLIPVAULT_DATA_DIR"] = root.appendingPathComponent("Library").path
            backendEnvironment["CLIPVAULT_FAKE_PROVIDERS"] = "0"
            backendEnvironment["HF_HUB_OFFLINE"] = "1"
            backendEnvironment["TRANSFORMERS_OFFLINE"] = "1"
        }
        if let bundledPython {
            let bundledBin = URL(fileURLWithPath: bundledPython).deletingLastPathComponent().path
            backendEnvironment["PATH"] = bundledBin + ":/usr/bin:/bin"
            backendEnvironment["CLIPVAULT_BUNDLED"] = "1"
        } else {
            backendEnvironment["PYTHONPATH"] = URL(fileURLWithPath: repository)
                .appendingPathComponent("src").path
        }
        do {
            try backend.launch(
                executable: URL(fileURLWithPath: python), arguments: ["-m", "clipvault"],
                environment: backendEnvironment
            )
            backend.send(method: "handshake", params: ["protocolVersion": BackendClient.protocolVersion]) { [weak self] result in
                switch result {
                case .success:
                    self?.status = "Ready"
                    self?.loadSettings()
                    self?.refreshModelStatus()
                    self?.refreshModelRuntimeStatus()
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
            self?.updateSetupGuidance()
        }
    }

    func refresh() {
        refreshClipsForSelection()
        refreshJobs()
        refreshFolders()
        refreshLibraryStats()
    }

    private func refreshJobs() {
        backend.send(method: "listJobs") { [weak self] result in
            if case let .success(values as [[String: Any]]) = result {
                self?.jobs = values.compactMap(JobRecord.init)
            }
        }
    }

    func refreshClipsForSelection() {
        libraryRequest += 1
        let request = libraryRequest
        let params: [String: Any]
        switch selectedDestination {
        // The engine returns 100 clips unless a limit is given.
        case let .folder(folderID): params = ["folderId": folderID, "limit": 100_000]
        case .library: params = ["limit": 100_000]
        case .search:
            if searched { search() }
            return
        case .jobs: refreshJobs(); return
        case .settings: return
        }
        backend.send(method: "listClips", params: params) { [weak self] result in
            guard self?.libraryRequest == request else { return }
            if case let .success(values as [[String: Any]]) = result {
                self?.clips = values.compactMap(ClipRecord.init)
            }
        }
    }

    func refreshFolders() {
        backend.send(method: "listFolders") { [weak self] result in
            if case let .success(values as [[String: Any]]) = result {
                self?.folders = values.compactMap(FolderRecord.init)
            }
        }
    }

    func refreshLibraryStats() {
        backend.send(method: "getLibraryStats") { [weak self] result in
            guard case let .success(value as [String: Any]) = result else { return }
            self?.indexedClipCount = (value["clipCount"] as? NSNumber)?.intValue ?? 0
            self?.lastScanAt = value["lastScanAt"] as? String ?? ""
        }
    }

    func refreshModelStatus() {
        backend.send(method: "getModelStatus") { [weak self] result in
            if case let .success(values as [[String: Any]]) = result {
                self?.modelStatuses = values.compactMap(ModelStatusRecord.init)
                self?.updateSetupGuidance()
            }
        }
    }

    func refreshModelRuntimeStatus() {
        backend.send(method: "getModelRuntimeStatus") { [weak self] result in
            if case let .success(value as [String: Any]) = result {
                self?.receiveModelRuntimeStatus(value)
            }
        }
    }

    var modelsLoaded: Bool { modelRuntimeState == "loaded" }
    var anyModelsLoaded: Bool { loadedModelCount > 0 }

    var requiredModelsReady: Bool {
        let required = modelStatuses.filter { Self.requiredModelKeys.contains($0.id) }
        return required.count == Self.requiredModelKeys.count
            && required.allSatisfy { $0.state == "ready" }
    }

    var setupNeedsAttention: Bool {
        clipsFolder.isEmpty || (!modelStatuses.isEmpty && !requiredModelsReady)
    }

    private func updateSetupGuidance() {
        if clipsFolder.isEmpty {
            selectedDestination = .settings
            status = "Choose your clips folder to finish setup"
        } else if !modelStatuses.isEmpty && !requiredModelsReady {
            selectedDestination = .settings
            status = "Download the required local models to finish setup"
        } else if status.contains("finish setup") {
            status = "Ready"
        }
    }

    func downloadModels() {
        guard !isDownloadingModels else { return }
        isDownloadingModels = true
        modelDownloadStatus = "Preparing download…"
        let missingRequired = modelStatuses
            .filter { Self.requiredModelKeys.contains($0.id) && $0.state != "ready" }
            .map(\.id)
        let keys = missingRequired.isEmpty ? Array(Self.requiredModelKeys).sorted() : missingRequired
        backend.send(method: "downloadModels", params: ["keys": keys]) { [weak self] result in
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

    func loadModels() {
        changeModelRuntime(
            method: "loadModels",
            pendingMessage: "Loading required models into memory…",
            successMessage: "Required models are loaded."
        )
    }

    func unloadModels() {
        changeModelRuntime(
            method: "unloadModels",
            pendingMessage: "Unloading models from memory…",
            successMessage: "Models are unloaded."
        )
    }

    private func changeModelRuntime(
        method: String,
        pendingMessage: String,
        successMessage: String
    ) {
        guard !isChangingModelRuntime, !isIndexing else { return }
        isChangingModelRuntime = true
        modelRuntimeMessage = pendingMessage
        backend.send(method: method) { [weak self] result in
            guard let self else { return }
            self.isChangingModelRuntime = false
            switch result {
            case let .success(value as [String: Any]):
                self.receiveModelRuntimeStatus(value)
                self.modelRuntimeMessage = successMessage
            case .success:
                self.modelRuntimeMessage = "Clipvault returned an invalid model status."
            case let .failure(error):
                self.modelRuntimeMessage = error.localizedDescription
            }
        }
    }

    private func receiveModelRuntimeStatus(_ value: [String: Any]) {
        modelRuntimeState = value["state"] as? String ?? "unloaded"
        loadedModelCount = (value["loadedCount"] as? NSNumber)?.intValue ?? 0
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
        isIndexing = true
        let phase = payload["phase"] as? String ?? ""
        let job = (payload["jobId"] as? NSNumber)?.intValue ?? 0
        if phase == "hud" {
            scan.update(job: job, stage: "hud")
            indexProgress = nil
            indexingDetail = "Reading event banners and map labels…"
            return
        }
        if phase == "visionSegment" {
            let completed = (payload["completed"] as? NSNumber)?.intValue ?? 0
            let total = (payload["total"] as? NSNumber)?.intValue ?? 0
            indexProgress = total > 0 ? Double(completed) / Double(total) : nil
            scan.update(job: job, stage: phase, segment: indexProgress)
            indexingDetail = "Analyzing video — segment \(completed) of \(total)"
            return
        }
        guard phase == "jobStage", let state = payload["state"] as? String else { return }
        scan.update(job: job, stage: state)
        refreshJobs()
        if state == "complete" {
            refreshLibraryStats()
            if selectedDestination == .library { refreshClipsForSelection() }
        }
        indexProgress = nil
        indexingDetail = switch state {
        case "probing": "Reading clip metadata…"
        case "extracting_frames": "Sampling the video timeline…"
        case "analyzing_vision": "Reading game interface…"
        case "extracting_audio": "Preparing audio tracks…"
        case "transcribing": "Transcribing audio…"
        case "synthesizing": "Organizing clip details…"
        case "embedding": "Preparing semantic search…"
        case "complete": "Finishing the index…"
        case "failed_retryable", "failed_terminal": "Indexing needs attention"
        default: "Updating the local index…"
        }
    }

    private func receiveBatchChange(_ payload: [String: Any]) {
        switch payload["state"] as? String {
        case "starting":
            batchNotice = ""
            refreshJobs()
            isIndexing = true
            indexProgress = nil
            let count = (payload["count"] as? NSNumber)?.intValue ?? 0
            scan.begin(total: count)
            indexingDetail = count == 1 ? "Preparing 1 clip…" : "Preparing \(count) clips…"
        case "finished":
            isIndexing = false
            indexProgress = nil
            indexingDetail = ""
            let result = payload["result"] as? [String: Any]
            if let error = result?["error"] as? [String: Any] {
                status = error["message"] as? String ?? "Indexing stopped with an error"
            } else if let jobs = result?["jobs"] as? [[String: Any]],
                      let failure = jobs.compactMap(JobRecord.init).first(where: { $0.state.hasPrefix("failed") || $0.state == "unavailable" }) {
                status = failure.errorMessage.isEmpty ? "Indexing failed. Check Activity." : failure.errorMessage
            } else if result?["cancelled"] as? Bool == true {
                status = "Indexing stopped after the last completed segment"
            } else {
                status = "Indexing finished"
            }
            batchNotice = notice(status == "Indexing finished" ? "" : status)
            refresh()
            refreshModelRuntimeStatus()
        default: break
        }
    }

    private func receiveSourceAvailability(_ payload: [String: Any]) {
        let available = payload["available"] as? Bool ?? false
        if available {
            status = "Clips folder reconnected"
            refresh()
        } else {
            status = "Clips folder unavailable — reconnect the drive or choose another folder"
        }
    }

    func chooseClipsFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.message = "Choose the folder your clips are in. Subfolders such as one per game are included."
        guard panel.runModal() == .OK, let url = panel.url else { return }
        clipsFolder = url.path
        backend.send(method: "updateSettings", params: ["clipsFolder": url.path]) { [weak self] result in
            if case let .failure(error) = result {
                self?.status = error.localizedDescription
            } else {
                self?.updateSetupGuidance()
            }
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
        guard !isIndexing else { return }
        guard !clipsFolder.isEmpty else { status = "Choose a clips folder first"; return }
        guard !isGameRunning else { status = "Indexing waits until the game closes"; return }
        batchNotice = ""
        scanNotice = ""
        isIndexing = true
        scan = ScanProgress()
        indexProgress = nil
        indexingDetail = "Scanning for new clips…"
        status = "Scanning…"
        backend.send(method: "scanLibrary", params: ["folder": clipsFolder, "assumeStable": true]) { [weak self] result in
            if case let .failure(error) = result {
                self?.finishIndexing(status: error.localizedDescription)
                return
            }
            if case let .success(value as [String: Any]) = result {
                self?.lastScanAt = value["scannedAt"] as? String ?? self?.lastScanAt ?? ""
                self?.scanNotice = (value["notices"] as? [String] ?? []).joined(separator: " ")
            }
            self?.status = "Indexing…"
            self?.indexingDetail = "Preparing local analysis…"
            self?.backend.send(method: "startInitialIndexAsync") { outcome in
                switch outcome {
                case let .success(value as [String: Any]):
                    if value["started"] as? Bool == false {
                        let reason = value["reason"] as? String ?? "not available"
                        self?.finishIndexing(status: "Indexing did not start: \(reason)")
                    } else if (value["count"] as? Int) == 0 {
                        self?.finishIndexing(status: "Library is up to date")
                    }
                case .success:
                    self?.finishIndexing(status: "Clipvault returned an invalid start result")
                case let .failure(error):
                    self?.finishIndexing(status: error.localizedDescription)
                }
            }
        }
    }

    func chooseAndIndexClips() {
        guard !isIndexing else { return }
        guard !isGameRunning else { status = "Indexing waits until the game closes"; return }
        let panel = NSOpenPanel()
        panel.title = "Choose clips to scan"
        if Bundle.main.object(forInfoDictionaryKey: "ClipvaultPresentation") as? Bool == true {
            panel.directoryURL = Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("Import")
        }
        panel.message = "Choose clips from any recorder (MP4, MOV, MKV, WebM, FLV or TS). Your original files stay in place."
        panel.prompt = "Scan Selected"
        panel.allowedContentTypes = PlaybackSource.fileTypes
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.allowsMultipleSelection = true
        guard panel.runModal() == .OK, !panel.urls.isEmpty else { return }

        let paths = panel.urls.map(\.path)
        batchNotice = ""
        scanNotice = ""
        isIndexing = true
        scan = ScanProgress()
        indexProgress = nil
        indexingDetail = paths.count == 1
            ? "Preparing selected clip…"
            : "Preparing \(paths.count) selected clips…"
        status = "Scanning selection…"
        backend.send(
            method: "scanFiles",
            params: ["paths": paths, "assumeStable": true]
        ) { [weak self] result in
            guard let self else { return }
            switch result {
            case let .success(value as [String: Any]):
                self.lastScanAt = value["scannedAt"] as? String ?? self.lastScanAt
                let jobIDs = (value["jobIds"] as? [NSNumber])?.map(\.intValue) ?? []
                guard !jobIDs.isEmpty else {
                    self.finishIndexing(status: "No clips selected for indexing")
                    return
                }
                self.status = "Indexing selected clips…"
                self.backend.send(method: "processJobsAsync", params: ["jobIds": jobIDs]) {
                    [weak self] outcome in
                    switch outcome {
                    case let .success(value as [String: Any]):
                        if value["started"] as? Bool == false {
                            let reason = value["reason"] as? String ?? "not available"
                            self?.finishIndexing(status: "Indexing did not start: \(reason)")
                        } else if (value["count"] as? Int) == 0 {
                            self?.finishIndexing(status: "Library is up to date")
                        }
                    case .success:
                        self?.finishIndexing(status: "Clipvault returned an invalid start result")
                    case let .failure(error):
                        self?.finishIndexing(status: error.localizedDescription)
                    }
                }
            case let .failure(error):
                self.finishIndexing(status: error.localizedDescription)
            default:
                self.finishIndexing(status: "Clipvault returned an invalid scan result")
            }
        }
    }

    func cancelIndexing() {
        guard isIndexing else { return }
        indexingDetail = "Stopping after the current segment…"
        status = "Stopping safely…"
        backend.send(method: "cancelBatch") { [weak self] result in
            switch result {
            case let .success(value as [String: Any]):
                if value["cancellationRequested"] as? Bool != true {
                    self?.finishIndexing(status: "No active indexing batch")
                }
            case let .failure(error):
                self?.status = error.localizedDescription
            default: break
            }
        }
    }

    func retry(_ job: JobRecord) {
        status = "Preparing retry…"
        backend.send(method: "retryJob", params: ["jobId": job.id]) { [weak self] result in
            guard let self else { return }
            if case let .failure(error) = result {
                self.status = error.localizedDescription
                return
            }
            self.isIndexing = true
            self.indexProgress = nil
            self.indexingDetail = "Resuming \(job.filename)…"
            self.backend.send(method: "processJobsAsync", params: ["jobIds": [job.id]]) {
                [weak self] outcome in
                switch outcome {
                case let .success(value as [String: Any]):
                    if value["started"] as? Bool == false {
                        let reason = value["reason"] as? String ?? "not available"
                        self?.finishIndexing(status: "Retry did not start: \(reason)")
                    }
                case let .failure(error):
                    self?.finishIndexing(status: error.localizedDescription)
                default:
                    self?.finishIndexing(status: "Clipvault returned an invalid retry result")
                }
            }
        }
    }

    /// A file the player can open. The engine copies formats macOS cannot read.
    func playbackURL(for clip: ClipRecord) async throws -> URL {
        try await withCheckedThrowingContinuation { answer in
            backend.send(method: "getPlayback", params: ["clipId": clip.id]) { result in
                answer.resume(with: result.flatMap { value in
                    guard let path = (value as? [String: Any])?["path"] as? String else {
                        return .failure(BackendClientError.malformedResponse)
                    }
                    return .success(URL(fileURLWithPath: path))
                })
            }
        }
    }

    /// The outcome, followed by anything the scan had to leave out.
    private func notice(_ outcome: String) -> String {
        [outcome, scanNotice].filter { !$0.isEmpty }.joined(separator: ". ")
    }

    private func finishIndexing(status: String) {
        isIndexing = false
        indexProgress = nil
        indexingDetail = ""
        self.status = status
        batchNotice = notice(status)
        refresh()
    }

    func createFolder(named name: String) {
        backend.send(method: "createFolder", params: ["name": name]) { [weak self] result in
            switch result {
            case let .success(value as [String: Any]):
                guard let folder = FolderRecord(value) else { return }
                self?.folders.append(folder)
                self?.selectedDestination = .folder(folder.id)
                self?.refreshClipsForSelection()
            case let .failure(error): self?.status = error.localizedDescription
            default: break
            }
        }
    }

    func rename(_ folder: FolderRecord, to name: String) {
        backend.send(
            method: "renameFolder", params: ["folderId": folder.id, "name": name]
        ) { [weak self] result in
            switch result {
            case let .success(value as [String: Any]):
                guard let updated = FolderRecord(value) else { return }
                self?.folders = self?.folders.map { $0.id == updated.id ? updated : $0 } ?? []
            case let .failure(error): self?.status = error.localizedDescription
            default: break
            }
        }
    }

    func delete(_ folder: FolderRecord) {
        backend.send(method: "deleteFolder", params: ["folderId": folder.id]) { [weak self] result in
            if case let .failure(error) = result { self?.status = error.localizedDescription; return }
            self?.folders.removeAll { $0.id == folder.id }
            if self?.selectedDestination == .folder(folder.id) {
                self?.selectedDestination = .library
            }
        }
    }

    func assign(_ clip: ClipRecord, to folder: FolderRecord) {
        backend.send(
            method: "assignClipToFolder",
            params: ["clipId": clip.id, "folderId": folder.id]
        ) { [weak self] result in
            if case let .failure(error) = result { self?.status = error.localizedDescription; return }
            self?.refreshFolders()
        }
    }

    func remove(_ clip: ClipRecord, fromFolderID folderID: Int) {
        backend.send(
            method: "removeClipFromFolder",
            params: ["clipId": clip.id, "folderId": folderID]
        ) { [weak self] result in
            if case let .failure(error) = result { self?.status = error.localizedDescription; return }
            self?.refresh()
        }
    }

    func folderName(for id: Int) -> String {
        folders.first(where: { $0.id == id })?.name ?? "Folder"
    }

    func open(_ clip: ClipRecord) {
        guard FileManager.default.fileExists(atPath: clip.filepath) else {
            batchNotice = "Source unavailable. Reconnect the drive to play this clip."
            return
        }
        selectedClip = clip
        backend.send(method: "getClip", params: ["clipId": clip.id]) { [weak self] result in
            guard let self,
                  case let .success(value as [String: Any]) = result,
                  let detail = ClipRecord(value.merging(["match_start": clip.matchStart as Any]) { old, _ in old }),
                  self.selectedClip?.id == detail.id
            else { return }
            self.selectedClip = detail
        }
    }

    func export(_ clip: ClipRecord) {
        guard !clip.filepath.isEmpty else { status = "The source clip is unavailable"; return }
        let panel = NSSavePanel()
        panel.title = "Export clip"
        panel.prompt = "Export"
        panel.nameFieldStringValue = clip.filename
        let sourceExtension = URL(fileURLWithPath: clip.filepath).pathExtension
        panel.allowedContentTypes = [UTType(filenameExtension: sourceExtension) ?? .movie]
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let destination = panel.url else { return }
        backend.send(
            method: "exportClip",
            params: [
                "clipId": clip.id,
                "destination": destination.path,
                "overwrite": true,
            ]
        ) { [weak self] result in
            switch result {
            case .success: self?.status = "Exported \(clip.filename)"
            case let .failure(error): self?.status = error.localizedDescription
            }
        }
    }

    var lastScanLabel: String {
        guard !lastScanAt.isEmpty else { return "Not scanned yet" }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        let date = formatter.date(from: lastScanAt) ?? ISO8601DateFormatter().date(from: lastScanAt)
        guard let date else { return "Last scan recorded" }
        if abs(date.timeIntervalSinceNow) < 60 { return "Scanned just now" }
        let relative = RelativeDateTimeFormatter()
        relative.unitsStyle = .abbreviated
        return "Scanned \(relative.localizedString(for: date, relativeTo: Date()))"
    }

    private func invalidateSearch() {
        searchRequest += 1
        searched = false
        searching = false
        searchResults = []
        searchNotice = ""
    }

    func search() {
        invalidateSearch()
        guard !searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let request = searchRequest
        searching = true
        backend.send(method: "searchWithStatus", params: ["query": searchText]) { [weak self] result in
            guard let self, request == self.searchRequest else { return }
            self.searching = false
            self.searched = true
            switch result {
            case let .success(payload as [String: Any]):
                self.searchResults = (payload["clips"] as? [[String: Any]] ?? []).compactMap(ClipRecord.init)
                self.searchNotice = payload["warning"] as? String ?? ""
            case let .failure(error): self.searchNotice = error.localizedDescription
            default: self.searchNotice = "Could not read search results."
            }
        }
    }

    func shutdown() { backend.shutdown() }
}
