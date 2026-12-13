#if canImport(SwiftUI)
import C41Library
import SwiftUI

/// Resolve a catalog bookmark and hand the scan to the canvas.
struct ScanDevelopView: View {
    let item: ScanRecord
    var onSaved: ((ScanMetadata) -> Void)?

    @State private var scan: Data?
    @State private var metadata = ScanMetadata()
    @State private var url: URL?
    @State private var accessed = false
    @State private var error: String?

    var body: some View {
        Group {
            if let scan, let url {
                DevelopView(
                    scan: scan,
                    caption: item.name,
                    metadata: metadata,
                    showsDone: true,
                    onSave: { metadata in
                    guard let url else { return }
                    try? ScanSidecar.write(metadata, beside: url)
                    onSaved?(metadata)
                }
                )
            } else if let error {
                ContentUnavailableView(
                    "Cannot Open Scan",
                    systemImage: "exclamationmark.triangle",
                    description: Text(error)
                )
            } else {
                ProgressView()
            }
        }
        .task { load() }
        .onDisappear {
            if accessed {
                url?.stopAccessingSecurityScopedResource()
            }
        }
    }

    private func load() {
        do {
            var stale = false
            let url = try URL(
                resolvingBookmarkData: item.bookmark,
                options: [],
                relativeTo: nil,
                bookmarkDataIsStale: &stale
            )
            accessed = url.startAccessingSecurityScopedResource()
            metadata = (try? ScanSidecar.read(beside: url)) ?? ScanMetadata()
            self.url = url
            scan = try Data(contentsOf: url)
        } catch {
            self.error = error.localizedDescription
        }
    }
}
#endif
