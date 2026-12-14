#if canImport(SwiftUI)
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

public enum Theme {
    /// Fills and borders on the dark canvas.
    public static let accent = Color(red: 0.85, green: 0.53, blue: 0.16)

    /// Text and tint. Darker in light appearance so small type holds 4.5:1 on
    /// the grouped background and on the selected tab pill.
    #if canImport(UIKit)
    public static let accentText = Color(
        uiColor: UIColor { traits in
            traits.userInterfaceStyle == .dark
                ? UIColor(red: 0.85, green: 0.53, blue: 0.16, alpha: 1)
                : UIColor(red: 0.56, green: 0.32, blue: 0, alpha: 1)
        }
    )
    #else
    public static let accentText = accent
    #endif

    public static let canvas = Color(red: 0.08, green: 0.08, blue: 0.08)
}
#endif
