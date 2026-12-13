import Foundation
import Testing

@testable import C41Library

@Test func listsNewestFirst() throws {
    let catalog = try Catalog()
    try catalog.add(
        ScanRecord(
            name: "a.tif",
            bookmark: Data([1]),
            importedAt: Date(timeIntervalSince1970: 1)
        )
    )
    try catalog.add(
        ScanRecord(
            name: "b.tif",
            bookmark: Data([2]),
            importedAt: Date(timeIntervalSince1970: 2)
        )
    )

    #expect(try catalog.items().map(\.name) == ["b.tif", "a.tif"])
}

@Test func removesAnItem() throws {
    let catalog = try Catalog()
    let item = ScanRecord(name: "a.tif", bookmark: Data([1]))
    try catalog.add(item)

    try catalog.remove(id: item.id)

    #expect(try catalog.items().isEmpty)
}

@Test func searchesTheNameAndFilmFields() throws {
    let catalog = try Catalog()
    try catalog.add(
        ScanRecord(
            name: "portra-frame-01.tif",
            bookmark: Data([1]),
            filmStock: "Portra 400",
            iso: 400,
            camera: "Mamiya RZ67",
            notes: "pushed one stop"
        )
    )
    try catalog.add(
        ScanRecord(
            name: "delta-frame-02.tif",
            bookmark: Data([2]),
            filmStock: "Delta 3200",
            iso: 3200,
            camera: "Nikon F3",
            notes: "night roll"
        )
    )

    #expect(try catalog.search("portra").map(\.name) == ["portra-frame-01.tif"])
    #expect(try catalog.search("nikon").map(\.name) == ["delta-frame-02.tif"])
    #expect(try catalog.search("3200").map(\.name) == ["delta-frame-02.tif"])
    #expect(try catalog.search("pushed").map(\.name) == ["portra-frame-01.tif"])
}

@Test func searchIgnoresCase() throws {
    let catalog = try Catalog()
    try catalog.add(
        ScanRecord(
            name: "Roll-01.tif",
            bookmark: Data([1]),
            filmStock: "Ektar 100"
        )
    )

    #expect(try catalog.search("ektar").count == 1)
}

@Test func updateReplacesTheFilmFields() throws {
    let catalog = try Catalog()
    var item = ScanRecord(name: "a.tif", bookmark: Data([1]))
    try catalog.add(item)

    item.filmStock = "HP5 Plus"
    item.iso = 1600
    item.camera = "Pentax 67"
    item.notes = "expired"
    try catalog.update(item)

    let stored = try catalog.items().first
    #expect(stored?.filmStock == "HP5 Plus")
    #expect(stored?.iso == 1600)
    #expect(stored?.camera == "Pentax 67")
    #expect(stored?.notes == "expired")
}

@Test func groupsScansByStack() throws {
    let catalog = try Catalog()
    try catalog.add(
        ScanRecord(
            name: "a.tif",
            bookmark: Data([1]),
            importedAt: Date(timeIntervalSince1970: 1),
            stack: "roll-1"
        )
    )
    try catalog.add(
        ScanRecord(
            name: "b.tif",
            bookmark: Data([2]),
            importedAt: Date(timeIntervalSince1970: 2),
            stack: "roll-1"
        )
    )
    try catalog.add(
        ScanRecord(
            name: "c.tif",
            bookmark: Data([3]),
            importedAt: Date(timeIntervalSince1970: 3),
            stack: "roll-2"
        )
    )

    let stacks = try catalog.stacks()
    #expect(stacks.map(\.id) == ["roll-2", "roll-1"])
    #expect(stacks.map(\.scans.count) == [1, 2])
}
