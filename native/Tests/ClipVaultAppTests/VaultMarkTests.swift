import Testing
@testable import ClipVaultApp

@MainActor @Test func menuBarImageIsATemplate() {
    #expect(VaultMark.menuBarImage.isTemplate)
    #expect(VaultMark.menuBarImage.size.width == 18)
}

@Test func handleClicksRoundWithoutJumping() {
    // Each cycle starts at rest and ends on a third of a turn, which looks
    // identical to rest because the handle has three arms.
    #expect(VaultMark.clicks(at: 0) == 0)
    #expect(abs(VaultMark.clicks(at: 1.39) - 120) < 0.001)
    let samples = stride(from: 0.0, through: 1.39, by: 0.05).map { VaultMark.clicks(at: $0) }
    #expect(samples == samples.sorted())
}
