import AppKit
import AVFoundation
import AVKit
import SwiftUI

struct ClipDetailView: View {
    let model: AppModel
    let backTitle: String
    let close: () -> Void
    @Environment(\.vaultAccent) private var accent
    @State private var playback = Playback()
    @State private var fullScreen = FullScreenPlayer()
    @AppStorage("playerVolume") private var volume = 1.0
    @State private var mutedTracks: Set<Int> = []
    @State private var audioIDs: [CMPersistentTrackID] = []
    @State private var audioWarning = ""
    @State private var showingDetails = false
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
        .background { PlayerKeys(fullScreen: fullScreen, press: press).accessibilityHidden(true) }
        .onChange(of: volume, initial: true) { _, volume in playback.volume = Float(volume) }
        .onDisappear {
            playerLoadTask?.cancel()
            fullScreen.close()
            playback.unload()
        }
    }

    private func playerColumn(_ clip: ClipRecord) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 8) {
                    Button(action: close) { Label(backTitle, systemImage: "chevron.left") }
                        .keyboardShortcut(.cancelAction)
                        .help("Back to \(backTitle) (Esc)")
                    Spacer()
                    Button { model.toggleFavorite(clip) } label: {
                        Label { Text(clip.favorite ? "Favorited" : "Favorite") } icon: {
                            Image(systemName: clip.favorite ? "star.fill" : "star")
                                .foregroundStyle(clip.favorite ? AnyShapeStyle(FavoriteButton.gold) : AnyShapeStyle(.primary))
                                .contentTransition(.symbolEffect(.replace))
                        }
                    }
                        .keyboardShortcut("d", modifiers: .command)
                        .help(clip.favorite ? "Remove from Favorites (⌘D)" : "Add to Favorites (⌘D)")
                    Button { model.reveal(path: clip.filepath) } label: { Label("Show in Finder", systemImage: "folder") }
                    Button { model.export(clip) } label: { Label("Export", systemImage: "square.and.arrow.up") }
                        .keyboardShortcut("e", modifiers: .command)
                        .help("Export the original file (⌘E)")
                }
                .buttonStyle(.vault())

                VStack(alignment: .leading, spacing: 4) {
                    Text(clip.displayTitle)
                        .font(.vaultHeading(.largeTitle))
                        .lineLimit(2)
                        .help(clip.filename)
                        .textSelection(.enabled)
                    Text(subtitle(clip)).font(.callout).foregroundStyle(.secondary)
                }

                PlayerSurface(player: playback.player)
                    .aspectRatio(16 / 9, contentMode: .fit)
                    .background(.black)
                    .overlay {
                        if !playback.isReady { ClipThumbnail(path: clip.thumbnailPath) }
                    }
                    .overlay {
                        if !playback.failure.isEmpty {
                            Label(playback.failure, systemImage: "exclamationmark.triangle")
                                .padding(16)
                                .background(VaultSurface.raised, in: RoundedRectangle(cornerRadius: 10))
                        }
                    }
                    .clipShape(RoundedRectangle(cornerRadius: VaultMetrics.cornerRadius, style: .continuous))
                    .contentShape(Rectangle())
                    .onTapGesture { playback.toggle() }
                    .accessibilityElement()
                    .accessibilityLabel("Video of \(clip.displayTitle)")

                PlayerControls(playback: playback, clip: clip, volume: $volume) { fullScreen.toggle(playback.player) }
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

    private func press(_ key: PlayerKeys.Key) {
        let starts = model.selectedClip.map(PlayerControls.starts) ?? []
        switch key {
        case .toggle: playback.toggle()
        case .back: playback.skip(-5)
        case .forward: playback.skip(5)
        case .previous: playback.seek(to: Playback.neighbor(of: playback.now, in: starts, forward: false) ?? 0, thenPlay: true)
        case .next:
            if let next = Playback.neighbor(of: playback.now, in: starts, forward: true) { playback.seek(to: next, thenPlay: true) }
        case .fullScreen: fullScreen.toggle(playback.player)
        }
    }

    @ViewBuilder private func moments(_ clip: ClipRecord) -> some View {
        if clip.moments.isEmpty {
            Text(clip.hudAvailable == false ? "On-screen text couldn't be read. Check Tesseract, then import this clip again" :
                 clip.hudAvailable == nil ? "Import this clip again to find its moments" :
                 "No moments detected in this clip")
                .font(.callout)
                .foregroundStyle(.secondary)
        } else {
            VStack(alignment: .leading, spacing: 12) {
                EventLegend(moments: clip.moments)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 172), spacing: 8)], spacing: 8) {
                    ForEach(clip.moments) { moment in
                        MomentChip(moment: moment, playback: playback)
                    }
                }
            }
        }
    }

    private func sideColumn(_ clip: ClipRecord) -> some View {
        VStack(spacing: 0) {
            VaultSegments(options: [(false, "Transcript"), (true, "Details")], selection: $showingDetails)
            .padding(16)
            if showingDetails { detailsColumn(clip) } else { transcriptColumn(clip) }
        }
        .background(VaultSurface.raised)
    }

    private func seek(_ seconds: Double) { playback.seek(to: seconds, thenPlay: true) }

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
                    .buttonStyle(.vault(.secondary, size: .small))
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
                }
                .buttonStyle(.vault(.primary, fills: true))
                .padding(.horizontal, 16).padding(.bottom, 12)
            }

            ScrollView {
                if clip.transcriptSegments.isEmpty && clip.transcript.isEmpty {
                    VStack(spacing: 10) {
                        Image(systemName: "captions.bubble")
                            .font(.largeTitle.weight(.light))
                            .foregroundStyle(.secondary)
                        Text("No speech detected").font(.headline)
                        Text("No timed speech was found in the indexed audio.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, minHeight: 300)
                } else if clip.transcriptSegments.isEmpty {
                    Text(clip.transcript)
                        .font(.body)
                        .lineSpacing(5)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(20)
                } else {
                    TranscriptList(segments: clip.transcriptSegments, playback: playback)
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
                        playback.player.currentItem?.audioMix = LayeredAudioPlayerItem.mix(ids: audioIDs, muted: mutedTracks)
                    } label: {
                        Label { Text(label).strikethrough(muted) } icon: {
                            Image(systemName: muted ? "speaker.slash.fill" : "speaker.wave.2.fill")
                                .foregroundStyle(muted ? AnyShapeStyle(.secondary) : AnyShapeStyle(accent))
                                .frame(width: 20)
                        }
                    }
                    .buttonStyle(.vault(.secondary, size: .small))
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
        playerLoadTask?.cancel()
        playback.prepare(length: clip.duration, start: clip.matchStart.map { max(0, $0 - 1.5) } ?? 0,
                         playing: clip.matchStart != nil)
        mutedTracks = []
        audioIDs = []
        audioWarning = ""
        guard !clip.filepath.isEmpty else { return }
        let url = DriveAccess.file(clip.filepath)
        playerLoadTask = Task { @MainActor in
            let item: AVPlayerItem
            do {
                item = try await PlaybackSource.item(for: clip, model: model)
                guard !Task.isCancelled else { return }
                mutedTracks = PlaybackSource.initiallyMuted(clip.audioTracks)
                audioIDs = item.audioMix?.inputParameters.map { $0.trackID } ?? []
                if !clip.audioTracks.isEmpty && audioIDs.count != clip.audioTracks.count {
                    audioWarning = "Playback track count differs from the recording. Recheck the source file."
                }
            } catch {
                guard !Task.isCancelled else { return }
                audioWarning = PlaybackSource.message(for: error)
                item = AVPlayerItem(url: url)
            }
            guard !Task.isCancelled else { return }
            playback.load(item)
        }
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
        let source = try await layers(of: url)
        let item = AVPlayerItem(asset: source.composition)
        if !source.audioIDs.isEmpty { item.audioMix = mix(ids: source.audioIDs, muted: []) }
        return item
    }

    private struct Layers: @unchecked Sendable {
        let composition: AVMutableComposition
        let audioIDs: [CMPersistentTrackID]
    }

    /// Away from the main actor. Inserting a track can read the file, which waits for the drive.
    private static func layers(of url: URL) async throws -> Layers {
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

        return Layers(composition: composition, audioIDs: compositionAudioTracks.map { $0.trackID })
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

/// The timeline and buttons under the video. Only this redraws as time passes.
private struct PlayerControls: View {
    let playback: Playback
    let clip: ClipRecord
    @Binding var volume: Double
    let showFullScreen: () -> Void

    static func starts(_ clip: ClipRecord) -> [Double] { clip.moments.map { max(0, $0.start - 1.5) } }
    private var length: Double { playback.duration > 0 ? playback.duration : clip.duration }

    var body: some View {
        let starts = Self.starts(clip)
        let next = Playback.neighbor(of: playback.time, in: starts, forward: true)
        VStack(spacing: 8) {
            ScrubStrip(moments: clip.moments, length: length, playback: playback).frame(height: 52)
            HStack(spacing: 0) {
                Text("\(formatTime(playback.time)) / \(formatTime(length))")
                    .font(.callout.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityHidden(true)

                HStack(spacing: 4) {
                    button("backward.end.fill", "Previous moment", "⌘←") {
                        playback.seek(to: Playback.neighbor(of: playback.now, in: starts, forward: false) ?? 0, thenPlay: true)
                    }
                    button(playback.isPlaying ? "pause.fill" : "play.fill", playback.isPlaying ? "Pause" : "Play", "Space",
                           action: playback.toggle)
                    button("forward.end.fill", "Next moment", "⌘→") {
                        if let next = Playback.neighbor(of: playback.now, in: starts, forward: true) {
                            playback.seek(to: next, thenPlay: true)
                        }
                    }
                    .disabled(next == nil)
                    .opacity(next == nil ? 0.35 : 1)
                }

                HStack(spacing: 6) {
                    Image(systemName: volume == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill")
                        .font(.callout).foregroundStyle(.secondary).accessibilityHidden(true)
                    Slider(value: $volume, in: 0...1).controlSize(.mini).frame(width: 84)
                        .accessibilityLabel("Volume").help("Volume")
                    button("arrow.up.left.and.arrow.down.right", "Full screen", "F", action: showFullScreen)
                }
                .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
    }

    private func button(_ symbol: String, _ label: String, _ hint: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.title3).frame(width: 44, height: 36).contentShape(Rectangle())
        }
        .buttonStyle(VaultCardButtonStyle())
        .foregroundStyle(.primary)
        .help("\(label) (\(hint))")
        .accessibilityLabel(label)
    }
}

/// The clip's moment strip as its timeline. Press or drag anywhere to move.
private struct ScrubStrip: View {
    let moments: [ClipMoment]
    let length: Double
    let playback: Playback

    var body: some View {
        GeometryReader { proxy in
            MomentStrip(moments: moments, duration: length, barWidth: 4, gap: 4)
                .overlay(alignment: .leading) {
                    // Follows the video frame by frame, and rests when it does.
                    TimelineView(.animation(paused: !playback.isPlaying || playback.isScrubbing)) { _ in
                        let progress = length > 0 ? min(max(playback.now / length, 0), 1) : 0
                        Capsule().fill(VaultSurface.ink).frame(width: 3)
                            .offset(x: progress * (proxy.size.width - 3))
                    }
                }
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0)
                    .onChanged { drag in
                        guard length > 0, proxy.size.width > 0 else { return }
                        playback.scrub(to: min(max(drag.location.x / proxy.size.width, 0), 1) * length)
                    }
                    .onEnded { _ in playback.endScrub() })
        }
        .accessibilityElement()
        .accessibilityLabel("Timeline")
        .accessibilityValue("\(formatTime(playback.time)) of \(formatTime(length))")
        .accessibilityAdjustableAction { direction in playback.skip(direction == .increment ? 5 : -5) }
    }
}

private struct TranscriptList: View {
    let segments: [TranscriptSegment]
    let playback: Playback
    @State private var reading = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ScrollViewReader { scroller in
            LazyVStack(alignment: .leading, spacing: 2) {
                ForEach(Array(segments.enumerated()), id: \.element.id) { index, segment in
                    TranscriptRow(
                        segment: segment,
                        showsChannel: index == 0 || segments[index - 1].channel != segment.channel,
                        active: playback.time >= segment.start && playback.time < segment.end,
                        seek: { playback.seek(to: segment.start, thenPlay: true) }
                    )
                    .id(segment.id)
                }
            }
            .padding(.horizontal, 8).padding(.bottom, 16)
            // Follow playback, but never pull the page away from someone reading it.
            .onHover { reading = $0 }
            .onChange(of: segments.last { $0.start <= playback.time }?.id) { _, line in
                guard let line, !reading else { return }
                withAnimation(reduceMotion ? nil : .spring(duration: 0.35, bounce: 0)) {
                    scroller.scrollTo(line, anchor: .center)
                }
            }
        }
    }
}

private struct MomentChip: View {
    let moment: ClipMoment
    let playback: Playback
    @State private var hovering = false

    private var mine: Bool { moment.scope == "player" }

    var body: some View {
        let active = playback.time >= moment.start && playback.time < moment.end
        Button { playback.seek(to: max(0, moment.start - 1.5), thenPlay: true) } label: {
            HStack(spacing: 10) {
                EventBar(style: EventStyle(moment)).frame(width: 4, height: 20)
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
