import Foundation
import Testing

@testable import C41Library

private func temporaryDirectory() throws -> URL {
    let url = FileManager.default.temporaryDirectory
        .appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}

@Test func sidecarSitsNextToTheScan() {
    let scan = URL(fileURLWithPath: "/scans/roll-03/frame-12.tif")
    #expect(ScanSidecar.url(for: scan).lastPathComponent == "frame-12.xmp")
}

@Test func roundTripsTheFilmFields() throws {
    let directory = try temporaryDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let scan = directory.appendingPathComponent("frame-01.tif")
    let metadata = ScanMetadata(
        filmStock: #"Portra 400 "push""#,
        iso: 800,
        camera: "Mamiya 7 & 80mm",
        notes: "roll 3 <test>"
    )

    try ScanSidecar.write(metadata, beside: scan)
    let read = try ScanSidecar.read(beside: scan)

    #expect(read == metadata)
}

@Test func missingSidecarReadsAsNil() throws {
    let directory = try temporaryDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let scan = directory.appendingPathComponent("frame-02.tif")

    #expect(try ScanSidecar.read(beside: scan) == nil)
}

@Test func unsetFieldsStayEmpty() throws {
    let directory = try temporaryDirectory()
    defer { try? FileManager.default.removeItem(at: directory) }
    let scan = directory.appendingPathComponent("frame-03.tif")

    try ScanSidecar.write(ScanMetadata(), beside: scan)

    #expect(try ScanSidecar.read(beside: scan) == ScanMetadata())
}
