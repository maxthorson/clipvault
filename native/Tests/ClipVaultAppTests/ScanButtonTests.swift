import Testing
@testable import ClipVaultApp

@Test func scanFillsOnceAcrossEveryClip() {
    var scan = ScanProgress()
    scan.begin(total: 2)
    var seen = [scan.fraction]
    for job in [7, 9] {
        for (stage, segment) in [("probing", nil), ("analyzing_vision", nil), ("visionSegment", 0.5), ("visionSegment", 1),
                                 ("transcribing", nil), ("hud", nil), ("embedding", nil), ("complete", nil)] as [(String, Double?)] {
            scan.update(job: job, stage: stage, segment: segment)
            seen.append(scan.fraction)
        }
        #expect(scan.fraction == (job == 7 ? 0.5 : 1))
    }
    #expect(seen == seen.sorted())
}

@Test func scanCountsEachClipOnceAndSurvivesFailures() {
    var scan = ScanProgress()
    scan.update(job: 1, stage: "complete")
    #expect(scan.fraction == 0)
    scan.begin(total: 4)
    #expect(scan.clip == 1)
    for _ in 0..<3 { scan.update(job: 1, stage: "complete") }
    scan.update(job: 2, stage: "failed_retryable")
    #expect(scan.fraction == 0.5 && scan.clip == 3)
    scan.update(job: 3, stage: "visionSegment", segment: 9)
    #expect(scan.fraction < 0.75)
    scan.begin(total: 1)
    #expect(scan.fraction == 0)
}

@Test func buttonIsFullAtRestAndNeverEmptyWhileBusy() {
    #expect(ScanButton.Phase.ready.fill == 1 && ScanButton.Phase.done.fill == 1)
    #expect(ScanButton.Phase.scanning(0).fill > 0)
    #expect(ScanButton.Phase.scanning(0.4).fill == 0.4)
}
