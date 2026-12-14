#if canImport(SwiftUI)
import C41Library
import SwiftUI
import UniformTypeIdentifiers

public struct LibraryView: View {
    @State private var catalog: Catalog?
    @State private var items: [ScanRecord] = []
    @State private var stacks: [ScanStack] = []
    @State private var isImporting = false
    @State private var message: String?
    @State private var opened: ScanRecord?
    @State private var query = ""

    public init() {}

    public var body: some View {
        NavigationStack {
            Group {
                if items.isEmpty && !query.isEmpty {
                    ContentUnavailableView.search(text: query)
                } else if items.isEmpty {
                    ContentUnavailableView {
                        Label("No Scans", systemImage: "film.stack")
                    } description: {
                        Text("Your rolls appear here.")
                    } actions: {
                        Button("Import Scans") { isImporting = true }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.large)
                    }
                } else {
                    List {
                        Section {
                            NavigationLink {
                                ContactSheetView()
                            } label: {
                                Label(
                                    "Contact sheets",
                                    systemImage: "rectangle.grid.3x2"
                                )
                            }
                        }
                        ForEach(stacks) { stack in
                            Section {
                                ForEach(stack.scans) { item in
                                    Button {
                                        opened = item
                                    } label: {
                                        Label(item.name, systemImage: "photo")
                                            .accessibilityHint(Self.imported(item.importedAt))
                                    }
                                }
                                .onDelete { offsets in
                                    delete(offsets, in: stack)
                                }
                            } header: {
                                Text(
                                    stack.scans.count == 1
                                        ? "1 frame"
                                        : "\(stack.scans.count) frames"
                                )
                            }
                        }
                    }
                }
            }
            .navigationTitle("Library")
            .searchable(
                text: $query,
                prompt: "Name, stock, ISO, camera"
            )
            .onChange(of: query) { _, _ in load() }
            .toolbar {
                Button("Import", systemImage: "plus") { isImporting = true }
                    .accessibilityLabel("Import scans")
                    .keyboardShortcut("i", modifiers: .command)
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
                ScanDevelopView(item: item) { metadata in
                    save(metadata, for: item)
                }
            }
            .task { load() }
        }
    }

    private func load() {
        do {
            let catalog = try catalog ?? Catalog(url: catalogURL())
            self.catalog = catalog
            items = query.isEmpty ? try catalog.items() : try catalog.search(query)
            stacks = Self.grouped(items)
        } catch {
            message = error.localizedDescription
        }
    }

    private func importScans(_ urls: [URL]) {
        guard let catalog else {
            message = "The catalog is not open."
            return
        }
        let stack = UUID().uuidString
        loop: for url in urls {
            let accessing = url.startAccessingSecurityScopedResource()
            defer {
                if accessing {
                    url.stopAccessingSecurityScopedResource()
                }
            }
            do {
                let bookmark = try url.bookmarkData()
                let film = try? ScanSidecar.read(beside: url)
                try catalog.add(
                    ScanRecord(
                        name: url.lastPathComponent,
                        bookmark: bookmark,
                        filmStock: film?.filmStock ?? "",
                        iso: film?.iso,
                        camera: film?.camera ?? "",
                        notes: film?.notes ?? "",
                        stack: stack
                    )
                )
            } catch {
                message = "\(url.lastPathComponent): \(error.localizedDescription)"
                break loop
            }
        }
        load()
    }

    private func save(_ metadata: ScanMetadata, for item: ScanRecord) {
        guard let catalog else { return }
        var updated = item
        updated.filmStock = metadata.filmStock
        updated.iso = metadata.iso
        updated.camera = metadata.camera
        updated.notes = metadata.notes
        do {
            try catalog.update(updated)
            load()
        } catch {
            message = error.localizedDescription
        }
    }

    private func delete(_ offsets: IndexSet, in stack: ScanStack) {
        guard let catalog else { return }
        for offset in offsets {
            do {
                try catalog.remove(id: stack.scans[offset].id)
            } catch {
                message = error.localizedDescription
            }
        }
        load()
    }

    private static func grouped(_ scans: [ScanRecord]) -> [ScanStack] {
        var order: [String] = []
        var groups: [String: [ScanRecord]] = [:]
        for scan in scans {
            if groups[scan.stack] == nil {
                order.append(scan.stack)
            }
            groups[scan.stack, default: []].append(scan)
        }
        return order.map { ScanStack(id: $0, scans: groups[$0] ?? []) }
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
