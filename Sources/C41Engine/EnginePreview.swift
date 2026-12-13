#if canImport(c41_ffiFFI)
import CoreGraphics
import Foundation

/// A developed frame returned by the engine.
public struct EnginePreview: Sendable {
    public let width: Int
    public let height: Int
    public let rgba: [UInt8]

    public func makeImage() -> CGImage? {
        let data = Data(rgba)
        guard
            let provider = CGDataProvider(data: data as CFData),
            let space = CGColorSpace(name: CGColorSpace.sRGB)
        else {
            return nil
        }
        return CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: width * 4,
            space: space,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
            provider: provider,
            decode: nil,
            shouldInterpolate: true,
            intent: .defaultIntent
        )
    }
}

public enum EngineDevelop {
    /// Inverts and develops an encoded scan into sRGB pixels.
    public static func preview(
        scan: Data,
        exposure: Double,
        contrast: Double,
        saturation: Double,
        monochrome: Bool,
        invert: Bool
    ) throws -> EnginePreview {
        let preview = try developPreview(
            scan: scan,
            exposure: Float(exposure),
            contrast: Float(contrast),
            saturation: Float(saturation),
            monochrome: monochrome,
            invert: invert
        )
        return EnginePreview(
            width: Int(preview.width),
            height: Int(preview.height),
            rgba: [UInt8](preview.rgba)
        )
    }

    /// Inverts and develops an encoded scan into a 16-bit sRGB TIFF.
    public static func tiff(
        scan: Data,
        exposure: Double,
        contrast: Double,
        saturation: Double,
        monochrome: Bool,
        invert: Bool
    ) throws -> Data {
        try developTiff(
            scan: scan,
            exposure: Float(exposure),
            contrast: Float(contrast),
            saturation: Float(saturation),
            monochrome: monochrome,
            profile: .srgb,
            invert: invert
        )
    }
}
#endif
