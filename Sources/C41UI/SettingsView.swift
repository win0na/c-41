#if canImport(SwiftUI)
import C41Engine
import SwiftUI

public struct SettingsView: View {
    public init() {}

    public var body: some View {
        NavigationStack {
            List {
                Section("About") {
                    LabeledContent("Version", value: EngineInfo.version)
                    LabeledContent("Engine", value: "LightCraft")
                }
            }
            .navigationTitle("Settings")
        }
    }
}
#endif
