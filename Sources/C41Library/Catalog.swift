import Foundation
import GRDB

extension ScanRecord: FetchableRecord, PersistableRecord {
    public static var databaseTableName: String { "scan" }
}

/// One roll: the scans imported together.
public struct ScanStack: Sendable, Equatable, Identifiable {
    public let id: String
    public let scans: [ScanRecord]

    public init(id: String, scans: [ScanRecord]) {
        self.id = id
        self.scans = scans
    }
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
            try db.create(table: "scan") { table in
                table.primaryKey("id", .text)
                table.column("name", .text).notNull()
                table.column("bookmark", .blob).notNull()
                table.column("importedAt", .datetime).notNull()
            }
        }
        migrator.registerMigration("add-stack") { db in
            try db.alter(table: "scan") { table in
                table.add(column: "stack", .text).notNull().defaults(to: "")
            }
        }
        migrator.registerMigration("add-film-fields") { db in
            try db.alter(table: "scan") { table in
                table.add(column: "filmStock", .text).notNull().defaults(to: "")
                table.add(column: "iso", .integer)
                table.add(column: "camera", .text).notNull().defaults(to: "")
                table.add(column: "notes", .text).notNull().defaults(to: "")
            }
        }
        try migrator.migrate(queue)
    }

    public func add(_ item: ScanRecord) throws {
        try queue.write { db in
            try item.insert(db)
        }
    }

    public func update(_ item: ScanRecord) throws {
        try queue.write { db in
            try item.update(db)
        }
    }

    public func items() throws -> [ScanRecord] {
        try queue.read { db in
            try ScanRecord
                .order(Column("importedAt").desc)
                .fetchAll(db)
        }
    }

    /// Find scans whose file name or film fields contain `query`.
    public func search(_ query: String) throws -> [ScanRecord] {
        let term = "%\(query)%"
        return try queue.read { db in
            try ScanRecord.fetchAll(
                db,
                sql: """
                    SELECT * FROM scan
                    WHERE name LIKE ?
                       OR filmStock LIKE ?
                       OR camera LIKE ?
                       OR notes LIKE ?
                       OR CAST(iso AS TEXT) LIKE ?
                    ORDER BY importedAt DESC
                    """,
                arguments: [term, term, term, term, term]
            )
        }
    }

    /// Group the catalog into the rolls each import created.
    public func stacks() throws -> [ScanStack] {
        var order: [String] = []
        var groups: [String: [ScanRecord]] = [:]
        for item in try items() {
            if groups[item.stack] == nil {
                order.append(item.stack)
            }
            groups[item.stack, default: []].append(item)
        }
        return order.map { ScanStack(id: $0, scans: groups[$0] ?? []) }
    }

    public func remove(id: String) throws {
        _ = try queue.write { db in
            try ScanRecord.deleteOne(db, key: id)
        }
    }
}
