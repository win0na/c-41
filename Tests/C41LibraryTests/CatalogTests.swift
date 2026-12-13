import Foundation
import Testing

@testable import C41Library

@Test func listsNewestFirst() throws {
    let catalog = try Catalog()
    try catalog.add(
        LibraryItem(
            name: "a.tif",
            bookmark: Data([1]),
            importedAt: Date(timeIntervalSince1970: 1)
        )
    )
    try catalog.add(
        LibraryItem(
            name: "b.tif",
            bookmark: Data([2]),
            importedAt: Date(timeIntervalSince1970: 2)
        )
    )

    #expect(try catalog.items().map(\.name) == ["b.tif", "a.tif"])
}

@Test func removesAnItem() throws {
    let catalog = try Catalog()
    let item = LibraryItem(name: "a.tif", bookmark: Data([1]))
    try catalog.add(item)

    try catalog.remove(id: item.id)

    #expect(try catalog.items().isEmpty)
}
