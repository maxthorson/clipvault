import AppKit
import SwiftUI

@main
struct ClipvaultApplication: App {
    @StateObject private var model = AppModel()

    var body: some Scene {
        WindowGroup("Clipvault") {
            ContentView(model: model)
                .frame(minWidth: 980, minHeight: 640)
                .onAppear { model.start() }
        }
        .defaultSize(width: 1220, height: 780)
        .windowToolbarStyle(.unifiedCompact)

        MenuBarExtra("Clipvault", systemImage: model.isGameRunning ? "gamecontroller.fill" : "film.stack") {
            Label(model.status, systemImage: model.isGameRunning ? "pause.circle" : "checkmark.circle")
            Divider()
            Button("Refresh Library") { model.refresh() }
            Button("Scan Entire Library") { model.scanAndIndex() }
                .disabled(model.clipsFolder.isEmpty || model.isGameRunning)
            Button("Scan Selected Clips…") { model.chooseAndIndexClips() }
                .disabled(model.isGameRunning || model.isIndexing)
            if model.isIndexing {
                Button("Stop After Current Segment") { model.cancelIndexing() }
            }
            Divider()
            Button("Quit Clipvault") {
                model.shutdown()
                NSApplication.shared.terminate(nil)
            }
        }
    }
}

struct ContentView: View {
    @ObservedObject var model: AppModel
    @AppStorage("vaultAccent") private var accentName = VaultAccent.mint.rawValue

    private var accent: VaultAccent { VaultAccent(rawValue: accentName) ?? .mint }

    var body: some View {
        NavigationSplitView {
            VaultSidebar(model: model)
                .navigationSplitViewColumnWidth(min: 206, ideal: 220, max: 250)
        } detail: {
            Group {
                switch model.selectedDestination {
                case .library: LibraryView(model: model, title: "All clips", folderID: nil)
                case let .folder(folderID):
                    LibraryView(model: model, title: model.folderName(for: folderID), folderID: folderID)
                case .search: SearchView(model: model)
                case .jobs: JobsView(model: model)
                case .settings: SettingsView(model: model)
                }
            }
            .background(Color(nsColor: .windowBackgroundColor))
        }
        .environment(\.vaultAccent, accent.color)
        .tint(accent.color)
        .onChange(of: model.selectedDestination) { _, _ in
            model.refreshClipsForSelection()
        }
        .sheet(item: $model.selectedClip) { _ in
            ClipDetailView(model: model)
        }
    }
}

struct VaultSidebar: View {
    @ObservedObject var model: AppModel
    @State private var showingNewFolder = false
    @State private var folderToRename: FolderRecord?
    @State private var folderToDelete: FolderRecord?

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                VaultMark()
                VStack(alignment: .leading, spacing: 0) {
                    Text("Clipvault")
                        .font(.system(size: 15, weight: .bold, design: .rounded))
                        .tracking(0.2)
                    Text("LOCAL MEDIA INDEX")
                        .font(.system(size: 8, weight: .medium, design: .monospaced))
                        .tracking(0.8)
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }
            .padding(.horizontal, 16)
            .padding(.top, 18)
            .padding(.bottom, 20)

            List(selection: $model.selectedDestination) {
                Section {
                    SidebarRow(title: "All clips", symbol: "rectangle.stack")
                        .tag(SidebarDestination.library)
                    SidebarRow(title: "Search", symbol: "magnifyingglass")
                        .tag(SidebarDestination.search)
                    SidebarRow(title: "Activity", symbol: "list.bullet.clipboard")
                        .tag(SidebarDestination.jobs)
                }

                Section {
                    if model.folders.isEmpty {
                        Text("No folders yet")
                            .font(.caption)
                            .foregroundStyle(.tertiary)
                    } else {
                        ForEach(model.folders) { folder in
                            HStack {
                                Label(folder.name, systemImage: "folder")
                                Spacer()
                                Text("\(folder.clipCount)")
                                    .font(.caption.monospacedDigit())
                                    .foregroundStyle(.secondary)
                            }
                            .font(.system(size: 13, weight: .medium))
                            .padding(.vertical, 3)
                            .tag(SidebarDestination.folder(folder.id))
                            .contextMenu {
                                Button("Rename…") { folderToRename = folder }
                                Divider()
                                Button("Delete folder…", role: .destructive) {
                                    folderToDelete = folder
                                }
                            }
                        }
                    }
                } header: {
                    HStack {
                        Text("Folders")
                        Spacer()
                        Button { showingNewFolder = true } label: {
                            Image(systemName: "plus")
                        }
                        .buttonStyle(.plain)
                        .help("New folder")
                        .accessibilityLabel("New folder")
                    }
                }

                Section {
                    SidebarRow(title: "Settings", symbol: "gearshape")
                        .tag(SidebarDestination.settings)
                }
            }
            .listStyle(.sidebar)
            .scrollContentBackground(.hidden)

