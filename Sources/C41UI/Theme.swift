#if canImport(SwiftUI)
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

public enum Theme {
    #if canImport(UIKit)
    /// The app accent. Darker on paper so small type holds 4.5:1 in light
    /// appearance; the bright tone stays for the dark appearance.
    public static let accent = Color(
        uiColor: UIColor { traits in
            traits.userInterfaceStyle == .dark
                ? UIColor(red: 0.85, green: 0.53, blue: 0.16, alpha: 1)
                : UIColor(red: 0.56, green: 0.32, blue: 0, alpha: 1)
        }
    )

    /// The surface behind the preview.
    public static let canvas = Color(uiColor: .systemBackground)
    /// The inspector and the sheet preview's surround.
    public static let panel = Color(uiColor: .secondarySystemBackground)
    /// The filmstrip band.
    public static let strip = Color(uiColor: .tertiarySystemBackground)
    #else
    public static let accent = Color(red: 0.85, green: 0.53, blue: 0.16)
    public static let canvas = Color.white
    public static let panel = Color(white: 0.95)
    public static let strip = Color(white: 0.92)
    #endif
}
#endif
