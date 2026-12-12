#if canImport(SwiftUI)
import SwiftUI

public struct PrintView: View {
    public init() {}

    public var body: some View {
        NavigationStack {
            ContentUnavailableView {
                Label("No Contact Sheets", systemImage: "rectangle.grid.3x2")
            } description: {
                Text("A roll becomes a contact sheet here.")
            }
            .navigationTitle("Print")
        }
    }
}
#endif