            VStack(alignment: .leading, spacing: 10) {
                if model.isIndexing {
                    if let progress = model.indexProgress {
                        ProgressView(value: progress)
                            .progressViewStyle(.linear)
                    } else {
                        ProgressView()
                            .progressViewStyle(.linear)
                    }
                    Text(model.indexingDetail.isEmpty ? "Updating the local index…" : model.indexingDetail)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .accessibilityLabel("Indexing status: \(model.indexingDetail)")
                    Button("Stop after current segment", action: model.cancelIndexing)
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                } else {
                    if !model.batchNotice.isEmpty {
                        Text(model.batchNotice).font(.caption).lineLimit(3).help(model.batchNotice)
                    }
                    Menu {
                        Button("Entire library", systemImage: "rectangle.stack.badge.play") {
                            model.scanAndIndex()
                        }
                        .disabled(model.clipsFolder.isEmpty)
                        .keyboardShortcut("r", modifiers: .command)
                        Button("Selected clips…", systemImage: "film.stack") {
                            model.chooseAndIndexClips()
                        }
                    } label: {
                        HStack {
                            Image(systemName: "arrow.triangle.2.circlepath")
                            Text("Scan")
                            Spacer()
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .menuStyle(.button)
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                    .disabled(model.isGameRunning)

                    HStack {
                        Text(model.lastScanLabel)
                        Spacer()
                        Text("\(model.indexedClipCount) \(model.indexedClipCount == 1 ? "clip" : "clips")")
                    }
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                }
            }
            .padding(14)
            .overlay(alignment: .top) { Divider() }
        }
        .sheet(isPresented: $showingNewFolder) {
            NewFolderSheet { name in model.createFolder(named: name) }
        }
        .sheet(item: $folderToRename) { folder in
            RenameFolderSheet(folder: folder) { name in model.rename(folder, to: name) }
        }
        .confirmationDialog(
            "Delete \(folderToDelete?.name ?? "folder")?",
            isPresented: Binding(
                get: { folderToDelete != nil },
                set: { if !$0 { folderToDelete = nil } }
            ),
            titleVisibility: .visible
        ) {
            if let folderToDelete {
                Button("Delete folder", role: .destructive) {
                    model.delete(folderToDelete)
                    self.folderToDelete = nil
                }
            }
            Button("Cancel", role: .cancel) { folderToDelete = nil }
        } message: {
            Text("Clips and source files will remain in your library.")
        }
    }
}

struct SidebarRow: View {
    let title: String
    let symbol: String

    var body: some View {
        Label(title, systemImage: symbol)
            .font(.system(size: 13, weight: .medium))
            .padding(.vertical, 4)
    }
}

struct NewFolderSheet: View {
    let create: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text("New folder").font(.title2.weight(.semibold))
            TextField("Folder name", text: $name)
                .textFieldStyle(.roundedBorder)
                .focused($focused)
                .onSubmit(submit)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Create", action: submit)
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(24)
        .frame(width: 360)
        .onAppear { focused = true }
    }

    private func submit() {
        let cleaned = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty else { return }
        create(cleaned)
        dismiss()
    }
}

struct RenameFolderSheet: View {
    let folder: FolderRecord
    let rename: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var name: String
    @FocusState private var focused: Bool

