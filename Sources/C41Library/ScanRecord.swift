import Foundation

/// One scan in the catalog.
///
/// The bookmark is the source of truth: the file stays where the photographer
/// put it, and the catalog only remembers how to reach it.
public struct ScanRecord: Codable, Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var bookmark: Data
    public var importedAt: Date
    public var filmStock: String
    public var iso: Int?
    public var camera: String
    public var notes: String
    public var stack: String

    public init(
        id: String = UUID().uuidString,
        name: String,
        bookmark: Data,
        importedAt: Date = .now,
        filmStock: String = "",
        iso: Int? = nil,
        camera: String = "",
        notes: String = "",
        stack: String = ""
    ) {
        self.id = id
        self.name = name
        self.bookmark = bookmark
        self.importedAt = importedAt
        self.filmStock = filmStock
        self.iso = iso
        self.camera = camera
        self.notes = notes
        self.stack = stack
    }
}
