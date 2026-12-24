import Foundation
import Testing
@testable import ClipVaultApp

/// The window stops answering when the main thread waits. These cover the parts that keep it free.
@Test func linesSurviveAnyChunking() {
    let text = "{\"a\":1}\n\n{\"b\":\"é\"}\nunfinished"
    for size in 1...12 {
        var buffer = LineBuffer()
        var lines: [String] = []
        var rest = Data(text.utf8)
        while !rest.isEmpty {
            lines += buffer.append(Data(rest.prefix(size))).map { String(decoding: $0, as: UTF8.self) }
            rest = Data(rest.dropFirst(size))
        }
        #expect(lines == ["{\"a\":1}", "{\"b\":\"é\"}"])
        #expect(buffer.append(Data(" line\n".utf8)) == [Data("unfinished line".utf8)])
    }
}

@Test func engineOutputKeepsOnlyItsEnd() {
    var tail = TextTail(limit: 100)
    for number in 0..<1_000 { tail.append(Data("line \(number)\n".utf8)) }
    #expect(tail.text.utf8.count == 100)
    #expect(tail.text.hasSuffix("line 999\n"))

    var short = TextTail(limit: 100)
    short.append(Data("ready".utf8))
    #expect(short.text == "ready")
}

@MainActor @Test func aBurstBecomesTwoRuns() async throws {
    var starts = 0
    let coalescer = Coalescer(every: .milliseconds(60)) { done in starts += 1; done() }
    for _ in 0..<50 { coalescer.request() }
    #expect(starts == 1)
    try await Task.sleep(for: .milliseconds(400))
    #expect(starts == 2)
    coalescer.request()
    #expect(starts == 3)
}

@MainActor @Test func aSlowRunIsNeverOverlappedAndTheLastRequestStillCounts() async throws {
    var starts = 0
    var finish: (() -> Void)?
    let coalescer = Coalescer(every: .milliseconds(10)) { done in starts += 1; finish = done }
    coalescer.request()
    coalescer.request()
    try await Task.sleep(for: .milliseconds(150))
    #expect(starts == 1)
    finish?()
    #expect(starts == 2)
    finish?()
    try await Task.sleep(for: .milliseconds(150))
    #expect(starts == 2)
}

private func clip(_ id: Int, game: String, at recorded: String, kills: Int = 0) throws -> ClipRecord {
    try #require(ClipRecord([
        "id": id, "filename": "\(id).mp4", "game": game, "recorded_at": recorded,
        "moments": (0..<kills).map { ["start": Double($0), "end": Double($0) + 1, "kind": "kill", "scope": "player", "title": "Kill"] },
    ]))
}

@Test func theLibraryPageIsSortedOncePerChange() throws {
    var clips = try (1...8).map { try clip($0, game: $0 < 6 ? "Valorant" : "Forza", at: "2026-0\($0)-01 20:00:00", kills: $0 == 3 ? 4 : 0) }
    let cache = LibraryDigestCache()
    let all = cache.digest(of: clips, revision: 1, game: nil)
    #expect(all.games.map(\.name) == ["Valorant", "Forza"])
    #expect(all.months.map(\.id).first == "2026-08")
    #expect(all.featured?.id == 3)
    // The same revision answers from memory, whatever is passed.
    #expect(cache.digest(of: [], revision: 1, game: nil).visibleClips.count == 8)
    #expect(cache.digest(of: clips, revision: 1, game: "Forza").visibleClips.map(\.id) == [6, 7, 8])
    clips[0].favorite = true
    #expect(cache.digest(of: clips, revision: 2, game: nil).visibleClips[0].favorite)
}

@MainActor @Test func everyChangeToTheClipsIsNoticed() throws {
    let model = AppModel()
    model.clips = [try clip(1, game: "Valorant", at: "")]
    let before = model.clipsRevision
    model.clips[0].favorite = true
    #expect(model.clipsRevision > before)
}

/// Stands in for the engine. It answers only what the test says.
@MainActor private func engine(_ script: String) async throws -> BackendClient {
    let client = BackendClient()
    let error: Error? = await withCheckedContinuation { answer in
        client.launch(executable: URL(fileURLWithPath: "/bin/sh"), arguments: ["-c", script], environment: [:]) {
            answer.resume(returning: $0)
        }
    }
    if let error { throw error }
    return client
}

private let mainQueue = DispatchSpecificKey<Bool>()

@MainActor @Test func repliesAreReadAwayFromTheMainThreadAndArriveInOrder() async throws {
    let client = try await engine("""
        read a; read b
        printf '{"protocolVersion":1,"id":2,"result":[1,2,3]}\\n{"protocolVersion":1,"id":1,"result":"late"}\\n'
        read c
        """)
    DispatchQueue.main.setSpecific(key: mainQueue, value: true)
    var order: [Int] = []
    var decodedOnMain = true
    await withCheckedContinuation { (answer: CheckedContinuation<Void, Never>) in
        client.send(method: "first") { result in
            if case let .success(text as String) = result, text == "late" { order.append(1) }
            answer.resume()
        }
        client.send(method: "second", decode: { value in
            decodedOnMain = DispatchQueue.getSpecific(key: mainQueue) == true
            return (value as? [Int])?.count
        }) { result in
            if case .success(3) = result, DispatchQueue.getSpecific(key: mainQueue) == true { order.append(2) }
        }
    }
    #expect(order == [2, 1])
    #expect(!decodedOnMain)
}

@MainActor @Test func aStoppedEngineAnswersEveryWaitingRequest() async throws {
    let client = try await engine("read a; echo 'out of memory' >&2; exit 3")
    let failed = await withCheckedContinuation { answer in
        client.send(method: "never answered") { result in
            if case .failure = result { answer.resume(returning: true) } else { answer.resume(returning: false) }
        }
    }
    #expect(failed)
}

@MainActor @Test func aMissingEngineReportsAnError() async {
    let client = BackendClient()
    let error: Error? = await withCheckedContinuation { answer in
        client.launch(executable: URL(fileURLWithPath: "/nowhere/python"), arguments: [], environment: [:]) {
            answer.resume(returning: $0)
        }
    }
    #expect(error != nil)
}

@Test func aFilePathIsNeverTakenForAFolder() async {
    #expect(!DriveAccess.file("/clips/one.mp4").hasDirectoryPath)
    #expect(await DriveAccess.exists("/nowhere/one.mp4") == false)
}
