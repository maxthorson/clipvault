import AppKit
import AVFoundation
import AVKit
import SwiftUI

struct ClipDetailView: View {
    @ObservedObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.vaultAccent) private var accent
    @State private var player = AVPlayer()
    @State private var mutedTracks: Set<Int> = []
    @State private var audioIDs: [CMPersistentTrackID] = []
    @State private var audioWarning = ""
    @State private var showingDetails = false
    @State private var currentTime = 0.0
    @State private var timeObserver: Any?
    @State private var playerLoadTask: Task<Void, Never>?

    var body: some View {
        Group {
            if let clip = model.selectedClip {
                VStack(spacing: 0) {
                    detailHeader(clip)
                    Divider()
                    HSplitView {
                        playerColumn(clip)
                            .frame(minWidth: 560)
                        VStack(spacing: 0) {
                            Picker("Clip information", selection: $showingDetails) {
                                Text("Transcript").tag(false)
                                Text("Details").tag(true)
                            }
                            .labelsHidden()
                            .pickerStyle(.segmented)
                            .padding(14)
                            Divider()
                            if showingDetails {
                                detailsColumn(clip)
                            } else {
                                transcriptColumn(clip)
                            }
                        }
                        .frame(minWidth: 300, idealWidth: 360, maxWidth: 430)
                    }
                }
                .onAppear { loadPlayer(for: clip) }
                .onChange(of: clip.filepath) { _, _ in loadPlayer(for: clip) }
            } else {
                ProgressView("Loading clip…")
            }
        }
        .frame(minWidth: 940, idealWidth: 1120, minHeight: 660, idealHeight: 760)
        .onDisappear { stopObservingPlayer() }
    }

    private func detailHeader(_ clip: ClipRecord) -> some View {
        HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 3) {
                Text(clip.title)
                    .help(clip.filename)
                    .font(.system(size: 18, weight: .semibold))
                    .lineLimit(1)
                    .truncationMode(.middle)
                HStack(spacing: 8) {
                    Text(clip.game)
                    Text("•")
                    if clip.hudAvailable != nil {
                        if !clip.mapName.isEmpty { Text(clip.mapLabel) }
                        Text(clip.captureLabel)
                    }
                    Text(clip.durationLabel)
                }
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
            }
            Spacer()
            Button {
                reveal(clip)
            } label: {
                Label("Show in Finder", systemImage: "folder")
            }
            Button {
                model.export(clip)
            } label: {
                Label("Export", systemImage: "square.and.arrow.up")
            }
            .buttonStyle(.borderedProminent)
            Button("Done") { dismiss() }
                .keyboardShortcut(.cancelAction)
        }
        .padding(.horizontal, 20)
        .frame(height: 70)
    }

    private func playerColumn(_ clip: ClipRecord) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                NativePlayerView(player: player)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .background(.black)
                    .clipShape(RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius))
                    .overlay {
                        RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius)
                            .stroke(VaultMetrics.hairline)
                    }
                    .accessibilityLabel("Video player for \(clip.title)")

                audioControls(clip)
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text("Moments").font(.headline)
                        Spacer()
                        Text("\(formatTime(currentTime)) / \(formatTime(clip.duration))")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    MomentTimeline(
                        duration: clip.duration,
                        currentTime: currentTime,
                        moments: clip.moments,
                        seek: seek
                    )

                    if clip.moments.isEmpty {
                        Text(clip.hudAvailable == false ? "HUD analysis unavailable. Check Tesseract and reindex." :
                             clip.hudAvailable == nil ? "Reimport this clip to detect events." :
                             "No supported event was detected in this clip.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .padding(.vertical, 6)
                    } else {
                        LazyVStack(spacing: 8) {
                            ForEach(clip.moments) { moment in
                                MomentRow(
                                    moment: moment,
                                    active: currentTime >= moment.start && currentTime < moment.end,
                                    seek: { seek(moment.start) }
                                )
                            }
                        }
                    }
                }

                if !clip.summary.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("About this clip").font(.headline)
                        Text(clip.summary)
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                    }
                }
            }
            .padding(20)
        }
    }

    private func detailsColumn(_ clip: ClipRecord) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 18) {
                HStack {
                    Text("Clip details").font(.title3.weight(.semibold))
                    Spacer()
                    Button {
                        let text = clip.propertyGroups.map { group in
                            ([group.title] + group.fields.map { "\($0.label)  \($0.value)" }).joined(separator: "\n")
                        }.joined(separator: "\n\n")
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(text, forType: .string)
                    } label: {
                        Label("Copy details", systemImage: "doc.on.doc")
                    }
                    .controlSize(.small)
                }

                if !clip.landmarks.isEmpty || !clip.recorderMarkers.isEmpty {
                    VStack(alignment: .leading, spacing: 7) {
                        Text("Jump to").font(.headline)
                        ForEach(clip.recorderMarkers + clip.landmarks, id: \.self) { mark in
                            Button { seek(mark.start) } label: {
                                HStack {
                                    Image(systemName: "play.fill").font(.caption2)
                                    Text(mark.name)
                                    Spacer()
                                    Text(formatTime(mark.start)).monospacedDigit()
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .foregroundStyle(accent)
                        }
                    }
                }

                ForEach(clip.propertyGroups, id: \.title) { group in
                    VStack(alignment: .leading, spacing: 10) {
                        Divider()
                        Text(group.title).font(.headline)
                        ForEach(group.fields, id: \.label) { field in
                            LabeledContent(field.label) {
                                Text(field.value)
                                    .multilineTextAlignment(.trailing)
                                    .fixedSize(horizontal: false, vertical: true)
                                    .textSelection(.enabled)
                            }
                            .font(.callout)
                        }
                    }
                }
            }
            .padding(16)
        }
    }

    private func transcriptColumn(_ clip: ClipRecord) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Transcript")
                    .font(.system(size: 19, weight: .semibold, design: .rounded))
                Spacer()
                if !clip.transcriptSegments.isEmpty {
                    Text("\(clip.transcriptSegments.count) " + (clip.transcriptSegments.count == 1 ? "passage" : "passages"))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
            }
            .padding(20)
            if model.selectedDestination == .search, let match = clip.matchingPassage(model.searchText) {
                Button { seek(match.start) } label: {
                    Label("Play matching phrase at " + formatTime(match.start), systemImage: "play.fill")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .padding(.horizontal, 16).padding(.bottom, 12)
            }
            Divider()

            ScrollView {
                if !clip.transcriptSegments.isEmpty {
                    LazyVStack(alignment: .leading, spacing: 5) {
                        ForEach(clip.transcriptSegments) { segment in
                            TranscriptRow(
                                segment: segment,
                                active: currentTime >= segment.start && currentTime < segment.end,
                                seek: { seek(segment.start) }
                            )
                        }
                    }
                    .padding(14)
                } else if !clip.transcript.isEmpty {
                    Text(clip.transcript)
                        .font(.body)
                        .lineSpacing(5)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(20)
                } else {
                    VStack(spacing: 10) {
                        Image(systemName: "captions.bubble")
                            .font(.system(size: 28, weight: .light))
                            .foregroundStyle(.secondary)
                        Text("No speech detected").font(.headline)
                        Text("No timed speech was found in the indexed audio.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 300)
                }
            }
        }
        .background(Color(nsColor: .controlBackgroundColor).opacity(0.42))
    }

    private func audioControls(_ clip: ClipRecord) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                Text("Audio").font(.headline)
                ForEach(audioIDs.indices, id: \.self) { index in
                    let label = clip.audioTracks.indices.contains(index) ? clip.audioTracks[index] : "Track \(index + 1)"
                    let muted = mutedTracks.contains(index)
                    Button {
                        if muted { mutedTracks.remove(index) } else { mutedTracks.insert(index) }
                        player.currentItem?.audioMix = LayeredAudioPlayerItem.mix(ids: audioIDs, muted: mutedTracks)
                    } label: {
                        Label(label, systemImage: muted ? "speaker.slash" : "speaker.wave.2.fill")
                    }
                    .tint(muted ? .secondary : accent)
                    .buttonStyle(.bordered)
                    .accessibilityValue(muted ? "Muted" : "Playing")
                    .help(muted ? "Unmute " + label : "Mute " + label)
                }
            }
            if !audioWarning.isEmpty {
                Text(audioWarning).font(.caption).foregroundStyle(.orange)
            } else if clip.hudAvailable != nil && audioIDs.count < 3 {
                Text("Source contains \(audioIDs.count) audio track(s). Separate game, chat and mic audio require three tracks.")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func loadPlayer(for clip: ClipRecord) {
        stopObservingPlayer()
        guard !clip.filepath.isEmpty else { return }

        let url = URL(fileURLWithPath: clip.filepath)
        mutedTracks = []
        audioIDs = []
        audioWarning = ""
        playerLoadTask = Task { @MainActor in
            let item: AVPlayerItem
            do {
                item = try await LayeredAudioPlayerItem.make(for: url)
                guard !Task.isCancelled else { return }
                audioIDs = item.audioMix?.inputParameters.map { $0.trackID } ?? []
                if !clip.audioTracks.isEmpty && audioIDs.count != clip.audioTracks.count {
                    audioWarning = "Playback track count differs from the recording. Recheck the source file."
                }
            } catch {
                guard !Task.isCancelled else { return }
                audioWarning = "Multitrack mix unavailable. Playing the default source audio."
                item = AVPlayerItem(url: url)
            }
            guard !Task.isCancelled else { return }

            player.replaceCurrentItem(with: item)
            if let start = clip.matchStart {
                seek(max(0, start - 1.5))
            }
            let interval = CMTime(seconds: 0.1, preferredTimescale: 600)
            timeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { time in
                currentTime = time.seconds.isFinite ? time.seconds : 0
            }
        }
    }

    private func stopObservingPlayer() {
        playerLoadTask?.cancel()
        playerLoadTask = nil
        player.pause()
        if let timeObserver {
            player.removeTimeObserver(timeObserver)
            self.timeObserver = nil
        }
    }

    private func seek(_ seconds: Double) {
        let time = CMTime(seconds: max(0, seconds), preferredTimescale: 600)
        player.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero)
        currentTime = max(0, seconds)
        player.play()
    }

    private func reveal(_ clip: ClipRecord) {
        guard !clip.filepath.isEmpty else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: clip.filepath)])
    }
}

