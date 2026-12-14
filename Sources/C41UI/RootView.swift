#if canImport(SwiftUI)
import SwiftUI

public struct RootView: View {
    public init() {}

    public var body: some View {
        TabView {
            Tab("Library", systemImage: "film.stack") {
                LibraryView()
            }
            Tab("Develop", systemImage: "camera.filters") {
                DevelopView()
            }
            Tab("Settings", systemImage: "gearshape") {
                SettingsView()
            }
        }
        .tint(Theme.accent)
    }
}

#Preview {
    RootView()
}
#endif
