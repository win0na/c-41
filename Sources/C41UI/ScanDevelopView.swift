#if canImport(SwiftUI)
import C41Library
import SwiftUI

/// Resolve a catalog bookmark and hand the scan to the canvas.
struct ScanDevelopView: View {
    let item: ScanRecord

    @State private var scan: Data?
    @State private var metadata = ScanMetadata()
    @State private var error: String?

    var body: some View {
        Group {
            if let scan {
                DevelopView(
                    scan: scan,
                    caption: item.name,
                    metadata: metadata,
                    showsDone: true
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
            let accessing = url.startAccessingSecurityScopedResource()
            defer {
                if accessing {
                    url.stopAccessingSecurityScopedResource()
                }
            }
            metadata = (try? ScanSidecar.read(beside: url)) ?? ScanMetadata()
            scan = try Data(contentsOf: url)
        } catch {
            self.error = error.localizedDescription
        }
    }
}
#endif