enum LayeredAudioPlayerItem {
    enum BuildError: Error {
        case noPlayableTracks
    }

    /// Rebuilds the source as a composition so independent game, microphone,
    /// and voice-chat streams are rendered together instead of AVPlayer
    /// selecting only the container's default audio stream.
    @MainActor
    static func make(for url: URL) async throws -> AVPlayerItem {
        let asset = AVURLAsset(url: url)
        async let videoTracks = asset.loadTracks(withMediaType: .video)
        async let audioTracks = asset.loadTracks(withMediaType: .audio)
        let (sourceVideoTracks, sourceAudioTracks) = try await (videoTracks, audioTracks)

        let composition = AVMutableComposition()
        var compositionAudioTracks: [AVMutableCompositionTrack] = []

        if let sourceTrack = sourceVideoTracks.first {
            guard let destinationTrack = composition.addMutableTrack(
                withMediaType: .video,
                preferredTrackID: kCMPersistentTrackID_Invalid
            ) else { throw BuildError.noPlayableTracks }
            let timeRange = try await sourceTrack.load(.timeRange)
            try destinationTrack.insertTimeRange(timeRange, of: sourceTrack, at: timeRange.start)
            destinationTrack.preferredTransform = try await sourceTrack.load(.preferredTransform)
        }

        for sourceTrack in sourceAudioTracks {
            guard let destinationTrack = composition.addMutableTrack(
                withMediaType: .audio,
                preferredTrackID: kCMPersistentTrackID_Invalid
            ) else { throw BuildError.noPlayableTracks }
            let timeRange = try await sourceTrack.load(.timeRange)
            try destinationTrack.insertTimeRange(timeRange, of: sourceTrack, at: timeRange.start)
            compositionAudioTracks.append(destinationTrack)
        }

        guard !composition.tracks.isEmpty else { throw BuildError.noPlayableTracks }

        let item = AVPlayerItem(asset: composition)
        if !compositionAudioTracks.isEmpty {
            item.audioMix = mix(ids: compositionAudioTracks.map { $0.trackID }, muted: [])
        }
        return item
    }

