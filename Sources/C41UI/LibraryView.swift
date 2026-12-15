#if canImport(SwiftUI)
import C41Library
import SwiftUI
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

public struct LibraryView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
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
                    empty
                } else if sizeClass == .regular {
                    regularLayout
                } else {
                    list
                }
            }
            .navigationTitle("Library")
            .searchable(text: $query, prompt: "Search scans")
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
            .task(id: query) { await search() }
        }
    }

    private var empty: some View {
        ContentUnavailableView {
            Label("No Scans", systemImage: "film.stack")
        } description: {
            Text("Your rolls appear here.")
        } actions: {
            Button("Import Scans") { isImporting = true }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
        }
    }

    private var contactSheetsLink: some View {
        NavigationLink {
            ContactSheetView()
        } label: {
            Label("Contact sheets", systemImage: "rectangle.grid.3x2")
        }
    }

    private var list: some View {
        List {
            Section {
                contactSheetsLink
            }
            ForEach(stacks) { stack in
                Section {
                    ForEach(stack.scans) { item in
                        Button {
                            opened = item
                        } label: {
                            ScanRow(item: item)
                        }
                    }
                    .onDelete { offsets in
                        delete(offsets, in: stack)
                    }
                } header: {
                    Text(Self.header(for: stack))
                }
            }
        }
    }

    private var regularLayout: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                contactSheetsLink
                ForEach(stacks) { stack in
                    VStack(alignment: .leading, spacing: 10) {
                        Text(Self.header(for: stack))
                            .font(.headline)
                            .foregroundStyle(.secondary)
                        LazyVGrid(
                            columns: [
                                GridItem(
                                    .adaptive(minimum: 200, maximum: 260),
                                    spacing: 16
                                )
                            ],
                            spacing: 16
                        ) {
                            ForEach(stack.scans) { item in
                                Button {
                                    opened = item
                                } label: {
                                    ScanCard(item: item)
                                }
                                .buttonStyle(.plain)
                                .contextMenu {
                                    Button("Delete", role: .destructive) {
                                        delete(item)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            .padding(20)
        }
    }

    private static func header(for stack: ScanStack) -> String {
        let count = stack.scans.count
        let frames = count == 1 ? "1 frame" : "\(count) frames"
        if let stock = stack.scans.first(where: { !$0.filmStock.isEmpty })?.filmStock {
            return "\(stock) · \(frames)"
        }
        return frames
    }

    private func search() async {
        if !query.isEmpty {
            try? await Task.sleep(for: .milliseconds(150))
        }
        guard !Task.isCancelled else { return }
        do {
            let opened = try catalog ?? Catalog(url: catalogURL())
            catalog = opened
            let term = query
            let records = try await Task.detached(priority: .userInitiated) {
                term.isEmpty ? try opened.items() : try opened.search(term)
            }.value
            guard !Task.isCancelled else { return }
            items = records
            stacks = Self.grouped(records)
        } catch {
            message = error.localizedDescription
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
        var imported = 0
        var failed: String?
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
                imported += 1
            } catch {
                failed = "\(url.lastPathComponent): \(error.localizedDescription)"
                break loop
            }
        }
        load()
        if let failed {
            let summary =
                imported == 0
                ? failed
                : "Imported \(imported) of \(urls.count) scans. \(failed)"
            message = summary
        }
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

    private func delete(_ item: ScanRecord) {
        guard let catalog else { return }
        do {
            try catalog.remove(id: item.id)
        } catch {
            message = error.localizedDescription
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

/// A row in the compact library: thumbnail, name, and what the sidecar knows.
private struct ScanRow: View {
    let item: ScanRecord

    var body: some View {
        HStack(spacing: 12) {
            Thumbnail(item: item)
                .frame(width: 56, height: 56)
                .clipShape(RoundedRectangle(cornerRadius: 6))
            VStack(alignment: .leading, spacing: 2) {
                Text(item.name)
                    .lineLimit(1)
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(item.name), \(detail)")
    }

    private var detail: String {
        let parts = [item.filmStock, item.camera].filter { !$0.isEmpty }
        if !parts.isEmpty {
            return parts.joined(separator: " · ")
        }
        return item.importedAt.formatted(date: .abbreviated, time: .omitted)
    }
}

/// A card in the regular-width grid.
private struct ScanCard: View {
    let item: ScanRecord

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Thumbnail(item: item)
                .frame(maxWidth: .infinity)
                .frame(height: 150)
                .clipShape(RoundedRectangle(cornerRadius: 8))
            Text(item.name)
                .font(.subheadline)
                .lineLimit(1)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityLabel(item.name)
    }
}

/// The decoded scan, or a placeholder while it loads.
private struct Thumbnail: View {
    let item: ScanRecord
    @State private var image: UIImage?

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
            } else {
                RoundedRectangle(cornerRadius: 6)
                    .fill(.quaternary)
                    .overlay {
                        Image(systemName: "photo")
                            .foregroundStyle(.secondary)
                    }
            }
        }
        .task {
            image = await ThumbnailStore.shared.image(for: item)
        }
    }
}
#endif
