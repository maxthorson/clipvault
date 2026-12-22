import AppKit
import Testing
@testable import ClipVaultApp

private func moment(_ kind: String, _ scope: String = "player") throws -> ClipMoment {
    try #require(ClipMoment(["start": 1.0, "end": 2.0, "title": kind, "kind": kind, "scope": scope]))
}

@Test func eventsAreColoredByWhatHappenedAndToWhom() throws {
    #expect(try EventStyle(moment("kill")) == .kill)
    #expect(try EventStyle(moment("kill", "match")) == .other)
    #expect(try EventStyle(moment("death")) == .death)
    #expect(try EventStyle(moment("clutch")) == .highlight)
    #expect(try EventStyle(moment("victory", "match")) == .win)
    #expect(try EventStyle(moment("defeat", "match")) == .loss)
    #expect(try EventStyle(moment("spike planted", "match")) == .objective)
    #expect(try EventStyle(moment("near miss")) == .driving)
    #expect(try EventStyle(moment("quick match", "match")) == .other)
    #expect(try EventStyle.used(in: [moment("defeat"), moment("buy phase", "match"), moment("kill"), moment("kill")]) == [.kill, .loss])
}

@Test func everyFolderIconExistsOnThisMac() {
    for icon in FolderLook.icons {
        #expect(NSImage(systemSymbolName: icon, accessibilityDescription: nil) != nil, "\(icon)")
    }
    #expect(FolderLook.symbol("not.a.symbol") == "folder")
}

@Test func foldersFromAnOlderEngineAreOrdinaryFolders() throws {
    let folder = try #require(FolderRecord(["id": 3, "name": "Best", "clip_count": 2]))
    #expect(folder.acceptsClips && folder.group == "mine" && folder.icon == "folder")
    let auto = try #require(FolderRecord(["id": 4, "name": "Wins", "kind": "auto", "group": "moments", "icon": "trophy", "color": "amber"]))
    #expect(!auto.acceptsClips && !auto.isFavorites)
}

@Test func jobsSayWhatHappenedInPlainWords() throws {
    let done = try #require(JobRecord(["id": 1, "clip_id": 9, "filename": "a.mp4", "state": "complete", "seconds": 72.4, "moment_count": 1]))
    #expect(done.summary == "Finished in 1m 12s · 1 moment")
    #expect(done.title == "a.mp4" && done.group == .done && !done.canRetry)
    let failed = try #require(JobRecord(["id": 2, "state": "failed_retryable",
                                         "help": ["text": "Reconnect the drive, then try again.", "action": "retryClip"]]))
    #expect(failed.canRetry && failed.action == .retryClip && failed.help.hasPrefix("Reconnect"))
    let old = try #require(JobRecord(["id": 3, "state": "complete"]))
    #expect(old.summary == "Finished · no moments")
}

@Test func engineDatesParseWithAndWithoutFractions() {
    #expect(engineDate("2026-12-22T09:30:00Z") != nil)
    #expect(engineDate("2026-12-22T09:30:00.123Z") != nil)
    #expect(engineDate("2026-12-22T09:30:00+00:00") != nil)
    #expect(engineDate("") == nil && engineDate(nil) == nil)
}

@Test func logEntriesCopyAsPlainText() throws {
    let entry = try #require(LogEntry(["id": 5, "level": "warning", "source": "models", "message": "Slow answer.",
                                       "detail": "12 s\n300 tokens", "count": 3, "action": "somethingNew"]))
    #expect(entry.action == nil)
    #expect(entry.copyText.hasSuffix("[warning] Models: Slow answer. (×3)\n    12 s\n    300 tokens"))
    #expect(LogEntry(["id": 6, "message": ""]) == nil)
}

@Test func twoKillsAtOneTimeStayTwoMoments() throws {
    let kill: [String: Any] = ["type": "kill", "kind": "kill", "title": "Kill", "scope": "player", "start": 34.0, "end": 36.0]
    let win: [String: Any] = ["type": "victory", "kind": "victory", "title": "Match victory", "result": "match",
                              "level": "match", "scope": "match", "start": 40.0, "end": 42.0]
    let clip = try #require(ClipRecord(["id": 1, "filename": "a.mp4", "events": [kill, kill, win]]))
    #expect(Set(clip.moments.map(\.id)).count == 3 && clip.playerKills == 2)
    #expect(clip.momentSummary == "Kill ×2, Match victory")
    #expect(clip.moments.last.map(EventStyle.init) == .win)
}
