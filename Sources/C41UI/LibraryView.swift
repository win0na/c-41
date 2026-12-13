#if canImport(SwiftUI)
import C41Library
import SwiftUI
import UniformTypeIdentifiers

public struct LibraryView: View {
    @State private var catalog: Catalog?
    @State private var items: [ScanRecord] = []
    @State private var isImporting = false
    @State private var message: String?
    @State private var opened: ScanRecord?

    public init() {}

    public var body: some View {
        NavigationStack {
            Group {
                if items.isEmpty {
                    ContentUnavailableView {
                        Label("No Scans", systemImage: "film.stack")
                    } description: {
                        Text("Your rolls appear here.")
                    } actions: {
                        Button("Import Scans") { isImporting = true }
                    }
                } else {
                    List {
                        ForEach(items) { item in
                            Button {
                                opened = item
                            } label: {
                                Label(item.name, systemImage: "photo")
                                    .accessibilityHint(Self.imported(item.importedAt))
                            }
                        }
                        .onDelete(perform: delete)
                    }
                }
            }
            .navigationTitle("Library")
            .toolbar {
                Button("Import", systemImage: "plus") { isImporting = true }
            }
            .fileImporter(
                isPresented: $isImporting,
                allowedContentTypes: [.image],
                allowsMultipleSelection: true
            ) { result in
                switch result {
                case .success(let urls):
                    importScans(urls)
                case .failure(let error):
                    message = error.localizedDescription
                }
            }
            .alert(
                "Library",
                isPresented: Binding(
                    get: { message != nil },
                    set: { if !$0 { message = nil } }
                )
            ) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(message ?? "")
            }
            .fullScreenCover(item: $opened) { item in
                ScanDevelopView(item: item)
            }
            .task { load() }
        }
    }

    private func load() {
        do {
            let catalog = try catalog ?? Catalog(url: catalogURL())
            self.catalog = catalog
            items = try catalog.items()
        } catch {
            message = error.localizedDescription
        }
    }

    private func importScans(_ urls: [URL]) {
        guard let catalog else {
            message = "The catalog is not open."
            return
        }
        loop: for url in urls {
            let accessing = url.startAccessingSecurityScopedResource()
            defer {
                if accessing {
                    url.stopAccessingSecurityScopedResource()
                }
            }
            do {
                let bookmark = try url.bookmarkData()
                try catalog.add(
                    ScanRecord(name: url.lastPathComponent, bookmark: bookmark)
                )
            } catch {
                message = "\(url.lastPathComponent): \(error.localizedDescription)"
                break loop
            }
        }
        load()
    }

    private func delete(at offsets: IndexSet) {
        guard let catalog else { return }
        for offset in offsets {
            do {
                try catalog.remove(id: items[offset].id)
            } catch {
                message = error.localizedDescription
            }
        }
        load()
    }

    private static func imported(_ date: Date) -> String {
        "Imported \(date.formatted(date: .abbreviated, time: .shortened))"
    }

    private func catalogURL() throws -> URL {
        let directory = try FileManager.default.url(
            for: .applicationSupportDirectory,
            in: .userDomainMask,
            appropriateFor: nil,
            create: true
        )
        return directory.appendingPathComponent("catalog.sqlite")
    }
}
#endif
