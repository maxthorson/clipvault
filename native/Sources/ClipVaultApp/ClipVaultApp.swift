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

        MenuBarExtra {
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
        } label: {
            if model.isGameRunning {
                Image(systemName: "gamecontroller.fill").accessibilityLabel("Clipvault, game running")
            } else {
                Image(nsImage: VaultMark.menuBarImage).accessibilityLabel("Clipvault")
            }
        }
    }
}

struct ContentView: View {
    @ObservedObject var model: AppModel
    @AppStorage("vaultAccent") private var accentName = VaultAccent.mint.rawValue

    private var accent: VaultAccent { VaultAccent(rawValue: accentName) ?? .mint }
    private var pageTitle: String {
        switch model.selectedDestination {
        case .library: "All clips"
        case let .folder(folderID): model.folderName(for: folderID)
        case .search: "Search"
        case .jobs: "Activity"
        case .settings: "Settings"
        }
    }

    var body: some View {
        NavigationSplitView {
            VaultSidebar(model: model)
                .navigationSplitViewColumnWidth(min: 206, ideal: 220, max: 250)
                .background(VaultSurface.raised)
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
            .background(VaultSurface.page)
            // The page stays underneath so closing a clip returns to the same spot.
            .opacity(model.selectedClip == nil ? 1 : 0)
            .allowsHitTesting(model.selectedClip == nil)
            .accessibilityHidden(model.selectedClip != nil)
            .overlay {
                if model.selectedClip != nil {
                    ClipDetailView(model: model, backTitle: pageTitle) { model.selectedClip = nil }
                }
            }
        }
        .toolbarBackground(VaultSurface.page, for: .windowToolbar)
        .environment(\.vaultAccent, accent.color)
        .tint(accent.color)
        .onChange(of: model.selectedDestination) { _, _ in
            model.selectedClip = nil
            model.refreshClipsForSelection()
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
                VaultMark(working: model.isIndexing)
                Text("Clipvault")
                    .font(.vaultHeading(.title3))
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
    @State private var selectedGame: String?

    private let columns = [GridItem(.adaptive(minimum: 248), spacing: 20, alignment: .top)]
    /// Most recorded first, so the usual games never need scrolling.
    private var games: [(name: String, count: Int)] {
        Dictionary(grouping: model.clips, by: \.game)
            .map { (name: $0.key, count: $0.value.count) }
            .sorted { ($1.count, $0.name) < ($0.count, $1.name) }
    }
    private var visibleClips: [ClipRecord] {
        guard let selectedGame else { return model.clips }
        return model.clips.filter { $0.game == selectedGame }
    }
    /// The clip with the most of your own kills, when one stands out.
    private var featured: ClipRecord? {
        guard visibleClips.count > 6 else { return nil }
        let best = visibleClips.max { ($0.playerKills, $0.recordedAt) < ($1.playerKills, $1.recordedAt) }
        return best.flatMap { $0.playerKills > 1 ? $0 : nil }
    }
    private var months: [ClipMonth] { ClipMonth.group(visibleClips) }

    // No animation. Cross-fading a whole grid leaves ghosts of the old cards.
    private func select(_ game: String?) { selectedGame = game }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack(spacing: 16) {
                    VaultSectionHeader(
                        title: title,
                        detail: "\(visibleClips.count) \(visibleClips.count == 1 ? "clip" : "clips")"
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

                if games.count > 1 {
                    GameFilterBar(games: games, total: model.clips.count, selected: selectedGame, select: select)
                }

                if visibleClips.isEmpty && !model.isIndexing {
                    LibraryEmptyState(
                        hasSourceFolder: !model.clipsFolder.isEmpty,
                        selectedFolderName: folderID == nil ? nil : title,
                        scan: model.scanAndIndex
                    )
                        .frame(maxWidth: .infinity, minHeight: 420)
                } else {
                    if let featured {
                        FeaturedClip(clip: featured, heading: selectedGame.map { "Most kills in \($0)" } ?? "Most kills") {
                            model.open(featured)
                        }
                    }
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 28) {
                        ForEach(months) { month in
                            Section {
                                ForEach(month.clips) { clip in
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
                            } header: {
                                HStack(alignment: .firstTextBaseline, spacing: 8) {
                                    Text(month.title).font(.vaultHeading(.title2))
                                    Text("\(month.clips.count)")
                                        .font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                                    Spacer()
                                }
                                .accessibilityElement(children: .combine)
                                .accessibilityAddTraits(.isHeader)
                            }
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

struct ClipMonth: Identifiable {
    let id: String
    let title: String
    let clips: [ClipRecord]

    /// Newest month first. Clips without a capture time go last.
    static func group(_ clips: [ClipRecord]) -> [ClipMonth] {
        Dictionary(grouping: clips) { $0.recordedDate == nil ? "" : String($0.recordedAt.prefix(7)) }
            .sorted { $0.key > $1.key }
            .map { key, clips in
                let sorted = clips.sorted { ($0.recordedAt, $0.id) > ($1.recordedAt, $1.id) }
                let title = sorted.first?.recordedDate?.formatted(.dateTime.month(.wide).year())
                return ClipMonth(id: key, title: title ?? "Date unknown", clips: sorted)
            }
    }
}

struct GameFilterBar: View {
    let games: [(name: String, count: Int)]
    let total: Int
    let selected: String?
    let select: (String?) -> Void

    var body: some View {
        // Show as many whole games as fit. The rest stay one click away.
        ViewThatFits(in: .horizontal) {
            ForEach([8, 6, 5, 4, 3, 2, 1], id: \.self) { row($0) }
        }
    }

    private func row(_ limit: Int) -> some View {
        let shown = games.prefix(limit)
        let hidden = games.dropFirst(limit)
        let hiddenChoice = hidden.first { $0.name == selected }
        return HStack(spacing: 8) {
            FilterPill(title: "All", count: total, selected: selected == nil) { select(nil) }
            ForEach(shown, id: \.name) { game in
                FilterPill(title: game.name, count: game.count, selected: selected == game.name) {
                    select(game.name)
                }
            }
            if !hidden.isEmpty {
                Menu {
                    ForEach(hidden, id: \.name) { game in
                        Button("\(game.name) (\(game.count))") { select(game.name) }
                    }
                } label: {
                    FilterPillLabel(title: hiddenChoice?.name ?? "More games", count: hiddenChoice?.count,
                                    selected: hiddenChoice != nil, menu: true)
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                .fixedSize()
            }
        }
    }
}

struct FeaturedClip: View {
    let clip: ClipRecord
    let heading: String
    let open: () -> Void
    @Environment(\.vaultAccent) private var accent
    @ScaledMetric(relativeTo: .largeTitle) private var titleSize = 42

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 20) {
                HStack(alignment: .top, spacing: 24) {
                    ClipThumbnail(path: clip.thumbnailPath)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .frame(minWidth: 340, maxWidth: 520)
                    VStack(alignment: .leading, spacing: 6) {
                        Text(heading).font(.callout.weight(.medium)).foregroundStyle(.secondary)
                        Text(clip.displayTitle)
                            .font(.system(size: titleSize, weight: .bold).width(.expanded))
                            .lineLimit(3)
                            .minimumScaleFactor(0.7)
                            .fixedSize(horizontal: false, vertical: true)
                        Text(clip.cardSubtitle).font(.callout).foregroundStyle(.secondary)
                        Spacer(minLength: 12)
                        Label("Watch", systemImage: "play.fill")
                            .font(.headline)
                            .padding(.horizontal, 16)
                            .frame(height: 34)
                            .foregroundStyle(.black.opacity(0.85))
                            .background(accent, in: Capsule())
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                }
                .fixedSize(horizontal: false, vertical: true)

                VStack(spacing: 6) {
                    MomentStrip(moments: clip.moments, duration: clip.duration, barWidth: 5, gap: 5)
                        .frame(height: 44)
                    HStack {
                        Text("0:00")
                        Spacer()
                        Text(clip.momentSummary)
                        Spacer()
                        Text(clip.durationLabel)
                    }
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
                }
            }
            .padding(20)
            .background(VaultSurface.raised, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: 20, style: .continuous).stroke(VaultMetrics.hairline) }
            .contentShape(RoundedRectangle(cornerRadius: 20))
        }
        .buttonStyle(VaultCardButtonStyle())
        .accessibilityLabel("\(heading): \(clip.displayTitle), \(clip.cardSubtitle), \(clip.momentSummary)")
        .accessibilityHint("Opens playback, moments, and transcript")
    }
}

struct ClipCard: View {
    let clip: ClipRecord
    let folders: [FolderRecord]
    let currentFolderID: Int?
    let open: () -> Void
    let addToFolder: (FolderRecord) -> Void
    let removeFromCurrentFolder: (() -> Void)?
    @State private var hovering = false

    private var moments: String { clip.momentSummary }

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 10) {
                ClipThumbnail(path: clip.thumbnailPath)
                    .overlay(alignment: .bottomTrailing) {
                        Text(clip.durationLabel)
                            .font(.caption.weight(.medium).monospacedDigit())
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(.black.opacity(0.74), in: RoundedRectangle(cornerRadius: 5))
                            .foregroundStyle(.white)
                            .padding(8)
                    }
                    .clipShape(RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous))
                    .overlay {
                        RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous)
                            .stroke(hovering ? Color.primary.opacity(0.35) : VaultMetrics.hairline)
                    }

                MomentStrip(moments: clip.moments, duration: clip.duration)
                    .frame(height: 20)
                    .padding(.horizontal, 2)

                VStack(alignment: .leading, spacing: 3) {
                    Text(clip.displayTitle).font(.headline).lineLimit(1).help(clip.filename)
                    Text(clip.cardSubtitle)
                        .font(.callout).foregroundStyle(.secondary).lineLimit(1)
                    if !clip.matchLabel.isEmpty {
                        Label(clip.matchLabel, systemImage: "magnifyingglass")
                            .font(.callout).foregroundStyle(.secondary).lineLimit(1)
                    } else if !moments.isEmpty {
                        Text(moments).font(.callout).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                .padding(.horizontal, 2)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(VaultCardButtonStyle())
        .accessibilityLabel([clip.displayTitle, clip.cardSubtitle, moments, clip.matchLabel]
            .filter { !$0.isEmpty }.joined(separator: ", "))
        .accessibilityHint("Opens playback, moments, and transcript")
        .overlay(alignment: .topTrailing) {
            Menu { folderActions } label: {
                Image(systemName: "folder.badge.plus")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.white)
                    .frame(width: 30, height: 30)
                    .background(.black.opacity(0.74), in: Circle())
            }
            .menuStyle(.button)
            .buttonStyle(.plain)
            .menuIndicator(.hidden)
            .fixedSize()
            .padding(8)
            .opacity(hovering ? 1 : 0)
            .help("Add to folder")
            .accessibilityLabel("Organize \(clip.displayTitle) into a folder")
        }
        .contextMenu { folderActions }
        .onHover { hovering = $0 }
    }

    @ViewBuilder private var folderActions: some View {
        if folders.isEmpty {
            Button("Create a folder first") { }.disabled(true)
        } else {
            Section("Add to folder") {
                ForEach(folders.filter { $0.id != currentFolderID }) { folder in
                    Button(folder.name) { addToFolder(folder) }
                }
            }
        }
        if let removeFromCurrentFolder {
            Divider()
            Button("Remove from this folder", role: .destructive, action: removeFromCurrentFolder)
        }
    }
}

struct ClipThumbnail: View {
    let path: String

    var body: some View {
        // The frame sets the size and the image fills it. Letting the image
        // set the size makes cards wider than their column.
        Rectangle()
            .fill(Color.primary.opacity(0.055))
            .aspectRatio(16 / 9, contentMode: .fit)
            .overlay {
                if !path.isEmpty, let image = NSImage(contentsOfFile: path) {
                    Image(nsImage: image).resizable().scaledToFill()
                } else {
                    Image(systemName: "play.rectangle")
                        .font(.largeTitle.weight(.light))
                        .foregroundStyle(.tertiary)
                }
            }
            .clipped()
    }
}

struct FilterPillLabel: View {
    let title: String
    var count: Int?
    let selected: Bool
    var menu = false
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        HStack(spacing: 6) {
            Text(title).fontWeight(.medium)
            if let count {
                Text("\(count)").monospacedDigit().foregroundStyle(.secondary)
            }
            if menu { Image(systemName: "chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(.secondary) }
        }
        .font(.callout)
        .lineLimit(1)
        .fixedSize()
        .padding(.horizontal, 12)
        .frame(height: 28)
        .background(selected ? accent.opacity(0.22) : VaultMetrics.subtleFill, in: Capsule())
        .contentShape(Capsule())
    }
}

struct FilterPill: View {
    let title: String
    var count: Int?
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) { FilterPillLabel(title: title, count: count, selected: selected) }
            .buttonStyle(.plain)
            .accessibilityLabel(count.map { "\(title), \($0) clips" } ?? title)
            .accessibilityAddTraits(selected ? .isSelected : [])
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
    private let columns = [GridItem(.adaptive(minimum: 248), spacing: 20, alignment: .top)]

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
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 24) {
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