    static func mix(ids: [CMPersistentTrackID], muted: Set<Int>) -> AVAudioMix {
        let mix = AVMutableAudioMix()
        mix.inputParameters = ids.enumerated().map { index, id in
            let parameters = AVMutableAudioMixInputParameters()
            parameters.trackID = id
            parameters.setVolume(muted.contains(index) ? 0 : 1, at: .zero)
            return parameters
        }
        return mix
    }
}

private struct NativePlayerView: NSViewRepresentable {
    let player: AVPlayer

    func makeNSView(context: Context) -> AVPlayerView {
        let view = AVPlayerView()
        view.player = player
        view.controlsStyle = .floating
        view.videoGravity = .resizeAspect
        view.showsFullScreenToggleButton = true
        return view
    }

    func updateNSView(_ view: AVPlayerView, context: Context) {
        if view.player !== player { view.player = player }
    }
}

private struct MomentTimeline: View {
    let duration: Double
    let currentTime: Double
    let moments: [ClipMoment]
    let seek: (Double) -> Void
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        GeometryReader { proxy in
            let width = proxy.size.width
            let progress = duration > 0 ? min(max(currentTime / duration, 0), 1) : 0
            ZStack(alignment: .leading) {
                Capsule().fill(Color.primary.opacity(0.09)).frame(height: 5)
                Capsule().fill(accent).frame(width: width * progress, height: 5)
                ForEach(moments) { moment in
                    let position = duration > 0 ? min(max(moment.start / duration, 0), 1) : 0
                    Button { seek(moment.start) } label: {
                        Circle()
                            .fill(accent)
                            .frame(width: 10, height: 10)
                            .overlay { Circle().stroke(Color(nsColor: .windowBackgroundColor), lineWidth: 2) }
                    }
                    .buttonStyle(.plain)
                    .position(x: width * position, y: proxy.size.height / 2)
                    .help("\(formatTime(moment.start)) — \(moment.title)")
                    .accessibilityLabel("Jump to \(moment.title) at \(formatTime(moment.start))")
                }
            }
        }
        .frame(height: 18)
    }
}

