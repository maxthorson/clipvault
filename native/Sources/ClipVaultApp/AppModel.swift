import AppKit
import Foundation
import Observation
import UniformTypeIdentifiers

/// Views redraw only for the properties they read, so a progress message does not
/// redraw the library.
@MainActor @Observable
final class AppModel {
    private static let requiredModelKeys: Set<String> = ["vision", "transcription", "embedding"]
    var selectedDestination: SidebarDestination = .library
    var clips: [ClipRecord] = [] { didSet { clipsRevision += 1 } }
    /// Changes whenever `clips` does.
    private(set) var clipsRevision = 0
    var selectedClip: ClipRecord?
    var jobs: [JobRecord] = []
    var folders: [FolderRecord] = []
    var searchText = "" {
        didSet {
            if oldValue != searchText { invalidateSearch() }
        }
    }
    var searching = false
    var searchResults: [ClipRecord] = []
    var searchNotice = ""
    var searched = false
    var batchNotice = "" { didSet { batchNeedsAttention = false } }
    @ObservationIgnored private var scanNotice = ""
    @ObservationIgnored private var searchRequest = 0
    @ObservationIgnored private var libraryRequest = 0
    @ObservationIgnored private var openRequest = 0
    @ObservationIgnored private var shownRequest = 0
    var status = "Starting Clipvault…"
    /// The last part of what the engine printed.
    private(set) var diagnostic = ""
    var clipsFolder = ""
    var gameApplications: [URL] = []
    var isGameRunning = false
    var indexedClipCount = 0
    var lastScanAt = ""
    var isIndexing = false
    var indexProgress: Double?
    var indexingDetail = ""
    var batchNeedsAttention = false
    private(set) var scan = ScanProgress()
    var modelStatuses: [ModelStatusRecord] = []
    var modelDownloadStatus = ""
    var isDownloadingModels = false
    var modelRuntimeState = "unloaded"
    var loadedModelCount = 0
    var modelRuntimeMessage = ""
    var isChangingModelRuntime = false
    private(set) var logs: [LogEntry] = []
    private(set) var logCounts: [String: Int] = [:]
    private(set) var moreLogs = false
    /// Errors and warnings that arrived since the Logs page was last open.
    private(set) var newProblems = 0
    private(set) var folderNotice = ""
    private(set) var createdFolders: [FolderRecord] = []
    private(set) var isGeneratingFolders = false

    private let backend = BackendClient()
    private let gameMonitor = GameActivityMonitor()
    @ObservationIgnored private var started = false
    /// Every clip passes through about eight stages, for hours, and each one reports.
    @ObservationIgnored private var jobRefreshes: Coalescer?
    @ObservationIgnored private var libraryRefreshes: Coalescer?

