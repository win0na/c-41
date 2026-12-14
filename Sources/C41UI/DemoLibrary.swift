#if DEBUG
import C41Library
import Foundation

/// Writes one demo roll so the screenshot run has a populated library.
/// Debug builds only, and only when the launch argument asks for it.
public enum DemoLibrary {
    public static func prepareIfRequested() {
        guard ProcessInfo.processInfo.arguments.contains("-C41DemoRoll") else {
            return
        }
        do {
            let directory = try FileManager.default.url(
                for: .applicationSupportDirectory,
                in: .userDomainMask,
                appropriateFor: nil,
                create: true
            )
            let catalog = try Catalog(
                url: directory.appendingPathComponent("catalog.sqlite")
            )
            guard try catalog.items().isEmpty else { return }
            let scans = directory.appendingPathComponent(
                "DemoScans",
                isDirectory: true
            )
            try FileManager.default.createDirectory(
                at: scans,
                withIntermediateDirectories: true
            )
            for index in 1...3 {
                let name = String(format: "roll-%02d.png", index)
                let url = scans.appendingPathComponent(name)
                if !FileManager.default.fileExists(atPath: url.path) {
                    try SampleScan.data.write(to: url)
                }
                #if canImport(Darwin)
                let bookmark = try url.bookmarkData()
                #else
                let bookmark = Data(url.path.utf8)
                #endif
                try catalog.add(
                    ScanRecord(
                        name: name,
                        bookmark: bookmark,
                        filmStock: "Portra 400",
                        iso: 400,
                        camera: "Mamiya 7",
                        stack: "demo-roll"
                    )
                )
            }
        } catch {
            // The run falls back to the empty state.
        }
    }
}
#endif
