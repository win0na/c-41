#if canImport(SwiftUI)
import C41Engine
import SwiftUI

public struct SettingsView: View {
    @AppStorage(DevelopDefaults.invertKey) private var invert = true
    @AppStorage(DevelopDefaults.proofKey) private var proof = "none"
    @AppStorage(DevelopDefaults.longEdgeKey) private var longEdge = 0
    @State private var cleared = false

    public init() {}

    public var body: some View {
        NavigationStack {
            List {
                Section("About") {
                    LabeledContent("Version", value: Self.version)
                    LabeledContent("Engine", value: "LightCraft \(EngineInfo.version)")
                }
                Section("New develop sessions") {
                    Toggle("Invert negatives", isOn: $invert)
                    LabeledContent("Soft proof") {
                        Picker("Soft proof", selection: $proof) {
                            Text("Off").tag("none")
                            Text("sRGB").tag("srgb")
                            Text("Adobe RGB").tag("adobeRgb")
                            Text("ProPhoto").tag("proPhoto")
                        }
                        .labelsHidden()
                    }
                    LabeledContent("Long edge") {
                        Picker("Long edge", selection: $longEdge) {
                            Text("Original").tag(0)
                            Text("2048 px").tag(2048)
                            Text("3072 px").tag(3072)
                            Text("4096 px").tag(4096)
                        }
                        .labelsHidden()
                    }
                }
                Section("Storage") {
                    Button("Clear thumbnail cache") {
                        ThumbnailStore.shared.clear()
                        cleared = true
                    }
                    if cleared {
                        Text("Thumbnails are cleared. They come back as you browse.")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                Section("Legal") {
                    NavigationLink("Licences") {
                        LicencesView()
                    }
                    LabeledContent("Engine licence", value: "MIT or Apache-2.0")
                }
            }
            .navigationTitle("Settings")
        }
    }

    private static var version: String {
        let short =
            Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString")
            as? String ?? "—"
        let build =
            Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion")
            as? String ?? "—"
        return "\(short) (\(build))"
    }
}
#endif
