#if canImport(C41_ffiFFI)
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

/// A dust speck found in a developed frame.
public struct EngineDustSpot: Sendable, Equatable {
    public let x: UInt32
    public let y: UInt32
    public let radius: UInt32
    public let strength: Float
}

/// The output space the preview is soft proofed against.
public enum EngineProof: Equatable, Sendable {
    case none
    case srgb
    case adobeRgb
    case proPhoto
}

extension EngineProof {
    fileprivate var ffi: ProofChoice {
        switch self {
        case .none: .none
        case .srgb: .srgb
        case .adobeRgb: .adobeRgb
        case .proPhoto: .proPhoto
        }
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
        invert: Bool,
        grain: Double,
        vignette: Double,
        sharpen: Double,
        mask: Double,
        halation: Double,
        noise: Double,
        curve: Double,
        proof: EngineProof = .none,
        mixRed: Double,
        mixGreen: Double,
        cropLeft: Double,
        cropTop: Double,
        cropRight: Double,
        cropBottom: Double,
        rotation: UInt32,
        flip: Bool,
        straighten: Double,
        shadowTint: Double,
        highlightTint: Double
    ) throws -> EnginePreview {
        let preview = try developPreview(
            scan: scan,
            exposure: Float(exposure),
            contrast: Float(contrast),
            saturation: Float(saturation),
            monochrome: monochrome,
            invert: invert,
            grain: Float(grain),
            vignette: Float(vignette),
            sharpen: Float(sharpen),
            sharpenMask: Float(mask),
            halation: Float(halation),
            noise: Float(noise),
            curve: Float(curve),
            mixRed: Float(mixRed),
            mixGreen: Float(mixGreen),
            proof: proof.ffi,
            cropLeft: Float(cropLeft),
            cropTop: Float(cropTop),
            cropRight: Float(cropRight),
            cropBottom: Float(cropBottom),
            rotation: rotation,
            flip: flip,
            straighten: Float(straighten),
            shadowTint: Float(shadowTint),
            highlightTint: Float(highlightTint)
        )
        return EnginePreview(
            width: Int(preview.width),
            height: Int(preview.height),
            rgba: [UInt8](preview.rgba)
        )
    }

    /// Find bright specks in a developed frame.
    public static func dust(
        _ preview: EnginePreview,
        threshold: Float = 0.08
    ) -> [EngineDustSpot] {
        detectDust(
            pixels: Data(preview.rgba),
            width: UInt32(preview.width),
            height: UInt32(preview.height),
            threshold: threshold
        ).map {
            EngineDustSpot(
                x: $0.x,
                y: $0.y,
                radius: $0.radius,
                strength: $0.strength
            )
        }
    }

    /// Replace reviewed spots with the colour around them.
    public static func heal(
        _ preview: EnginePreview,
        spots: [EngineDustSpot]
    ) -> EnginePreview {
        let healed = healDust(
            pixels: Data(preview.rgba),
            width: UInt32(preview.width),
            height: UInt32(preview.height),
            spots: spots.map {
                DustSpot(x: $0.x, y: $0.y, radius: $0.radius, strength: $0.strength)
            }
        )
        return EnginePreview(
            width: preview.width,
            height: preview.height,
            rgba: [UInt8](healed)
        )
    }

    /// The file an export writes.
    public enum EngineExport: Sendable, Equatable {
        case tiff
        case jpeg
    }

    /// Inverts and develops an encoded scan into the chosen file.
    public static func export(
        scan: Data,
        exposure: Double,
        contrast: Double,
        saturation: Double,
        monochrome: Bool,
        invert: Bool,
        grain: Double,
        vignette: Double,
        sharpen: Double,
        mask: Double,
        halation: Double,
        noise: Double,
        curve: Double,
        mixRed: Double,
        mixGreen: Double,
        outputSharpen: Double,
        cropLeft: Double,
        cropTop: Double,
        cropRight: Double,
        cropBottom: Double,
        rotation: UInt32,
        flip: Bool,
        straighten: Double,
        shadowTint: Double,
        highlightTint: Double,
        longEdge: UInt32,
        format: EngineExport
    ) throws -> Data {
        switch format {
        case .tiff:
            return try developTiff(
                scan: scan,
                exposure: Float(exposure),
                contrast: Float(contrast),
                saturation: Float(saturation),
                monochrome: monochrome,
                profile: .srgb,
                invert: invert,
                grain: Float(grain),
                vignette: Float(vignette),
                sharpen: Float(sharpen),
                sharpenMask: Float(mask),
                halation: Float(halation),
                noise: Float(noise),
                curve: Float(curve),
                mixRed: Float(mixRed),
                mixGreen: Float(mixGreen),
                outputSharpen: Float(outputSharpen),
                cropLeft: Float(cropLeft),
                cropTop: Float(cropTop),
                cropRight: Float(cropRight),
                cropBottom: Float(cropBottom),
                rotation: rotation,
                flip: flip,
                straighten: Float(straighten),
                shadowTint: Float(shadowTint),
                highlightTint: Float(highlightTint),
                longEdge: longEdge
            )
        case .jpeg:
            return try developJpeg(
                scan: scan,
                exposure: Float(exposure),
                contrast: Float(contrast),
                saturation: Float(saturation),
                monochrome: monochrome,
                profile: .srgb,
                invert: invert,
                grain: Float(grain),
                vignette: Float(vignette),
                sharpen: Float(sharpen),
                sharpenMask: Float(mask),
                halation: Float(halation),
                noise: Float(noise),
                curve: Float(curve),
                mixRed: Float(mixRed),
                mixGreen: Float(mixGreen),
                outputSharpen: Float(outputSharpen),
                cropLeft: Float(cropLeft),
                cropTop: Float(cropTop),
                cropRight: Float(cropRight),
                cropBottom: Float(cropBottom),
                rotation: rotation,
                flip: flip,
                straighten: Float(straighten),
                shadowTint: Float(shadowTint),
                highlightTint: Float(highlightTint),
                longEdge: longEdge,
                quality: 82
            )
        }
    }

    /// Decode a scan the way the app opens it, for a contact sheet frame.
    ///
    /// Inversion matches the Develop default, so a sheet shows positives.
    public static func neutral(scan: Data) throws -> EnginePreview {
        try preview(
            scan: scan,
            exposure: 0,
            contrast: 0,
            saturation: 0,
            monochrome: false,
            invert: true,
            grain: 0,
            vignette: 0,
            sharpen: 0,
            mask: 0,
            halation: 0,
            noise: 0,
            curve: 0,
            mixRed: 0,
            mixGreen: 0,
            cropLeft: 0,
            cropTop: 0,
            cropRight: 0,
            cropBottom: 0,
            rotation: 0,
            flip: false,
            straighten: 0,
            shadowTint: 0,
            highlightTint: 0
        )
    }
}
#endif
