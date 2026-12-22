import Testing
@testable import ClipVaultApp

private func card(_ title: String, game: String = "Valorant", map: String = "",
                  recorded: String = "2026-01-10T20:07:06-05:00") throws -> ClipRecord {
    try #require(ClipRecord(["id": 1, "filename": "clip.mp4", "game": game, "title": title,
                             "map_name": map, "recorded_at": recorded]))
}

@Test func captureTimeTitleKeepsTheTimeOfDay() throws {
    let clip = try card("Big Walk · 2026-01-10 20:07:06", game: "Big Walk")
    let time = try #require(clip.recordedDate).formatted(date: .omitted, time: .shortened)
    #expect(clip.displayTitle == "Big Walk at \(time)")
    #expect(!clip.cardSubtitle.contains("Big Walk"))
    #expect(clip.cardSubtitle.contains("2026"))
    #expect(try card("Gameplay · 2026-01-10 20:07:06", game: "Unknown").cardSubtitle.contains("Unknown") == false)
}

@Test func eventTitleIsShownUnchanged() throws {
    let title = "Died at B Main on Corrode, round lost"
    #expect(try card(title, map: "Corrode").displayTitle == title)
    #expect(try card("Timed run · 4:20 target", game: "Forza Horizon 6").displayTitle == "Timed run · 4:20 target")
}

@Test func subtitleAddsOnlyWhatTheTitleLeavesOut() throws {
    #expect(try card("Traded kills at A Site, round lost", map: "Icebox").cardSubtitle.hasPrefix("Valorant · Icebox · "))
    #expect(try card("Died on Icebox", map: "Icebox").cardSubtitle.hasPrefix("Valorant · Jan"))
    #expect(try card("Fortnite · Pillars", game: "Fortnite", map: "Pillars").cardSubtitle.hasPrefix("Jan"))
    #expect(try card("Died", recorded: "").cardSubtitle == "Valorant · Date unknown")
}
