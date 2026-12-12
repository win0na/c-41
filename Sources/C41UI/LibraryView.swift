#if canImport(SwiftUI)
import SwiftUI

public struct LibraryView: View {
    public init() {}

    public var body: some View {
        NavigationStack {
            ContentUnavailableView {
                Label("No Scans", systemImage: "film.stack")
            } description: {
                Text("Your rolls appear here.")
            }
            .navigationTitle("Library")
        }
    }
}
#endif
