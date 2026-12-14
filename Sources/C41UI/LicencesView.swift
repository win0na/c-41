#if canImport(SwiftUI)
import SwiftUI

/// The licence text the app ships with, read from the bundled `NOTICE`.
struct LicencesView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text("LightCraft engine")
                    .font(.headline)
                Text(
                    "MIT or Apache-2.0, at your option. Decode, develop, and export run in LightCraft."
                )
                Text("GRDB")
                    .font(.headline)
                Text("MIT. The catalog is stored with GRDB.")
                Divider()
                Text(notice)
                    .font(.footnote)
            }
            .frame(maxWidth: 700, alignment: .leading)
            .padding(20)
        }
        .navigationTitle("Licences")
        .textSelection(.enabled)
    }

    private var notice: String {
        guard
            let url = Bundle.main.url(forResource: "NOTICE", withExtension: nil),
            let text = try? String(contentsOf: url, encoding: .utf8)
        else {
            return "The NOTICE file is not bundled."
        }
        return text
    }
}
#endif
