import Testing
@testable import ClipVaultApp

@Test func protocolVersionIsOne() {
    #expect(BackendClient.protocolVersion == 1)
}
