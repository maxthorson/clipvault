import Testing
@testable import ClipVaultApp

@Test func protocolVersionIsOne() {
    #expect(BackendClient.protocolVersion == 1)
}

@Test func clipRecordFormatsDurationAndTags() throws {
    let clip = try #require(ClipRecord([
        "id": 7,
        "filename": "ranked-final.mp4",
        "game": "Valorant",
        "summary": "A late round hold.",
        "filepath": "/clips/ranked-final.mp4",
        "thumbnail_path": "/thumbs/7.jpg",
        "duration": 125.4,
        "tags": "clutch,  victory , tactical",
        "transcript": "Hold here. Push now.",
        "transcript_segments": [[
            "start": 1.25, "end": 2.5, "text": "Hold here.", "track": 0,
        ]],
        "moments": [[
            "start": 8.0, "end": 11.0, "title": "Final hold", "kind": "visual",
        ]],
        "updated_at": "2026-09-21 10:30:00",
    ]))

    #expect(clip.durationLabel == "2:05")
    #expect(clip.tags == ["clutch", "victory", "tactical"])
    #expect(clip.transcriptSegments.first?.text == "Hold here.")
    #expect(clip.moments.first?.title == "Final hold")
}

@Test func clipRecordUsesLightweightFallbacks() throws {
    let clip = try #require(ClipRecord(["id": 8]))

    #expect(clip.filename == "Untitled clip")
    #expect(clip.durationLabel == "—:—")
    #expect(clip.tags.isEmpty)
}

@Test func folderRecordReadsPortableProtocolShape() throws {
    let folder = try #require(FolderRecord([
        "id": 3,
        "name": "Highlights",
        "clip_count": 12,
    ]))

    #expect(folder.name == "Highlights")
    #expect(folder.clipCount == 12)
    #expect(SidebarDestination.folder(folder.id) == .folder(3))
}

@Test func modelStatusDistinguishesRequiredAndOptionalModels() throws {
    let vision = try #require(ModelStatusRecord([
        "key": "vision", "display_name": "Vision", "state": "ready",
    ]))
    let council = try #require(ModelStatusRecord([
        "key": "decision-primary", "display_name": "Council", "state": "missing",
    ]))

    #expect(vision.requiredForIndexing)
    #expect(!council.requiredForIndexing)
    #expect(vision.notice.isEmpty)
}

@Test func modelStatusExplainsAReplacedModel() throws {
    let vision = try #require(ModelStatusRecord([
        "key": "vision", "display_name": "New model", "state": "missing",
        "notice": "New model replaces Old model.",
    ]))

    #expect(vision.notice == "New model replaces Old model.")
}

@Test func matchingPassageNormalizesQuotesAndPunctuation() throws {
    let clip = try #require(ClipRecord([
        "id": 1, "matched_speech": true, "transcript_segments": [
            ["start": 4.25, "end": 6.0, "text": "Find my highlight, reel!", "track": 0]
        ]
    ]))
    #expect(clip.matchLabel == "Spoken phrase")
    #expect(clip.matchingPassage("“Highlight reel”")?.start == 4.25)
    #expect(clip.matchingPassage("light reel") == nil)
    #expect(clip.matchingPassage("") == nil)
}

@Test func highlightRecordKeepsAudioAndEventOffsets() throws {
    let clip = try #require(ClipRecord([
        "id": 10, "game": "Example", "map_name": "Snow", "map_source": "callouts",
        "recorded_at": "2026-10-21T22:11:59-04:00", "match_start": 29.5,
        "match_title": "Clutch", "audio_tracks": ["Game", "Chat", "Mic"],
        "transcript_segments": [["start": 1, "end": 2, "text": "Hello", "track": 2, "channel": "Mic"]]
    ]))
    #expect(clip.mapLabel == "Snow (inferred)")
    #expect(clip.matchLabel == "Clutch · 0:29")
    #expect(clip.audioTracks == ["Game", "Chat", "Mic"])
    #expect(clip.transcriptSegments.first?.channel == "Mic")
    #expect(clip.captureLabel == "2026-10-21  22:11:59")
}

@Test func contentTitlePreservesFilenameAndOmitsMissingMap() throws {
    let clip = try #require(ClipRecord([
        "id": 7, "filename": "capture.mp4", "game": "Forza Horizon 6",
        "title": "Timed run · 4:20 target", "audio_tracks": ["Game", "Chat", "Mic"],
    ]))
    #expect(clip.title == "Timed run · 4:20 target")
    #expect(clip.filename == "capture.mp4")
    #expect(clip.mapLabel.isEmpty)
    #expect(clip.audioTracks.count == 3)
    #expect(ClipRecord(["id": 3, "filename": "old.mp4"])?.title == "old.mp4")
}

@Test func detailsKeepZeroValuesAndLocationTimes() throws {
    let clip = try #require(ClipRecord([
        "id": 8, "areas": [["name": "A Belt", "start": 0.0], ["name": "A Nest", "start": 12.5]],
        "media": ["markers": [["name": "Clip saved", "start": 38.5]]],
        "detail_sections": [["title": "Video", "fields": [["label": "Drops", "value": "0"]]]],
    ]))
    #expect(clip.landmarks.first?.start == 0)
    #expect(clip.landmarks.last?.name == "A Nest")
    #expect(clip.recorderMarkers.first?.start == 38.5)
    #expect(clip.propertyGroups.first?.fields.first?.value == "0")
}

@Test func anEmptyTranscriptSaysWhy() throws {
    func title(_ status: String?) throws -> String {
        var value: [String: Any] = ["id": 1]
        value["transcript_status"] = status
        return try #require(ClipRecord(value)).missingTranscript.title
    }
    #expect(try title("pending") == "Not transcribed yet")
    #expect(try title("failed") == "Transcription failed")
    #expect(try title("no_audio") == "No sound")
    #expect(try title("no_speech") == "No speech detected")
    // An older engine does not say.
    #expect(try title(nil) == "No speech detected")
}