    init(folder: FolderRecord, rename: @escaping (String) -> Void) {
        self.folder = folder
        self.rename = rename
        _name = State(initialValue: folder.name)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text("Rename folder").font(.title2.weight(.semibold))
            TextField("Folder name", text: $name)
                .textFieldStyle(.roundedBorder)
                .focused($focused)
                .onSubmit(submit)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Save", action: submit)
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(24)
        .frame(width: 360)
        .onAppear { focused = true }
    }

    private func submit() {
        let cleaned = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty else { return }
        rename(cleaned)
        dismiss()
    }
}

struct LibraryView: View {
    @ObservedObject var model: AppModel
    let title: String
    let folderID: Int?
    @State private var selectedGame = "All clips"

    private let columns = [GridItem(.adaptive(minimum: 260, maximum: 360), spacing: 18)]
    private var games: [String] {
        ["All clips"] + Set(model.clips.map(\.game)).sorted()
    }
    private var visibleClips: [ClipRecord] {
        selectedGame == "All clips" ? model.clips : model.clips.filter { $0.game == selectedGame }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack(spacing: 16) {
                    VaultSectionHeader(
                        title: title,
                        detail: "\(model.clips.count) \(model.clips.count == 1 ? "clip" : "clips")"
                    )
                    if folderID == nil {
                        Button(action: model.chooseAndIndexClips) {
                            Label("Import clips", systemImage: "plus")
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.large)
                        .keyboardShortcut("o", modifiers: .command)
                        .disabled(model.isGameRunning || model.isIndexing)
                    }
                }

                if model.isIndexing { IndexBanner(model: model) }

                if !model.clips.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(games, id: \.self) { game in
                                FilterPill(title: game, selected: selectedGame == game) {
                                    withAnimation(.easeOut(duration: 0.16)) { selectedGame = game }
                                }
                            }
                        }
                    }
                }

                if visibleClips.isEmpty && !model.isIndexing {
                    LibraryEmptyState(
                        hasSourceFolder: !model.clipsFolder.isEmpty,
                        selectedFolderName: folderID == nil ? nil : title,
                        scan: model.scanAndIndex
                    )
                        .frame(maxWidth: .infinity, minHeight: 420)
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 18) {
                        ForEach(visibleClips) { clip in
                            ClipCard(
                                clip: clip,
                                folders: model.folders,
                                currentFolderID: folderID,
                                open: { model.open(clip) },
                                addToFolder: { model.assign(clip, to: $0) },
                                removeFromCurrentFolder: folderID.map { id in
                                    { model.remove(clip, fromFolderID: id) }
                                }
                            )
                        }
                    }
                }
            }
            .padding(28)
        }
        .navigationTitle(title)
        .toolbar {
            ToolbarItemGroup {
                Button(action: model.refresh) {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                Button { model.selectedDestination = .search } label: {
                    Label("Search", systemImage: "magnifyingglass")
                }
                .keyboardShortcut("f", modifiers: .command)
            }
        }
    }
}

