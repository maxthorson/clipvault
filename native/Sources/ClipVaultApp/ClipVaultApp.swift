import AppKit
import SwiftUI

@main
struct ClipVaultApplication: App {
    @StateObject private var model = AppModel()

    var body: some Scene {
        WindowGroup("ClipVault") {
            ContentView(model: model)
                .frame(minWidth: 980, minHeight: 640)
                .onAppear { model.start() }
        }
        .defaultSize(width: 1200, height: 760)

        MenuBarExtra("ClipVault", systemImage: model.isGameRunning ? "gamecontroller.fill" : "film.stack") {
            Text(model.status)
            Divider()
            Button("Refresh") { model.refresh() }
            Button("Quit ClipVault") {
                model.shutdown()
                NSApplication.shared.terminate(nil)
            }
        }
    }
}

struct ContentView: View {
    @ObservedObject var model: AppModel

    var body: some View {
        NavigationSplitView {
            List(SidebarPage.allCases, selection: $model.selectedPage) { page in
                Label(page.rawValue, systemImage: page.symbol).tag(page)
            }
            .navigationTitle("ClipVault")
            .safeAreaInset(edge: .bottom) {
                VStack(alignment: .leading, spacing: 6) {
                    Label(model.status, systemImage: model.isGameRunning ? "pause.circle" : "checkmark.circle")
                        .font(.caption).foregroundStyle(.secondary)
                    Button("Scan and index", action: model.scanAndIndex).buttonStyle(.borderedProminent)
                }.padding()
            }
        } detail: {
            switch model.selectedPage ?? .library {
            case .library: LibraryView(model: model)
            case .search: SearchView(model: model)
            case .jobs: JobsView(model: model)
            case .settings: SettingsView(model: model)
            }
        }
    }
}

struct LibraryView: View {
    @ObservedObject var model: AppModel
    let columns = [GridItem(.adaptive(minimum: 240), spacing: 16)]

    var body: some View {
        ScrollView {
            LazyVGrid(columns: columns, spacing: 16) {
                ForEach(model.clips) { clip in
                    VStack(alignment: .leading, spacing: 8) {
                        RoundedRectangle(cornerRadius: 8).fill(.quaternary).aspectRatio(16/9, contentMode: .fit)
                            .overlay(Image(systemName: "play.rectangle").font(.largeTitle).foregroundStyle(.secondary))
                        Text(clip.game).font(.caption).foregroundStyle(.tint)
                        Text(clip.filename).font(.headline).lineLimit(2)
                        Text(clip.summary).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                    }
                    .padding().background(.background.secondary).clipShape(RoundedRectangle(cornerRadius: 12))
                }
            }.padding()
        }.navigationTitle("Library")
    }
}

struct SearchView: View {
    @ObservedObject var model: AppModel
    var body: some View {
        VStack {
            HStack {
                TextField("Search clips", text: $model.searchText).textFieldStyle(.roundedBorder).onSubmit(model.search)
                Button("Search", action: model.search).buttonStyle(.borderedProminent)
            }.padding()
            LibraryView(model: model)
        }.navigationTitle("Search")
    }
}

struct JobsView: View {
    @ObservedObject var model: AppModel
    var body: some View {
        List(model.jobs) { job in
            VStack(alignment: .leading) {
                Text(job.filename)
                Text(job.state).font(.caption).foregroundStyle(.secondary)
                if !job.errorMessage.isEmpty { Text(job.errorMessage).font(.caption).foregroundStyle(.red) }
            }
        }.navigationTitle("Jobs")
    }
}

struct SettingsView: View {
    @ObservedObject var model: AppModel
    var body: some View {
        Form {
            LabeledContent("Clips folder", value: model.clipsFolder.isEmpty ? "Not selected" : model.clipsFolder)
            Button("Choose clips folder…", action: model.chooseClipsFolder)
            LabeledContent("Watched games", value: "\(model.gameApplications.count)")
            Button("Choose game applications…", action: model.chooseGameApplications)
            Section("Local models") {
                ForEach(model.modelStatuses) { item in
                    LabeledContent {
                        Text(item.state == "ready" ? "Ready" : "Missing")
                            .foregroundStyle(item.state == "ready" ? .green : .secondary)
                    } label: {
                        VStack(alignment: .leading) {
                            Text(item.displayName)
                            Text(item.repository).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
                Button(model.isDownloadingModels ? "Downloading…" : "Download missing models") {
                    model.downloadModels()
                }
                .disabled(
                    model.isDownloadingModels
                    || (!model.modelStatuses.isEmpty && model.modelStatuses.allSatisfy { $0.state == "ready" })
                )
                if !model.modelDownloadStatus.isEmpty {
                    Text(model.modelDownloadStatus).font(.caption).foregroundStyle(.secondary)
                }
            }
            DisclosureGroup("Diagnostics") {
                Text(model.diagnostic.isEmpty ? "No diagnostics" : model.diagnostic).textSelection(.enabled)
            }
        }.padding().navigationTitle("Settings")
    }
}
