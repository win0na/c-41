import Foundation
import GRDB

extension LibraryItem: FetchableRecord, PersistableRecord {
    public static var databaseTableName: String { "item" }
}

/// The scan catalog.
///
/// The catalog stores a security-scoped bookmark for every imported file. It
/// never copies a scan, so a roll can stay in iCloud Drive or on an SSD.
public final class Catalog: Sendable {
    private let queue: DatabaseQueue

    /// Open the catalog at `url`, creating the schema on first use.
    public init(url: URL) throws {
        queue = try DatabaseQueue(path: url.path)
        try migrate()
    }

    /// An in-memory catalog, for tests and previews.
    public init() throws {
        queue = try DatabaseQueue()
        try migrate()
    }

    private func migrate() throws {
        var migrator = DatabaseMigrator()
        migrator.registerMigration("create-item") { db in
            try db.create(table: "item") { table in
                table.primaryKey("id", .text)
                table.column("name", .text).notNull()
                table.column("bookmark", .blob).notNull()
                table.column("importedAt", .datetime).notNull()
            }
        }
        try migrator.migrate(queue)
    }

    public func add(_ item: LibraryItem) throws {
        try queue.write { db in
            try item.insert(db)
        }
    }

    public func items() throws -> [LibraryItem] {
        try queue.read { db in
            try LibraryItem
                .order(Column("importedAt").desc)
                .fetchAll(db)
        }
    }

    public func remove(id: String) throws {
        _ = try queue.write { db in
            try LibraryItem.deleteOne(db, key: id)
        }
    }
}
