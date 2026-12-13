#if canImport(SwiftUI) && canImport(c41_ffiFFI)
import C41Engine
import C41Library
import CoreGraphics
import Foundation

/// Render a catalog scan into a small RGB picture for a contact sheet frame.
enum PrintThumbnail {
    /// The longest edge of a frame picture, in pixels.
    static let maxEdge = 420

    static func make(from scan: ScanRecord) -> ContactSheetPDF.Thumbnail? {
        guard let data = read(scan) else { return nil }
        guard let preview = try? EngineDevelop.neutral(scan: data) else { return nil }
        guard let image = preview.makeImage() else { return nil }
        return resample(image, width: preview.width, height: preview.height)
    }

    private static func read(_ scan: ScanRecord) -> Data? {
        var stale = false
        guard
            let url = try? URL(
                resolvingBookmarkData: scan.bookmark,
                options: [],
                relativeTo: nil,
                bookmarkDataIsStale: &stale
            )
        else {
            return nil
        }
        let accessed = url.startAccessingSecurityScopedResource()
        defer {
            if accessed {
                url.stopAccessingSecurityScopedResource()
            }
        }
        return try? Data(contentsOf: url)
    }

    private static func resample(
        _ image: CGImage,
        width: Int,
        height: Int
    ) -> ContactSheetPDF.Thumbnail? {
        let longest = max(width, height)
        let scale = longest > maxEdge ? Double(maxEdge) / Double(longest) : 1
        let targetWidth = max(Int((Double(width) * scale).rounded()), 1)
        let targetHeight = max(Int((Double(height) * scale).rounded()), 1)
        guard let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }

        var rgba = [UInt8](repeating: 0, count: targetWidth * targetHeight * 4)
        let drawn = rgba.withUnsafeMutableBytes { buffer -> Bool in
            guard
                let context = CGContext(
                    data: buffer.baseAddress,
                    width: targetWidth,
                    height: targetHeight,
                    bitsPerComponent: 8,
                    bytesPerRow: targetWidth * 4,
                    space: space,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                )
            else {
                return false
            }
            context.interpolationQuality = .high
            context.draw(
                image,
                in: CGRect(
                    x: 0,
                    y: 0,
                    width: targetWidth,
                    height: targetHeight
                )
            )
            return true
        }
        guard drawn else { return nil }

        var rgb = Data(capacity: targetWidth * targetHeight * 3)
        for index in stride(from: 0, to: rgba.count, by: 4) {
            rgb.append(rgba[index])
            rgb.append(rgba[index + 1])
            rgb.append(rgba[index + 2])
        }
        return ContactSheetPDF.Thumbnail(
            width: targetWidth,
            height: targetHeight,
            rgb: rgb
        )
    }
}
#endif