struct ClipCard: View {
    let clip: ClipRecord
    let folders: [FolderRecord]
    let currentFolderID: Int?
    let open: () -> Void
    let addToFolder: (FolderRecord) -> Void
    let removeFromCurrentFolder: (() -> Void)?
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        ZStack(alignment: .topLeading) {
            Button(action: open) {
                VStack(alignment: .leading, spacing: 0) {
                    ClipThumbnail(path: clip.thumbnailPath)
                        .overlay(alignment: .bottomTrailing) {
                            Text(clip.durationLabel)
                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                .padding(.horizontal, 7)
                                .padding(.vertical, 4)
                                .background(.black.opacity(0.74), in: Capsule())
                                .foregroundStyle(.white)
                                .padding(10)
                        }

                    VStack(alignment: .leading, spacing: 9) {
                        HStack(spacing: 7) {
                            Rectangle().fill(accent).frame(width: 14, height: 2)
                            Text(clip.game.uppercased())
                                .font(.system(size: 9, weight: .bold, design: .rounded))
                                .tracking(0.9)
                                .foregroundStyle(accent)
                            Spacer()
                            if !clip.matchLabel.isEmpty {
                                Text(clip.matchLabel).font(.caption2.weight(.medium)).foregroundStyle(.secondary)
                            }
                        }

                        Text(clip.title)
                            .help(clip.filename)
                            .font(.system(size: 15, weight: .semibold))
                            .lineLimit(2)
                            .truncationMode(.tail)

                        Text(clip.hudAvailable == nil ? clip.preview : clip.captureLabel)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                            .frame(minHeight: 18, alignment: .topLeading)

                        if clip.hudAvailable != nil || !clip.tags.isEmpty {
                            Text(clip.hudAvailable == nil ? clip.tags.prefix(3).joined(separator: "  ·  ") :
                                 (clip.notable.isEmpty ? "No verified moments" : clip.notable.prefix(3).joined(separator: "  ·  ")))
                                .font(.system(size: 10, design: .rounded))
                                .foregroundStyle(.tertiary)
                                .lineLimit(1)
                        }
                    }
                    .padding(14)
                }
                .contentShape(RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous))
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(clip.game), \(clip.mapLabel), \(clip.title), \(clip.matchLabel)")
            .accessibilityHint("Opens playback, moments, and transcript")

            Menu {
                if folders.isEmpty {
                    Button("Create a folder first") { }.disabled(true)
                } else {
                    ForEach(folders.filter { $0.id != currentFolderID }) { folder in
                        Button(folder.name) { addToFolder(folder) }
                    }
                }
                if let removeFromCurrentFolder {
                    Divider()
                    Button("Remove from this folder", role: .destructive) {
                        removeFromCurrentFolder()
                    }
                }
            } label: {
                Image(systemName: "folder.badge.plus")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 28, height: 28)
                    .background(.black.opacity(0.68), in: Circle())
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .padding(10)
            .accessibilityLabel("Organize \(clip.title) into a folder")
        }
        .background(Color(nsColor: .controlBackgroundColor).opacity(0.72))
        .clipShape(RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous)
                .stroke(VaultMetrics.hairline, lineWidth: 1)
        }
    }

}

struct ClipThumbnail: View {
    let path: String

    var body: some View {
        ZStack {
            Rectangle().fill(Color.primary.opacity(0.055))
            if !path.isEmpty, let image = NSImage(contentsOfFile: path) {
                Image(nsImage: image)
                    .resizable()
                    .scaledToFill()
            } else {
                VStack(spacing: 8) {
                    Image(systemName: "play.rectangle")
                        .font(.system(size: 26, weight: .light))
                    Text("PREVIEW")
                        .font(.system(size: 8, weight: .semibold, design: .monospaced))
                        .tracking(1.1)
                }
                .foregroundStyle(.tertiary)
            }
        }
        .aspectRatio(16 / 9, contentMode: .fit)
        .clipped()
    }
}

struct FilterPill: View {
    let title: String
    let selected: Bool
    let action: () -> Void
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.caption.weight(.medium))
                .padding(.horizontal, 12)
                .frame(height: 30)
                .background(selected ? accent.opacity(0.16) : VaultMetrics.subtleFill, in: Capsule())
                .overlay { Capsule().stroke(selected ? accent.opacity(0.5) : VaultMetrics.hairline) }
        }
        .buttonStyle(.plain)
    }
}

struct LibraryEmptyState: View {
    let hasSourceFolder: Bool
    let selectedFolderName: String?
    let scan: () -> Void
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        VStack(spacing: 14) {
            ZStack {
                RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .stroke(VaultMetrics.hairline)
                    .frame(width: 74, height: 54)
                Image(systemName: selectedFolderName == nil ? "film.stack" : "folder")
                    .font(.system(size: 23, weight: .light))
                    .foregroundStyle(accent)
            }
            Text(emptyTitle)
                .font(.title3.weight(.semibold))
            Text(emptyMessage)
                .font(.callout)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 390)
            if selectedFolderName == nil && hasSourceFolder {
                Button("Scan library", action: scan)
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
            }
        }
    }

    private var emptyTitle: String {
        if let selectedFolderName { return "\(selectedFolderName) is empty" }
        return hasSourceFolder ? "Your library is ready" : "Choose a clips folder"
    }

    private var emptyMessage: String {
        if selectedFolderName != nil {
            return "Use the folder button on any clip to add it here."
        }
        return hasSourceFolder
            ? "Scan the folder to build your private, searchable clip library."
            : "Add your capture folder in Settings, then Clipvault will index it locally."
    }
}