    init() {
        jobRefreshes = Coalescer(every: .milliseconds(500)) { [weak self] done in
            if let self { self.refreshJobs(done: done) } else { done() }
        }
        libraryRefreshes = Coalescer(every: .seconds(1)) { [weak self] done in
            if let self { self.refreshAfterClip(done: done) } else { done() }
        }
        backend.onDiagnostic = { [weak self] text in self?.diagnostic = text }
        backend.onTermination = { [weak self] code in
            self?.isIndexing = false
            self?.status = "Backend stopped (\(code))"
            if code != 0 { self?.logEngineStop(code) }
        }
        backend.onEvent = { [weak self] event, payload in
            guard let self else { return }
            if event == "libraryChanged" { self.receiveLibraryChange() }
            if event == "batchChanged" { self.receiveBatchChange(payload) }
            if event == "modelDownloadProgress" { self.receiveModelProgress(payload) }
            if event == "indexProgress" { self.receiveIndexProgress(payload) }
            if event == "logAdded", let entry = LogEntry(payload) { self.receive(entry) }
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
        backend.launch(
            executable: URL(fileURLWithPath: python), arguments: ["-m", "clipvault"],
            environment: backendEnvironment
        ) { [weak self] error in
            if let error { self?.status = error.localizedDescription } else { self?.greetEngine() }
        }
    }

    private func greetEngine() {
        backend.send(method: "handshake", params: ["protocolVersion": BackendClient.protocolVersion]) { [weak self] result in
            switch result {
            case .success:
                self?.status = "Ready"
                self?.loadSettings()
                self?.refresh()
                self?.refreshModelStatus()
                self?.refreshModelRuntimeStatus()
            case let .failure(error): self?.status = error.localizedDescription
            }
        }
    }

    /// Assigning redraws every view that reads the property, even with the same value.
    private func update<Value: Equatable>(_ property: ReferenceWritableKeyPath<AppModel, Value>, to value: Value) {
        if self[keyPath: property] != value { self[keyPath: property] = value }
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

    private func refreshJobs(done: @escaping () -> Void = {}) {
        backend.send(method: "listJobs", decode: { value in
            (value as? [[String: Any]])?.compactMap { JobRecord($0) }
        }) { [weak self] result in
            if case let .success(jobs) = result { self?.update(\.jobs, to: jobs) }
            done()
        }
    }

    /// New files can arrive one after another while a folder is being copied.
    private func receiveLibraryChange() {
        jobRefreshes?.request()
        libraryRefreshes?.request()
        switch selectedDestination {
        case .search, .logs: refreshClipsForSelection()
        default: break
        }
    }

    /// One finished clip can add a row, a folder count and a total.
    private func refreshAfterClip(done: @escaping () -> Void) {
        refreshLibraryStats()
        switch selectedDestination {
        case .library, .folder:
            refreshFolders()
            refreshClipsForSelection(done: done)
        default: refreshFolders(done: done)
        }
    }

    func refreshClipsForSelection() { refreshClipsForSelection(done: {}) }

    private func refreshClipsForSelection(done: @escaping () -> Void) {
        libraryRequest += 1
        let request = libraryRequest
        let params: [String: Any]
        switch selectedDestination {
        // The engine returns 100 clips unless a limit is given.
        case let .folder(folderID): params = ["folderId": folderID, "limit": 100_000]
        case .library: params = ["limit": 100_000]
        case .search:
            if searched { search() }
            done()
            return
        case .jobs: refreshJobs(done: done); return
        case .settings: done(); return
        case .logs: loadLogs(); done(); return
        }
        backend.send(method: "listClips", params: params, decode: { value in
            (value as? [[String: Any]])?.compactMap { ClipRecord($0) }
        }) { [weak self] result in
            defer { done() }
            guard let self, self.libraryRequest == request, case let .success(clips) = result else { return }
            self.update(\.clips, to: clips)
        }
    }

    func refreshFolders() { refreshFolders(done: {}) }

    private func refreshFolders(done: @escaping () -> Void) {
        backend.send(method: "listFolders") { [weak self] result in
            if case let .success(values as [[String: Any]]) = result {
                self?.update(\.folders, to: values.compactMap(FolderRecord.init))
            }
            done()
        }
    }

    func refreshLibraryStats() {
        backend.send(method: "getLibraryStats") { [weak self] result in
            guard let self, case let .success(value as [String: Any]) = result else { return }
            self.update(\.indexedClipCount, to: (value["clipCount"] as? NSNumber)?.intValue ?? 0)
            self.update(\.lastScanAt, to: value["lastScanAt"] as? String ?? "")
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
        update(\.isIndexing, to: true)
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
        jobRefreshes?.request()
        if state == "complete" { libraryRefreshes?.request() }
        update(\.indexProgress, to: nil)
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
            let jobs = (result?["jobs"] as? [[String: Any]] ?? []).compactMap(JobRecord.init)
            let failed = jobs.filter { $0.group == .attention && $0.state != "cancelled" }.count
            if let error = result?["error"] as? [String: Any] {
                status = error["message"] as? String ?? "Indexing stopped with an error"
            } else if failed > 0 {
                // The raw error is in Activity and Logs, next to what to do about it.
                status = failed == 1 ? "1 clip needs attention" : "\(failed) clips need attention"
            } else if result?["cancelled"] as? Bool == true {
                status = "Indexing stopped after the last completed segment"
            } else {
                status = "Indexing finished"
            }
            batchNotice = notice(status == "Indexing finished" ? "" : status)
            batchNeedsAttention = failed > 0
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
        let applications = panel.urls
        gameApplications = applications
        Task {
            // A game can be installed on an external drive.
            let identifiers = await DriveAccess.read { applications.compactMap { Bundle(url: $0)?.bundleIdentifier } }
            gameMonitor.configure(bundleIDs: identifiers)
            backend.send(method: "updateSettings", params: ["gameBundleIDs": identifiers]) { _ in }
        }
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
                    return .success(DriveAccess.file(path))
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

    func createFolder(named name: String, icon: String = "folder", color: String = "") {
        backend.send(method: "createFolder", params: ["name": name, "icon": icon, "color": color]) { [weak self] result in
            switch result {
            case let .success(value as [String: Any]):
                guard let folder = FolderRecord(value) else { return }
                self?.folderNotice = ""
                self?.folders.append(folder)
                self?.selectedDestination = .folder(folder.id)
                self?.refreshClipsForSelection()
            case let .failure(error): self?.reportFolderError(error)
            default: break
            }
        }
    }

    func update(_ folder: FolderRecord, name: String? = nil, icon: String, color: String) {
        var params: [String: Any] = ["folderId": folder.id, "icon": icon, "color": color]
        if let name, name != folder.name { params["name"] = name }
        backend.send(method: "updateFolder", params: params) { [weak self] result in
            switch result {
            case let .success(value as [String: Any]):
                guard let updated = FolderRecord(value) else { return }
                self?.folderNotice = ""
                self?.folders = self?.folders.map { $0.id == updated.id ? updated : $0 } ?? []
            case let .failure(error): self?.reportFolderError(error)
            default: break
            }
        }
    }

    /// The sidebar shows this next to the folders, where the mistake was made.
    private func reportFolderError(_ error: Error) {
        createdFolders = []
        folderNotice = plainMessage(error)
        status = folderNotice
    }

    private func plainMessage(_ error: Error) -> String {
        if case let BackendClientError.backend(_, message) = error { return message.prefix(1).uppercased() + message.dropFirst() }
        return error.localizedDescription
    }

    func generateFolders() {
        guard !isGeneratingFolders else { return }
        isGeneratingFolders = true
        backend.send(method: "generateFolders") { [weak self] result in
            guard let self else { return }
            self.isGeneratingFolders = false
            switch result {
            case let .success(value as [String: Any]):
                self.createdFolders = (value["created"] as? [[String: Any]] ?? []).compactMap(FolderRecord.init)
                self.folders = (value["folders"] as? [[String: Any]] ?? []).compactMap(FolderRecord.init)
                let count = self.createdFolders.count
                let hasAny = self.folders.contains { $0.kind == "auto" }
                self.folderNotice = count > 0 ? "Added \(count) \(count == 1 ? "folder" : "folders")."
                    : hasAny ? "Your folders are up to date." : "Index a few more clips first."
            case let .failure(error): self.reportFolderError(error)
            default: break
            }
        }
    }

    func undoGeneratedFolders() {
        let ids = createdFolders.map(\.id)
        createdFolders = []
        backend.send(method: "removeAutoFolders", params: ["folderIds": ids]) { [weak self] result in
            guard let self else { return }
            if case let .failure(error) = result { self.reportFolderError(error); return }
            self.folderNotice = ""
            if case let .folder(id) = self.selectedDestination, ids.contains(id) { self.selectedDestination = .library }
            self.refreshFolders()
        }
    }

    /// The star answers the click at once and goes back only if saving failed.
    func toggleFavorite(_ clip: ClipRecord) {
        let on = !clip.favorite
        mark(clip.id, favorite: on)
        backend.send(method: "setFavorite", params: ["clipId": clip.id, "favorite": on]) { [weak self] result in
            guard let self else { return }
            if case let .failure(error) = result {
                self.mark(clip.id, favorite: !on)
                self.status = self.plainMessage(error)
                return
            }
            self.refreshFolders()
            if case let .folder(id) = self.selectedDestination, self.folders.first(where: { $0.id == id })?.isFavorites == true {
                self.refreshClipsForSelection()
            }
        }
    }

    private func mark(_ id: Int, favorite: Bool) {
        if let index = clips.firstIndex(where: { $0.id == id }) { clips[index].favorite = favorite }
        if let index = searchResults.firstIndex(where: { $0.id == id }) { searchResults[index].favorite = favorite }
        if selectedClip?.id == id { selectedClip?.favorite = favorite }
    }

    func loadActivity(for job: JobRecord, receive: @escaping (JobActivity) -> Void) {
        backend.send(method: "getJobActivity", params: ["jobId": job.id]) { result in
            if case let .success(value as [String: Any]) = result { receive(JobActivity(value)) }
        }
    }

    private static let logPage = 300

    func loadLogs(older: Bool = false) {
        newProblems = 0
        var params: [String: Any] = ["limit": Self.logPage]
        if older, let last = logs.last { params["before"] = last.id }
        backend.send(method: "listLogs", params: params) { [weak self] result in
            guard let self, case let .success(value as [String: Any]) = result else { return }
            let page = (value["entries"] as? [[String: Any]] ?? []).compactMap(LogEntry.init)
            self.moreLogs = page.count == Self.logPage
            let known = Set(self.logs.map(\.id))
            self.logs = older ? self.logs + page.filter { !known.contains($0.id) } : self.logs.filter { $0.id < 0 } + page
            self.logCounts = (value["counts"] as? [String: Any] ?? [:]).compactMapValues { ($0 as? NSNumber)?.intValue }
        }
    }

    func clearLogs() {
        backend.send(method: "clearLogs") { [weak self] result in
            if case let .failure(error) = result { self?.status = error.localizedDescription; return }
            self?.logs = []
            self?.logCounts = [:]
            self?.moreLogs = false
            self?.newProblems = 0
        }
    }

    private func receive(_ entry: LogEntry) {
        // A repeat raises the count of the row that is already there.
        let repeated = logs.contains { $0.id == entry.id }
        logs.removeAll { $0.id == entry.id }
        logs.insert(entry, at: 0)
        if !repeated && entry.count == 1 { logCounts[entry.level, default: 0] += 1 }
        if entry.level != "info" && selectedDestination != .logs && entry.count == 1 { newProblems += 1 }
    }

    /// The engine cannot log its own crash, so the app keeps what it last said.
    private func logEngineStop(_ code: Int32) {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        guard let entry = LogEntry([
            "id": -1, "at": ISO8601DateFormatter().string(from: Date()), "level": "error", "source": "engine",
            "message": "The indexing engine stopped. Quit and reopen Clipvault to start it again. Finished work is saved.",
            "detail": "Exit code \(code)\n" + String(backend.latestDiagnostic.suffix(2_000)).replacingOccurrences(of: home, with: "~"),
        ]) else { return }
        receive(entry)
    }

    func perform(_ action: EngineAction, clipID: Int?) {
        switch action {
        case .retryClip:
            guard let job = jobs.first(where: { $0.clipID == clipID }) else { status = "That clip is no longer in the library"; return }
            retry(job)
        case .openClip: if let clipID { open(clipID: clipID) }
        case .downloadModels: selectedDestination = .settings; downloadModels()
        case .chooseFolder: chooseClipsFolder()
        case .rescan: scanAndIndex()
        case .unloadModels: unloadModels()
        case .installTesseract, .installFFmpeg:
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(action.command ?? "", forType: .string)
            batchNotice = "Copied “\(action.command ?? "")”. Paste it into Terminal, then scan again."
        }
    }

    private func fetchClip(_ id: Int, then use: @escaping (ClipRecord) -> Void) {
        backend.send(method: "getClip", params: ["clipId": id]) { [weak self] result in
            switch result {
            case let .success(value as [String: Any]): if let clip = ClipRecord(value) { use(clip) }
            case let .failure(error): self?.status = error.localizedDescription
            default: break
            }
        }
    }

    func open(clipID: Int) { fetchClip(clipID) { [weak self] in self?.open($0) } }

    func reveal(clipID: Int) {
        fetchClip(clipID) { [weak self] in self?.reveal(path: $0.filepath) }
    }

    func reveal(path: String) {
        guard !path.isEmpty else { return }
        Task {
            guard await DriveAccess.exists(path) else {
                batchNotice = "Source unavailable. Reconnect the drive to see this file."
                return
            }
            NSWorkspace.shared.activateFileViewerSelecting([DriveAccess.file(path)])
        }
    }

    func delete(_ folder: FolderRecord) {
        backend.send(method: "deleteFolder", params: ["folderId": folder.id]) { [weak self] result in
            if case let .failure(error) = result { self?.status = error.localizedDescription; return }
            self?.folders.removeAll { $0.id == folder.id }
            self?.createdFolders.removeAll { $0.id == folder.id }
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

    /// Opens the clip once its file is found. A sleeping drive takes seconds to answer,
    /// so the page opens after a moment anyway and closes again if the file is gone.
    func open(_ clip: ClipRecord) {
        openRequest += 1
        let request = openRequest
        let page = selectedDestination
        let patience = Task {
            try? await Task.sleep(for: .milliseconds(150))
            if !Task.isCancelled { show(clip, for: request, from: page) }
        }
        Task {
            let found = await DriveAccess.exists(clip.filepath)
            patience.cancel()
            guard openRequest == request else { return }
            if found { return show(clip, for: request, from: page) }
            if shownRequest == request && selectedClip?.id == clip.id { selectedClip = nil }
            batchNotice = "Source unavailable. Reconnect the drive to play this clip."
        }
    }

    /// Once per request, and not after the person went somewhere else meanwhile.
    private func show(_ clip: ClipRecord, for request: Int, from page: SidebarDestination) {
        guard openRequest == request, shownRequest != request, selectedDestination == page else { return }
        shownRequest = request
        show(clip)
    }

    private func show(_ clip: ClipRecord) {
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
        let sourceExtension = (clip.filepath as NSString).pathExtension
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

    private static let relativeDate: RelativeDateTimeFormatter = {
        let relative = RelativeDateTimeFormatter()
        relative.unitsStyle = .abbreviated
        return relative
    }()

    static func scanLabel(_ lastScanAt: String) -> String {
        guard !lastScanAt.isEmpty else { return "Not scanned yet" }
        guard let date = engineDate(lastScanAt) else { return "Last scan recorded" }
        if abs(date.timeIntervalSinceNow) < 60 { return "Scanned just now" }
        return "Scanned \(relativeDate.localizedString(for: date, relativeTo: Date()))"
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
        backend.send(method: "searchWithStatus", params: ["query": searchText], decode: { value in
            (value as? [String: Any]).map { payload in
                (clips: (payload["clips"] as? [[String: Any]] ?? []).compactMap { ClipRecord($0) },
                 warning: payload["warning"] as? String ?? "")
            }
        }) { [weak self] result in
            guard let self, request == self.searchRequest else { return }
            self.searching = false
            self.searched = true
            switch result {
            case let .success(found):
                self.searchResults = found.clips
                self.searchNotice = found.warning
            case .failure(BackendClientError.malformedResponse): self.searchNotice = "Could not read search results."
            case let .failure(error): self.searchNotice = error.localizedDescription
            }
        }
    }

    func shutdown() { backend.shutdown() }
}
