import AVFoundation
import Testing
@testable import ClipVaultApp

/// These run against a real movie and the real player, because the bugs they
/// guard against came from timing.
@MainActor @Suite(.serialized) struct PlaybackTests {
    private static let length = 4.0
    private static let movie = Task { try await makeMovie() }

    /// Four seconds of H.264 with key frames two seconds apart, like a game clip.
    private static func makeMovie() async throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("playback-\(UUID().uuidString).mp4")
        let writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        let input = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: 320, AVVideoHeightKey: 180,
            AVVideoCompressionPropertiesKey: [AVVideoMaxKeyFrameIntervalKey: 60],
        ])
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: 320, kCVPixelBufferHeightKey as String: 180,
        ])
        writer.add(input)
        writer.startWriting()
        writer.startSession(atSourceTime: .zero)
        for frame in 0..<Int(length * 30) {
            while !input.isReadyForMoreMediaData { try await Task.sleep(for: .milliseconds(2)) }
            var buffer: CVPixelBuffer?
            CVPixelBufferPoolCreatePixelBuffer(nil, adaptor.pixelBufferPool!, &buffer)
            CVPixelBufferLockBaseAddress(buffer!, [])
            memset(CVPixelBufferGetBaseAddress(buffer!), Int32(frame * 2 % 255), CVPixelBufferGetDataSize(buffer!))
            CVPixelBufferUnlockBaseAddress(buffer!, [])
            adaptor.append(buffer!, withPresentationTime: CMTime(value: CMTimeValue(frame), timescale: 30))
        }
        input.markAsFinished()
        await writer.finishWriting()
        return url
    }

    private func open(start: Double = 0, playing: Bool = false, ready: Bool = true) async throws -> Playback {
        let playback = Playback()
        playback.volume = 0
        playback.prepare(length: Self.length, start: start, playing: playing)
        playback.load(AVPlayerItem(url: try await Self.movie.value))
        if ready { try await wait("ready") { playback.isReady } }
        return playback
    }

    private func wait(_ what: Comment, _ seconds: Double = 5, until done: () -> Bool) async throws {
        let limit = ContinuousClock.now + .seconds(seconds)
        while !done() {
            guard ContinuousClock.now < limit else { Issue.record("timed out: \(what)"); return }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private func position(_ playback: Playback) -> Double { playback.player.currentTime().seconds }

    @Test func playPressedBeforeTheClipOpensStillPlays() async throws {
        let playback = try await open(ready: false)
        playback.toggle()
        #expect(playback.isPlaying)
        try await wait("moving") { position(playback) > 0.2 }
        #expect(playback.isPlaying)
        playback.unload()
    }

    @Test func playAfterTheEndStartsAgain() async throws {
        let playback = try await open()
        playback.seek(to: Self.length - 0.3, thenPlay: true)
        try await wait("end") { !playback.isPlaying }
        #expect(playback.isAtEnd)
        for _ in 0..<2 {
            playback.toggle()
            #expect(playback.isPlaying && playback.time == 0)
            try await wait("restarted") { position(playback) > 0.15 && position(playback) < 2 }
            playback.seek(to: Self.length, thenPlay: false)
            playback.pause()
            try await wait("back at end") { position(playback) > Self.length - 0.2 }
        }
        playback.unload()
    }

    @Test func everyPressCountsEvenWhenTheyComeFast() async throws {
        let playback = try await open()
        for presses in [1, 2, 7, 40, 41] {
            let before = playback.isPlaying
            for _ in 0..<presses { playback.toggle() }
            #expect(playback.isPlaying == (presses.isMultiple(of: 2) ? before : !before))
            try await wait("player agrees") { (playback.player.rate != 0) == playback.isPlaying }
            try await Task.sleep(for: .milliseconds(120))
            #expect((playback.player.rate != 0) == playback.isPlaying, "presses \(presses) intent \(playback.isPlaying) rate \(playback.player.rate) status \(playback.player.timeControlStatus.rawValue) reason \(String(describing: playback.player.reasonForWaitingToPlay)) at \(position(playback)) time \(playback.time)")
            if playback.isAtEnd { playback.seek(to: 0) }
        }
        playback.unload()
    }

    @Test func draggingNeverJumpsBackAndLandsExactly() async throws {
        for playing in [false, true] {
            let playback = try await open(playing: playing)
            if playing { try await wait("moving") { position(playback) > 0.1 } }
            for step in 0...180 {
                let wanted = 0.5 + Double(step) / 180 * 2.2
                playback.scrub(to: wanted)
                #expect(playback.now == wanted && playback.time == wanted)
                try await Task.sleep(for: .milliseconds(4))
                // Player callbacks that arrived meanwhile must not move the playhead.
                #expect(playback.now == wanted && playback.time == wanted)
                #expect(playback.player.rate == 0)
            }
            playback.endScrub()
            #expect(playback.isPlaying == playing)
            if playing {
                try await wait("carries on") { position(playback) > 2.9 }
                #expect(playback.isPlaying)
            } else {
                try await wait("lands") { abs(position(playback) - 2.7) < 0.04 }
                #expect(playback.player.rate == 0)
            }
            playback.unload()
        }
    }

    @Test func theNewestOfManyJumpsWins() async throws {
        let playback = try await open()
        for index in 0..<60 { playback.seek(to: Double(index % 7) * 0.5) }
        playback.seek(to: 1.7)
        #expect(playback.now == 1.7)
        try await wait("lands") { abs(position(playback) - 1.7) < 0.04 }
        try await Task.sleep(for: .milliseconds(300))
        #expect(abs(position(playback) - 1.7) < 0.04 && abs(playback.time - 1.7) < 0.04)
        playback.unload()
    }

    @Test func jumpBeforeOpeningIsKept() async throws {
        let playback = try await open(start: 2, playing: true, ready: false)
        #expect(playback.time == 2)
        try await wait("starts there") { position(playback) > 2.1 }
        #expect(position(playback) < 3.5)
        playback.unload()
    }

    @Test func pausedClipStaysPausedAfterJumpsAndDrags() async throws {
        let playback = try await open()
        playback.skip(2)
        playback.scrub(to: 1)
        playback.endScrub()
        try await Task.sleep(for: .milliseconds(300))
        #expect(!playback.isPlaying && playback.player.rate == 0)
        playback.unload()
    }

    @Test func switchingClipsIgnoresTheOldOne() async throws {
        let playback = try await open(playing: true)
        playback.seek(to: 3)
        playback.prepare(length: Self.length, start: 1)
        playback.load(AVPlayerItem(url: try await Self.movie.value))
        try await wait("ready") { playback.isReady }
        try await wait("lands") { abs(position(playback) - 1) < 0.04 }
        #expect(!playback.isPlaying)
        playback.unload()
        #expect(playback.time == 0 && !playback.isReady)
    }

    @Test func brokenFileSaysSoAndPlayDoesNotPretend() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("broken-\(UUID().uuidString).mp4")
        try Data("not a movie".utf8).write(to: url)
        let playback = Playback()
        playback.prepare(length: 4, playing: true)
        playback.load(AVPlayerItem(url: url))
        try await wait("failure") { !playback.failure.isEmpty }
        playback.toggle()
        #expect(!playback.isPlaying)
    }

    @Test func outsidePauseIsNoticed() async throws {
        let playback = try await open(playing: true)
        try await wait("moving") { position(playback) > 0.1 }
        playback.player.pause()
        try await wait("noticed") { !playback.isPlaying }
        playback.unload()
    }

    @Test func neighborsSkipTheMomentYouAreOn() {
        let starts = [22.0, 1, 10]
        #expect(Playback.neighbor(of: 0, in: [0, 1.5, 10], forward: true) == 1.5)
        // Two kills half a second apart are one stop.
        #expect(Playback.neighbor(of: 40, in: [40, 40.5, 42.5], forward: true) == 42.5)
        #expect(Playback.neighbor(of: 10, in: starts, forward: true) == 22)
        #expect(Playback.neighbor(of: 30, in: starts, forward: true) == nil)
        #expect(Playback.neighbor(of: 10.5, in: starts, forward: false) == 1)
        #expect(Playback.neighbor(of: 14, in: starts, forward: false) == 10)
        #expect(Playback.neighbor(of: 0.5, in: starts, forward: false) == nil)
    }

    @Test func keysMapOnlyWithTheRightModifiers() {
        #expect(PlayerKeys.key(code: 49, modifiers: []) == .toggle)
        #expect(PlayerKeys.key(code: 49, modifiers: .command) == nil)
        // Arrow keys always carry the function and keypad flags.
        #expect(PlayerKeys.key(code: 124, modifiers: [.function, .numericPad]) == .forward)
        #expect(PlayerKeys.key(code: 123, modifiers: [.command, .function, .numericPad]) == .previous)
        #expect(PlayerKeys.key(code: 3, modifiers: .command) == nil)
    }
}
