import Foundation

/// One scan in the catalog.
///
/// The bookmark is the source of truth: the file stays where the photographer
/// put it, and the catalog only remembers how to reach it.
public struct LibraryItem: Codable, Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var bookmark: Data
    public var importedAt: Date

    public init(
        id: String = UUID().uuidString,
        name: String,
        bookmark: Data,
        importedAt: Date = .now
    ) {
        self.id = id
        self.name = name
        self.bookmark = bookmark
        self.importedAt = importedAt
    }
}
