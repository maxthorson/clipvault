import AppKit
import AVFoundation
import AVKit
import SwiftUI

struct ClipDetailView: View {
    @ObservedObject var model: AppModel
    let backTitle: String
    let close: () -> Void
    @Environment(\.vaultAccent) private var accent
    @State private var player = AVPlayer()
    @State private var mutedTracks: Set<Int> = []
    @State private var audioIDs: [CMPersistentTrackID] = []
    @State private var audioWarning = ""
    @State private var showingDetails = false
    @State private var currentTime = 0.0
    @State private var isPlaying = false
    @State private var isLoaded = false
    @State private var readingTranscript = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var timeObserver: Any?
    @State private var playerLoadTask: Task<Void, Never>?

    var body: some View {
        Group {
            if let clip = model.selectedClip {
                HStack(spacing: 0) {
                    playerColumn(clip)
                    Divider()
                    sideColumn(clip).frame(width: 320)
                }
                .onAppear { loadPlayer(for: clip) }
                .onChange(of: clip.filepath) { _, _ in loadPlayer(for: clip) }
            }
        }
        .background(VaultSurface.page)
        .onDisappear { stopObservingPlayer() }
    }

    private func playerColumn(_ clip: ClipRecord) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 8) {
                    Button(action: close) { Label(backTitle, systemImage: "chevron.left") }
                        .keyboardShortcut(.cancelAction)
                        .help("Back to \(backTitle) (Esc)")
                    Spacer()
                    Button { reveal(clip) } label: { Label("Show in Finder", systemImage: "folder") }
                    Button { model.export(clip) } label: { Label("Export", systemImage: "square.and.arrow.up") }
                        .keyboardShortcut("e", modifiers: .command)
                        .help("Export the original file (⌘E)")
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text(clip.displayTitle)
                        .font(.vaultHeading(.largeTitle))
                        .lineLimit(2)
                        .help(clip.filename)
                        .textSelection(.enabled)
                    Text(subtitle(clip)).font(.callout).foregroundStyle(.secondary)
                }

                NativePlayerView(player: player)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .background(.black)
                    .overlay {
                        if !isLoaded { ClipThumbnail(path: clip.thumbnailPath).allowsHitTesting(false) }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous))
                    .accessibilityLabel("Video player for \(clip.displayTitle)")

                timeline(clip)
                moments(clip)
                audioControls(clip)

                // Clips indexed by older versions only have a written description.
                if clip.hudAvailable == nil && !clip.summary.isEmpty {
                    Text(clip.summary).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
                }
            }
            .padding(28)
        }
    }

    private func subtitle(_ clip: ClipRecord) -> String {
        let date = clip.recordedDate?.formatted(date: .long, time: .shortened) ?? "Date unknown"
        return [clip.game, clip.mapLabel, date].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func timeline(_ clip: ClipRecord) -> some View {
        VStack(spacing: 8) {
            ScrubStrip(moments: clip.moments, duration: clip.duration, currentTime: currentTime, scrub: scrub)
                .frame(height: 52)
            HStack(spacing: 4) {
                Text(formatTime(currentTime)).frame(width: 64, alignment: .leading)
                Spacer()
                transport("backward.end.fill", "Previous moment", "⌘←", .leftArrow, .command) { jump(-1, in: clip) }
                    .disabled(clip.moments.isEmpty)
                transport(isPlaying ? "pause.fill" : "play.fill", isPlaying ? "Pause" : "Play", "Space", .space, []) {
                    isPlaying ? player.pause() : player.play()
                }
                transport("forward.end.fill", "Next moment", "⌘→", .rightArrow, .command) { jump(1, in: clip) }
                    .disabled(clip.moments.isEmpty)
                Spacer()
                Text(formatTime(clip.duration)).frame(width: 64, alignment: .trailing)
            }
            .font(.callout.monospacedDigit())
            .foregroundStyle(.secondary)
        }
    }

    private func transport(
        _ symbol: String, _ label: String, _ hint: String, _ key: KeyEquivalent,
        _ modifiers: EventModifiers, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.title3).frame(width: 40, height: 32).contentShape(Rectangle())
        }
        .buttonStyle(VaultCardButtonStyle())
        .foregroundStyle(.primary)
        .keyboardShortcut(key, modifiers: modifiers)
        .help("\(label) (\(hint))")
        .accessibilityLabel(label)
    }

    @ViewBuilder private func moments(_ clip: ClipRecord) -> some View {
        if clip.moments.isEmpty {
            Text(clip.hudAvailable == false ? "On-screen text couldn't be read. Check Tesseract, then import this clip again" :
                 clip.hudAvailable == nil ? "Import this clip again to find its moments" :
                 "No moments detected in this clip")
                .font(.callout)
                .foregroundStyle(.secondary)
        } else {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 172), spacing: 8)], spacing: 8) {
                ForEach(clip.moments) { moment in
                    MomentChip(moment: moment, active: currentTime >= moment.start && currentTime < moment.end) {
                        seek(max(0, moment.start - 1.5))
                    }
                }
            }
        }
    }

    private func sideColumn(_ clip: ClipRecord) -> some View {
        VStack(spacing: 0) {
            Picker("Clip information", selection: $showingDetails) {
                Text("Transcript").tag(false)
                Text("Details").tag(true)
            }
            .labelsHidden()
            .pickerStyle(.segmented)
            .padding(16)
            if showingDetails { detailsColumn(clip) } else { transcriptColumn(clip) }
        }
        .background(VaultSurface.raised)
    }

    private func jump(_ direction: Int, in clip: ClipRecord) {
        let starts = clip.moments.map { max(0, $0.start - 1.5) }.sorted()
        let target = direction > 0 ? starts.first { $0 > currentTime + 0.25 } : starts.last { $0 < currentTime - 1 }
        if let target { seek(target) } else if direction < 0 { seek(0) }
    }

    /// Move without changing whether the clip is playing.
    private func scrub(_ seconds: Double) {
        currentTime = seconds
        player.seek(to: CMTime(seconds: seconds, preferredTimescale: 600),
                    toleranceBefore: CMTime(value: 1, timescale: 20), toleranceAfter: CMTime(value: 1, timescale: 20))
    }

    private func detailsColumn(_ clip: ClipRecord) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 18) {
                HStack {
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
                                    Image(systemName: "play.fill").font(.caption2).foregroundStyle(accent)
                                    Text(mark.name)
                                    Spacer()
                                    Text(formatTime(mark.start)).monospacedDigit().foregroundStyle(.secondary)
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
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
            if model.selectedDestination == .search, let match = clip.matchingPassage(model.searchText) {
                Button { seek(match.start) } label: {
                    Label("Play matching phrase at " + formatTime(match.start), systemImage: "play.fill")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .padding(.horizontal, 16).padding(.bottom, 12)
            }

            ScrollViewReader { scroller in
            ScrollView {
                if !clip.transcriptSegments.isEmpty {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(Array(clip.transcriptSegments.enumerated()), id: \.element.id) { index, segment in
                            TranscriptRow(
                                segment: segment,
                                showsChannel: index == 0 || clip.transcriptSegments[index - 1].channel != segment.channel,
                                active: currentTime >= segment.start && currentTime < segment.end,
                                seek: { seek(segment.start) }
                            )
                            .id(segment.id)
                        }
                    }
                    .padding(.horizontal, 8).padding(.bottom, 16)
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
            // Follow playback, but never pull the page away from someone reading it.
            .onHover { readingTranscript = $0 }
            .onChange(of: clip.transcriptSegments.last { $0.start <= currentTime }?.id) { _, line in
                guard let line, !readingTranscript else { return }
                withAnimation(reduceMotion ? nil : .spring(duration: 0.35, bounce: 0)) {
                    scroller.scrollTo(line, anchor: .center)
                }
            }
            }
        }
    }

    private func audioControls(_ clip: ClipRecord) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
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
            } else if clip.hudAvailable != nil && (1...2).contains(audioIDs.count) {
                Text(audioIDs.count == 1 ? "This clip has one mixed audio track" : "This clip has \(audioIDs.count) audio tracks")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func loadPlayer(for clip: ClipRecord) {
        stopObservingPlayer()
        guard !clip.filepath.isEmpty else { return }

        let url = URL(fileURLWithPath: clip.filepath)
        isLoaded = false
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
            isLoaded = true
            if let start = clip.matchStart {
                seek(max(0, start - 1.5))
            }
            let interval = CMTime(seconds: 0.1, preferredTimescale: 600)
            timeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { time in
                currentTime = time.seconds.isFinite ? time.seconds : 0
                isPlaying = player.timeControlStatus != .paused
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

/// The clip's moment strip as its timeline. Press or drag anywhere to move.
private struct ScrubStrip: View {
    let moments: [ClipMoment]
    let duration: Double
    let currentTime: Double
    let scrub: (Double) -> Void

    var body: some View {
        GeometryReader { proxy in
            let progress = duration > 0 ? min(max(currentTime / duration, 0), 1) : 0
            MomentStrip(moments: moments, duration: duration, barWidth: 4, gap: 4)
                .overlay(alignment: .leading) {
                    Capsule().fill(VaultSurface.ink).frame(width: 2)
                        .offset(x: progress * (proxy.size.width - 2))
                }
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0).onChanged { drag in
                    guard duration > 0, proxy.size.width > 0 else { return }
                    scrub(min(max(drag.location.x / proxy.size.width, 0), 1) * duration)
                })
        }
        .accessibilityElement()
        .accessibilityLabel("Timeline")
        .accessibilityValue("\(formatTime(currentTime)) of \(formatTime(duration))")
        .accessibilityAdjustableAction { direction in
            scrub(min(max(currentTime + (direction == .increment ? 5 : -5), 0), duration))
        }
    }
}

private struct MomentChip: View {
    let moment: ClipMoment
    let active: Bool
    let play: () -> Void
    @Environment(\.vaultAccent) private var accent
    @State private var hovering = false

    private var mine: Bool { moment.scope == "player" }
    private var color: Color {
        mine ? (moment.kind == "death" ? VaultSurface.death : accent) : .primary.opacity(0.55)
    }

    var body: some View {
        Button(action: play) {
            HStack(spacing: 10) {
                Capsule().fill(color).frame(width: 4, height: 20)
                Text(moment.title).fontWeight(.medium).lineLimit(1)
                Spacer(minLength: 4)
                Text(formatTime(moment.start)).monospacedDigit().foregroundStyle(.secondary)
            }
            .font(.callout)
            .padding(.horizontal, 12)
            .frame(height: 36)
            .background(Color.primary.opacity(active ? 0.14 : hovering ? 0.09 : 0.045),
                        in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 10))
        }
        .buttonStyle(VaultCardButtonStyle())
        .onHover { hovering = $0 }
        .help(moment.scope.isEmpty ? moment.title : mine ? "Your moment" : "Match event")
        .accessibilityLabel("\(moment.title) at \(formatTime(moment.start))" + (moment.scope.isEmpty ? "" : mine ? ", you" : ", match"))
    }
}

private struct TranscriptRow: View {
    let segment: TranscriptSegment
    let showsChannel: Bool
    let active: Bool
    let seek: () -> Void
    @Environment(\.vaultAccent) private var accent

    var body: some View {
        Button(action: seek) {
            HStack(alignment: .top, spacing: 11) {
                Text(formatTime(segment.start))
                    .font(.caption.monospacedDigit().weight(.medium))
                    .foregroundStyle(active ? .primary : .secondary)
                    .frame(width: 38, alignment: .leading)
                    .padding(.top, 2)
                VStack(alignment: .leading, spacing: 3) {
                    if showsChannel && !segment.channel.isEmpty {
                        Text(segment.channel).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    }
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
