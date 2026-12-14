#if canImport(SwiftUI)
import SwiftUI

public struct RootView: View {
    public init() {}

    public var body: some View {
        TabView {
            Tab("Library", systemImage: "square.grid.2x2") {
                LibraryView()
            }
            Tab("Develop", systemImage: "camera.filters") {
                DevelopView()
            }
            Tab("Print", systemImage: "printer") {
                PrintView()
            }
            Tab("Settings", systemImage: "gearshape") {
                SettingsView()
            }
        }
        .tint(Theme.accentText)
    }
}

#Preview {
    RootView()
}
#endif
