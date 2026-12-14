#if canImport(SwiftUI)
import C41Library
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

/// Reads a small PNG for a catalog scan, straight from the bookmark.
enum ScanThumbnail {
    /// The downsampled image as PNG data, or nil when the file moved.
    ///
    /// Runs off the main actor: the caller decodes the PNG where it draws.
    static func pngData(for record: ScanRecord, pixelSize: Int) -> Data? {
        var stale = false
        guard
            let url = try? URL(
                resolvingBookmarkData: record.bookmark,
                options: [],
                relativeTo: nil,
                bookmarkDataIsStale: &stale
            )
        else { return nil }
        let accessing = url.startAccessingSecurityScopedResource()
        defer {
            if accessing {
                url.stopAccessingSecurityScopedResource()
            }
        }
        guard
            let source = CGImageSourceCreateWithURL(url as CFURL, nil),
            let image = CGImageSourceCreateThumbnailAtIndex(
                source,
                0,
                [
                    kCGImageSourceCreateThumbnailFromImageAlways: true,
                    kCGImageSourceCreateThumbnailWithTransform: true,
                    kCGImageSourceThumbnailMaxPixelSize: pixelSize,
                ] as CFDictionary
            )
        else { return nil }
        let data = NSMutableData()
        guard
            let destination = CGImageDestinationCreateWithData(
                data,
                UTType.png.identifier as CFString,
                1,
                nil
            )
        else { return nil }
        CGImageDestinationAddImage(destination, image, nil)
        guard CGImageDestinationFinalize(destination) else { return nil }
        return data as Data
    }
}

#if canImport(UIKit)
/// Keeps the decoded thumbnails a list and a proof ask for.
@MainActor
final class ThumbnailStore {
    static let shared = ThumbnailStore()

    private let cache = NSCache<NSString, UIImage>()

    private init() {
        cache.countLimit = 200
    }

    func image(for record: ScanRecord, pixelSize: Int = 240) async -> UIImage? {
        let key = "\(record.id)-\(pixelSize)" as NSString
        if let cached = cache.object(forKey: key) {
            return cached
        }
        let data = await Task.detached(priority: .utility) {
            ScanThumbnail.pngData(for: record, pixelSize: pixelSize)
        }.value
        guard let data, let image = UIImage(data: data) else { return nil }
        cache.setObject(image, forKey: key)
        return image
    }

    func clear() {
        cache.removeAllObjects()
    }
}
#endif
#endif
