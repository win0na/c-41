#if canImport(C41_ffiFFI)
import Foundation

/// The ICC profile a file or a print job carries.
public enum EngineProfile: String, CaseIterable, Hashable, Identifiable, Sendable {
    case srgb
    case adobeRgb
    case proPhoto

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .srgb: "sRGB"
        case .adobeRgb: "Adobe RGB (1998)"
        case .proPhoto: "ProPhoto RGB"
        }
    }

    /// The profile bytes the engine embeds in a TIFF and the print writer uses.
    public var iccData: Data {
        profileIcc(profile: choice)
    }

    var choice: ProfileChoice {
        switch self {
        case .srgb: .srgb
        case .adobeRgb: .adobeRgb
        case .proPhoto: .proPhoto
        }
    }
}
#endif
