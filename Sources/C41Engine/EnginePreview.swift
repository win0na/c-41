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

/// A heal spot in normalised coordinates of the developed frame.
public struct EngineHealSpot: Sendable, Equatable {
    /// Horizontal centre as a fraction of the frame width, 0..1.
    public let x: Double
    /// Vertical centre as a fraction of the frame height, 0..1.
    public let y: Double
    /// Radius as a fraction of the frame width.
    public let radius: Double

    public init(x: Double, y: Double, radius: Double) {
        self.x = x
        self.y = y
        self.radius = radius
    }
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

    /// Replace reviewed spots with the color around them.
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

    /// Heal normalised spots on a developed preview.
    public static func heal(
        _ preview: EnginePreview,
        heals: [EngineHealSpot]
    ) -> EnginePreview {
        guard !heals.isEmpty, preview.width > 0, preview.height > 0 else {
            return preview
        }
        let spots = heals.map { spot in
            EngineDustSpot(
                x: UInt32(
                    (min(max(spot.x, 0), 1) * Double(preview.width)).rounded()
                ),
                y: UInt32(
                    (min(max(spot.y, 0), 1) * Double(preview.height)).rounded()
                ),
                radius: UInt32(
                    (min(max(spot.radius, 0), 1) * Double(preview.width))
                        .rounded()
                ),
                strength: 0
            )
        }
        return heal(preview, spots: spots)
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
        heals: [EngineHealSpot],
        format: EngineExport
    ) throws -> Data {
        let spots = heals.map {
            HealSpot(
                x: Float($0.x),
                y: Float($0.y),
                radius: Float($0.radius)
            )
        }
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
                longEdge: longEdge,
                heals: spots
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
                heals: spots,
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