private struct MomentRow: View {
    let moment: ClipMoment
    let active: Bool
    let seek: () -> Void
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Button(action: seek) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(formatTime(moment.start))
                    .font(.caption.monospacedDigit().weight(.semibold))
                    .foregroundStyle(active ? accent : .secondary)
                    .frame(width: 44, alignment: .leading)
                Text(moment.title)
                    .font(.callout.weight(active ? .semibold : .regular))
                    .lineLimit(2)
                Spacer()
                if !moment.scope.isEmpty {
                    Text(moment.scope == "player" ? "You" : "Match")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                Image(systemName: "play.fill")
                    .font(.caption2)
                    .foregroundStyle(active ? accent : Color.secondary.opacity(0.55))
            }
            .padding(11)
            .background(active ? accent.opacity(0.11) : VaultMetrics.subtleFill)
            .clipShape(RoundedRectangle(cornerRadius: 9))
            .overlay { RoundedRectangle(cornerRadius: 9).stroke(active ? accent.opacity(0.4) : VaultMetrics.hairline) }
        }
        .buttonStyle(.plain)
    }
}

private struct TranscriptRow: View {
    let segment: TranscriptSegment
    let active: Bool
    let seek: () -> Void
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Button(action: seek) {
            HStack(alignment: .top, spacing: 11) {
                Text(formatTime(segment.start))
                    .font(.caption2.monospacedDigit().weight(.medium))
                    .foregroundStyle(active ? accent : .secondary)
                    .frame(width: 38, alignment: .leading)
                    .padding(.top, 2)
                VStack(alignment: .leading, spacing: 3) {
                    Text(segment.channel).font(.caption2.bold()).foregroundStyle(accent)
                    Text(segment.text)
                    .font(.callout)
                    .lineSpacing(3)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 9)
            .background(active ? accent.opacity(0.13) : Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .overlay(alignment: .leading) {
                if active {
                    Capsule().fill(accent).frame(width: 3).padding(.vertical, 7)
                }
            }
        }
        .buttonStyle(.plain)
        .accessibilityHint("Seeks video to this passage")
    }
}

private func formatTime(_ seconds: Double) -> String {
    guard seconds.isFinite, seconds >= 0 else { return "0:00" }
    let total = Int(seconds.rounded(.down))
    return String(format: "%d:%02d", total / 60, total % 60)
}
