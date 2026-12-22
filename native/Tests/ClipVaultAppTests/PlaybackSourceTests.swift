import AVFoundation
import Testing
@testable import ClipVaultApp

@MainActor @Test func pickerOffersEveryFormatTheEngineReads() {
    for name in ["mp4", "mov", "m4v", "mkv", "webm", "flv", "ts"] {
        #expect(PlaybackSource.fileTypes.contains { $0.tags[.filenameExtension]?.contains(name) == true }, "\(name)")
    }
}

@MainActor @Test func aMixIsMutedOnlyBesideItsSeparateTracks() {
    #expect(PlaybackSource.initiallyMuted(["Mix", "Game", "Mic"]) == [0])
    #expect(PlaybackSource.initiallyMuted(["Mix"]).isEmpty)
    #expect(PlaybackSource.initiallyMuted(["Game", "Mic", "Chat"]).isEmpty)
    #expect(PlaybackSource.initiallyMuted(["Track 1", "Track 2"]).isEmpty)
}

@MainActor @Test func playbackProblemsAreExplained() {
    #expect(PlaybackSource.message(for: PlaybackSource.Problem.unreadable("av01")).contains("M3"))
    #expect(PlaybackSource.message(for: BackendClientError.backend(code: "RuntimeError", message: "The disk is full"))
        .hasSuffix("The disk is full"))
}
