import Testing

@testable import C41Engine

@Test func engineVersionIsSet() {
    #expect(EngineInfo.version == "0.1.0")
}