struct SearchView: View {
    @ObservedObject var model: AppModel
    @FocusState private var searchFocused: Bool
    private let columns = [GridItem(.adaptive(minimum: 260, maximum: 360), spacing: 18)]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                VaultSectionHeader(
                    title: "Search",
                    detail: !model.searched ? nil : "\(model.searchResults.count) \(model.searchResults.count == 1 ? "result" : "results")"
                )

                HStack(spacing: 10) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                    TextField("Try “my kills”, “Forza” or “first place”", text: $model.searchText)
                        .textFieldStyle(.plain)
                        .font(.title3)
                        .focused($searchFocused)
                        .onSubmit(model.search)
                    if !model.searchText.isEmpty {
                        Button {
                            model.searchText = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill").foregroundStyle(.tertiary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Clear search")
                    }
                    Button("Search", action: model.search)
                        .buttonStyle(.borderedProminent)
                        .disabled(model.searchText.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                .padding(.horizontal, 16)
                .frame(height: 56)
                .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 12))
                .overlay { RoundedRectangle(cornerRadius: 12).stroke(VaultMetrics.hairline) }

                if !model.searchNotice.isEmpty {
                    Text(model.searchNotice).font(.callout).foregroundStyle(.secondary)
                }
                if model.searching {
                    ProgressView("Searching your library…").frame(maxWidth: .infinity, minHeight: 220)
                } else if !model.searched {
                    VStack(spacing: 10) {
                        Image(systemName: "text.magnifyingglass")
                            .font(.system(size: 28, weight: .light))
                            .foregroundStyle(.secondary)
                        Text("Search by event, game, place, date or video format")
                            .font(.headline)
                        Text("Try “Split Mid Vent” or “Forza 1080p”. Use quotes for speech or try mic:\"let’s go\".")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 340)
                } else if model.searchResults.isEmpty {
                    VStack(spacing: 10) {
                        Image(systemName: "rectangle.on.rectangle.slash")
                            .font(.system(size: 28, weight: .light))
                            .foregroundStyle(.secondary)
                        Text("No matching clips").font(.headline)
                        Text("Try a broader phrase, game title, or visible detail.")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 340)
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 18) {
                        ForEach(model.searchResults) { clip in
                            ClipCard(
                                clip: clip,
                                folders: model.folders,
                                currentFolderID: nil,
                                open: { model.open(clip) },
                                addToFolder: { model.assign(clip, to: $0) },
                                removeFromCurrentFolder: nil
                            )
                        }
                    }
                }
            }
            .padding(28)
        }
        .navigationTitle("Search")
        .onAppear { searchFocused = true }
    }
}

struct IndexBanner: View {
    @ObservedObject var model: AppModel
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        VaultPanel {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Label(model.indexingDetail.isEmpty ? "Indexing…" : model.indexingDetail,
                          systemImage: "waveform").font(.headline)
                    Spacer()
                    if let job = model.jobs.first(where: { $0.processing }) {
                        Text(job.filename).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                ProgressView(value: model.indexProgress).progressViewStyle(.linear).tint(accent)
            }
            .padding(16)
        }
    }
}

struct JobsView: View {
    @ObservedObject var model: AppModel


    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                VaultSectionHeader(
                    title: "Activity",
                    detail: model.isIndexing ? "Indexing" : "\(model.jobs.filter { $0.state == "queued" }.count) queued"
                )

                if model.isIndexing { IndexBanner(model: model) }
                if model.jobs.isEmpty && !model.isIndexing {
                    VStack(spacing: 11) {
                        Image(systemName: "checkmark.circle")
                            .font(.system(size: 30, weight: .light))
                            .foregroundStyle(.secondary)
                        Text("Nothing in the queue").font(.headline)
                        Text("New clips and indexing progress will appear here.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 380)
                } else {
                    VaultPanel {
                        LazyVStack(spacing: 0) {
                            ForEach(Array(model.jobs.enumerated()), id: \.element.id) { index, job in
                                JobRow(job: job, retry: { model.retry(job) })
                                if index < model.jobs.count - 1 { Divider().padding(.leading, 50) }
                            }
                        }
                    }
                }
            }
            .padding(28)
        }
        .navigationTitle("Activity")
    }
}

