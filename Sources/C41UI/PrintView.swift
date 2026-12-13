#if canImport(SwiftUI)
import C41Library
import SwiftUI

public struct PrintView: View {
    @State private var paper: PaperSize = .a4

    public init() {}

    public var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    Picker("Paper", selection: $paper) {
                        ForEach(PaperSize.allCases) { size in
                            Text(size.title).tag(size)
                        }
                    }
                    .pickerStyle(.segmented)

                    sheet

                    VStack(alignment: .leading, spacing: 4) {
                        Text("No Contact Sheets")
                            .font(.headline)
                        Text("Import a roll in Library to fill these frames.")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                }
                .padding(20)
            }
            .navigationTitle("Print")
        }
    }

    private var sheet: some View {
        let layout = ContactSheetLayout(paper: paper, frames: 36)
        let aspect = paper.millimeters.width / paper.millimeters.height
        return VStack(spacing: 6) {
            RoundedRectangle(cornerRadius: 4)
                .fill(.white)
                .aspectRatio(aspect, contentMode: .fit)
                .overlay {
                    GeometryReader { geometry in
                        let gap: CGFloat = 3
                        let columns = CGFloat(layout.columns)
                        let rows = CGFloat(layout.rows)
                        let width = (geometry.size.width - gap * (columns + 1)) / columns
                        let height = (geometry.size.height - gap * (rows + 1)) / rows
                        ForEach(0..<layout.columns * layout.rows, id: \.self) { index in
                            let column = index % layout.columns
                            let row = index / layout.columns
                            RoundedRectangle(cornerRadius: 1)
                                .fill(Color(white: 0.22))
                                .frame(width: max(width, 1), height: max(height, 1))
                                .position(
                                    x: gap + width / 2 + CGFloat(column) * (width + gap),
                                    y: gap + height / 2 + CGFloat(row) * (height + gap)
                                )
                        }
                    }
                    .padding(10)
                }
            Text(
                "\(layout.pages) page · \(layout.columns) × \(layout.rows) frames"
            )
            .font(.caption)
            .foregroundStyle(.secondary)
        }
    }
}
#endif
