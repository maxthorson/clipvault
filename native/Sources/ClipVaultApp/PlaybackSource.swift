import AVFoundation
import UniformTypeIdentifiers
import VideoToolbox

/// Opens a clip from any recorder. macOS cannot open MKV, WebM, FLV or HEVC
/// tagged hev1, so the engine makes an MP4 copy of those without re-encoding.
/// The original file is never changed.
@MainActor
enum PlaybackSource {
    enum Problem: LocalizedError {
        case unreadable(String)

        var errorDescription: String? {
            switch self {
            case .unreadable("av01"):
                return "This Mac can't play AV1 video. It needs an M3 chip or newer. Search and export still work."
            case let .unreadable(codec):
                return "macOS can't play this clip's video (\(codec)). Search and export still work."
            }
        }
    }

    static let extensions = ["mp4", "mov", "m4v", "mkv", "webm", "flv", "ts"]

    /// One extension can name several types. TS is also TypeScript.
    static var fileTypes: [UTType] {
        extensions.flatMap { UTType.types(tag: $0, tagClass: .filenameExtension, conformingTo: nil) }
    }

    /// The VP9 decoder PlayStation clips need is off until an app asks for it.
    private nonisolated static let vp9: Void = VTRegisterSupplementalVideoDecoderIfAvailable(kCMVideoCodecType_VP9)

    /// Not on the main actor, because the first use loads the decoder.
    private nonisolated static func prepareDecoders() async { _ = vp9 }

    static func item(for clip: ClipRecord, model: AppModel) async throws -> AVPlayerItem {
        await prepareDecoders()
        let original = DriveAccess.file(clip.filepath)
        let opens = ["mp4", "mov", "m4v"].contains(original.pathExtension.lowercased())
        var problem = opens ? try await self.problem(with: original) : nil
        var url = original
        if !opens || problem != nil {
            url = try await model.playbackURL(for: clip)
            problem = try await self.problem(with: url)
        }
        if let problem { throw problem }
        let item = try await LayeredAudioPlayerItem.make(for: url)
        let muted = initiallyMuted(clip.audioTracks)
        if !muted.isEmpty, let mix = item.audioMix {
            item.audioMix = LayeredAudioPlayerItem.mix(ids: mix.inputParameters.map { $0.trackID }, muted: muted)
        }
        return item
    }

    /// A ready-made mix repeats the separate tracks, so playing both doubles the sound.
    static func initiallyMuted(_ tracks: [String]) -> Set<Int> {
        guard tracks.contains(where: ["Game", "Mic", "Chat", "Desktop"].contains) else { return [] }
        return Set(tracks.indices.filter { tracks[$0] == "Mix" })
    }

    static func message(for error: Error) -> String {
        switch error {
        case let error as Problem: return error.localizedDescription
        case let BackendClientError.backend(_, message): return "This clip couldn't be prepared for playback. \(message)"
        case is BackendClientError: return "This clip couldn't be prepared for playback."
        default: return "Multitrack mix unavailable. Playing the default source audio."
        }
    }

    nonisolated static func problem(with url: URL) async throws -> Problem? {
        guard let track = try await AVURLAsset(url: url).loadTracks(withMediaType: .video).first,
              try await !track.load(.isDecodable) else { return nil }
        let code = try await track.load(.formatDescriptions).first.map { CMFormatDescriptionGetMediaSubType($0) } ?? 0
        let name = String(bytes: [24, 16, 8, 0].map { UInt8(truncatingIfNeeded: code >> $0) }, encoding: .ascii)
        return .unreadable(name ?? "unknown format")
    }
}
