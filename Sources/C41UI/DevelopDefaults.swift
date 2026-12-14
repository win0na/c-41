#if canImport(SwiftUI)
import C41Engine
import Foundation

/// The defaults a new develop session starts from, set in Settings.
enum DevelopDefaults {
    static let invertKey = "develop.invert"
    static let proofKey = "develop.proof"
    static let longEdgeKey = "develop.longEdge"

    static func settings() -> DevelopSettings {
        let defaults = UserDefaults.standard
        var settings = DevelopSettings()
        if let invert = defaults.object(forKey: invertKey) as? Bool {
            settings.inversion = invert
        }
        settings.proof = proof(from: defaults.string(forKey: proofKey))
        settings.longEdge = defaults.object(forKey: longEdgeKey) as? Int ?? 0
        return settings
    }

    static func proof(from stored: String?) -> EngineProof {
        switch stored {
        case "srgb": .srgb
        case "adobeRgb": .adobeRgb
        case "proPhoto": .proPhoto
        default: .none
        }
    }
}
#endif