struct JobRow: View {
    let job: JobRecord
    let retry: () -> Void
    @Environment(\.vaultAccent) private var accent

    private var symbol: String {
        switch job.state {
        case "complete": return "checkmark"
        case "failed_retryable", "failed_terminal": return "exclamationmark"
        case "cancelled": return "stop.fill"
        case "queued", "discovered", "waiting_for_stable_file": return "clock"
        default: return "waveform"
        }
    }

    var body: some View {
        HStack(spacing: 13) {
            Image(systemName: symbol)
                .font(.system(size: 12, weight: .bold))
                .foregroundStyle(job.errorMessage.isEmpty ? accent : Color.red)
                .frame(width: 28, height: 28)
                .background((job.errorMessage.isEmpty ? accent : Color.red).opacity(0.12), in: Circle())
            VStack(alignment: .leading, spacing: 3) {
                Text(job.filename).font(.callout.weight(.medium)).lineLimit(1)
                Text(job.errorMessage.isEmpty ? job.state.replacingOccurrences(of: "_", with: " ").capitalized : job.errorMessage)
                    .font(.caption)
                    .foregroundStyle(job.errorMessage.isEmpty ? Color.secondary : Color.red)
                    .lineLimit(2)
            }
            Spacer()
            if ["cancelled", "failed_retryable", "failed_terminal", "unavailable"].contains(job.state) {
                Button("Retry", action: retry)
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .accessibilityLabel("Retry \(job.filename)")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)
    }
}

struct SettingsView: View {
    @ObservedObject var model: AppModel
    @AppStorage("vaultAccent") private var accentName = VaultAccent.mint.rawValue

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                VaultSectionHeader(title: "Settings")

                if model.setupNeedsAttention {
                    SettingsSection(
                        title: "Finish setup",
                        subtitle: "Two local steps make Clipvault ready to index any supported folder."
                    ) {
                        Label(
                            model.clipsFolder.isEmpty
                                ? "Choose a clips folder"
                                : "Clips folder selected",
                            systemImage: model.clipsFolder.isEmpty
                                ? "1.circle" : "checkmark.circle.fill"
                        )
                        Label(
                            model.requiredModelsReady
                                ? "Required local models are ready"
                                : "Download the required local models",
                            systemImage: model.requiredModelsReady
                                ? "checkmark.circle.fill" : "2.circle"
                        )
                        .foregroundStyle(model.requiredModelsReady ? .primary : .secondary)
                        HStack {
                            Button("Choose folder…", action: model.chooseClipsFolder)
                            Button("Download required models", action: model.downloadModels)
                                .disabled(model.isDownloadingModels || model.requiredModelsReady)
                            Spacer()
                            Button("Index a test clip…", action: model.chooseAndIndexClips)
                                .disabled(!model.requiredModelsReady || model.isIndexing)
                        }
                    }
                }

                SettingsSection(title: "Appearance", subtitle: "One accent, applied throughout Clipvault.") {
                    HStack(spacing: 12) {
                        ForEach(VaultAccent.allCases) { option in
                            AccentSwatch(option: option, selected: accentName == option.rawValue) {
                                accentName = option.rawValue
                            }
                        }
                    }
                }

                SettingsSection(title: "Library", subtitle: "Your clips and generated index stay on this Mac.") {
                    SettingsValueRow(
                        label: "Clips folder",
                        value: model.clipsFolder.isEmpty ? "Not selected" : model.clipsFolder,
                        symbol: "folder"
                    )
                    Divider()
                    HStack {
                        Button("Choose folder…", action: model.chooseClipsFolder)
                        Spacer()
                        Button("Choose game apps…", action: model.chooseGameApplications)
                        Text("\(model.gameApplications.count) selected")
                            .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }

                SettingsSection(
                    title: "Local intelligence",
                    subtitle: "Core models are required; load them into memory when needed or unload them to free unified memory."
                ) {
                    VStack(spacing: 0) {
                        ForEach(Array(model.modelStatuses.enumerated()), id: \.element.id) { index, item in
                            ModelStatusRow(item: item)
                            if index < model.modelStatuses.count - 1 { Divider().padding(.leading, 38) }
                        }
                        if model.modelStatuses.isEmpty {
                            Text("Checking model status…")
                                .font(.callout).foregroundStyle(.secondary)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.vertical, 6)
                        }
                    }
                    HStack {
                        Button(model.isDownloadingModels ? "Downloading…" : "Download missing models") {
                            model.downloadModels()
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(
                            model.isDownloadingModels
                            || model.requiredModelsReady
                        )
                        if !model.modelDownloadStatus.isEmpty {
                            Text(model.modelDownloadStatus).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    Divider()
                    HStack(spacing: 10) {
                        Label(
                            model.modelsLoaded
                                ? "3 required models loaded"
                                : model.anyModelsLoaded
                                    ? "\(model.loadedModelCount) of 3 required models loaded"
                                    : "Models are not loaded",
                            systemImage: model.modelsLoaded ? "memorychip.fill" : "memorychip"
                        )
                        .font(.caption)
                        .foregroundStyle(model.modelsLoaded ? Color.primary : Color.secondary)
                        Spacer()
                        Button("Load models", action: model.loadModels)
                            .disabled(
                                model.isChangingModelRuntime
                                || model.isIndexing
                                || !model.requiredModelsReady
                                || model.modelsLoaded
                            )
                        Button("Unload models", action: model.unloadModels)
                            .disabled(
                                model.isChangingModelRuntime
                                || model.isIndexing
                                || !model.anyModelsLoaded
                            )
                    }
                    if !model.modelRuntimeMessage.isEmpty {
                        Text(model.modelRuntimeMessage)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }

                DisclosureGroup("Diagnostics") {
                    Text(model.diagnostic.isEmpty ? "No diagnostics" : model.diagnostic)
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .padding(.top, 8)
                }
                .padding(.horizontal, 4)
            }
            .frame(maxWidth: 780, alignment: .leading)
            .padding(28)
        }
        .navigationTitle("Settings")
        .onAppear(perform: model.refreshModelRuntimeStatus)
    }
}

struct SettingsSection<Content: View>: View {
    let title: String
    let subtitle: String
    let content: Content

    init(title: String, subtitle: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.subtitle = subtitle
        self.content = content()
    }

    var body: some View {
        VaultPanel {
            VStack(alignment: .leading, spacing: 15) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.headline)
                    Text(subtitle).font(.caption).foregroundStyle(.secondary)
                }
                content
            }
            .padding(18)
        }
    }
}

struct AccentSwatch: View {
    let option: VaultAccent
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 7) {
                Circle()
                    .fill(option.color)
                    .frame(width: 28, height: 28)
                    .overlay { Circle().stroke(.white.opacity(selected ? 0.9 : 0), lineWidth: 2).padding(3) }
                    .overlay { Circle().stroke(selected ? option.color : VaultMetrics.hairline, lineWidth: 2) }
                Text(option.name).font(.caption2).foregroundStyle(selected ? .primary : .secondary)
            }
            .frame(width: 54)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(option.name) accent")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

struct SettingsValueRow: View {
    let label: String
    let value: String
    let symbol: String

    var body: some View {
        HStack(spacing: 11) {
            Image(systemName: symbol).foregroundStyle(.secondary).frame(width: 18)
            Text(label).font(.callout.weight(.medium))
            Spacer()
            Text(value).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
        }
    }
}

struct ModelStatusRow: View {
    let item: ModelStatusRecord
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        HStack(spacing: 11) {
            Image(systemName: item.state == "ready" ? "checkmark.circle.fill" : "arrow.down.circle")
                .foregroundStyle(item.state == "ready" ? accent : Color.secondary)
                .frame(width: 26)
            VStack(alignment: .leading, spacing: 2) {
                Text(item.displayName).font(.callout.weight(.medium))
                Text(item.repository).font(.caption2.monospaced()).foregroundStyle(.secondary)
            }
            Spacer()
            Text(
                item.state == "ready"
                    ? "Ready"
                    : (item.requiredForIndexing ? "Required" : "Optional")
            )
                .font(.caption.weight(.medium))
                .foregroundStyle(item.state == "ready" ? accent : .secondary)
        }
        .padding(.vertical, 7)
    }
}
