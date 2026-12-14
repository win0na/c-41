#if canImport(SwiftUI)
import C41Engine
import C41Library
import Foundation
import SwiftUI

public struct PrintView: View {
    @State private var catalog: Catalog?
    @State private var rolls: [ScanStack] = []
    @State private var selectedRoll: String?
    @State private var paper: PaperSize = .a4
    @State private var marginMM: Double = 10
    @State private var profile: EngineProfile = .srgb
    @State private var pdf: URL?
    @State private var isExporting = false
    @State private var message: String?

    public init() {}

    public var body: some View {
        NavigationStack {
            Group {
                if rolls.isEmpty {
                    empty
                } else {
                    settings
                }
            }
            .navigationTitle("Print")
            .toolbar {
                if stack != nil {
                    ToolbarItem(placement: .primaryAction) {
                        Button("Export PDF", systemImage: "arrow.down.document") {
                            export()
                        }
                        .keyboardShortcut("p", modifiers: .command)
                        .disabled(isExporting)
                    }
                }
                ToolbarItem(placement: .secondaryAction) {
                    if let pdf {
                        ShareLink(item: pdf) {
                            Label("Share PDF", systemImage: "doc.richtext")
                        }
                    }
                }
            }
        }
        .task { load() }
    }

    private var empty: some View {
        ContentUnavailableView {
            Label("No Contact Sheets", systemImage: "rectangle.grid.3x2")
        } description: {
            Text("Import a roll in Library to fill these frames.")
        }
    }

    private var settings: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                rollPicker
                paperPicker
                VStack(alignment: .leading, spacing: 8) {
                    Stepper(
                        "Margin: \(Int(marginMM)) mm",
                        value: $marginMM,
                        in: 5...30
                    )
                    Picker("Output profile", selection: $profile) {
                        ForEach(EngineProfile.allCases) { choice in
                            Text(choice.title).tag(choice)
                        }
                    }
                }
                sheet
                summary
                if let message {
                    Text(message)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(20)
        }
    }

    @ViewBuilder
    private var rollPicker: some View {
        if rolls.count > 1 {
            Picker("Roll", selection: rollSelection) {
                ForEach(Array(rolls.enumerated()), id: \.element.id) { entry in
                    Text(rollTitle(entry.element, index: entry.offset))
                        .tag(entry.element.id)
                }
            }
        } else if let stack {
            Text(rollTitle(stack, index: 0))
                .font(.headline)
        }
    }

    private var paperPicker: some View {
        Picker("Paper", selection: $paper) {
            ForEach(PaperSize.allCases) { size in
                Text(size.title).tag(size)
            }
        }
        .pickerStyle(.segmented)
    }

    private var sheet: some View {
        let grid = sheetLayout
        let aspect = paper.millimeters.width / paper.millimeters.height
        return RoundedRectangle(cornerRadius: 4)
            .fill(.white)
            .aspectRatio(aspect, contentMode: .fit)
            .overlay {
                GeometryReader { geometry in
                    let gap: CGFloat = 3
                    let columns = CGFloat(grid.columns)
                    let rows = CGFloat(grid.rows)
                    let width = (geometry.size.width - gap * (columns + 1)) / columns
                    let height = (geometry.size.height - gap * (rows + 1)) / rows
                    ForEach(0..<grid.columns * grid.rows, id: \.self) { index in
                        let column = index % grid.columns
                        let row = index / grid.columns
                        RoundedRectangle(cornerRadius: 1)
                            .fill(Color(white: 0.22))
                            .overlay {
                                if index < frameCount {
                                    Text(String(format: "%02d", index + 1))
                                        .font(.system(size: 7))
                                        .foregroundStyle(.white.opacity(0.7))
                                }
                            }
                            .frame(width: max(width, 1), height: max(height, 1))
                            .position(
                                x: gap + width / 2 + CGFloat(column) * (width + gap),
                                y: gap + height / 2 + CGFloat(row) * (height + gap)
                            )
                    }
                }
                .padding(10)
                .environment(\.colorScheme, .light)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(
                "Contact sheet preview, \(grid.columns) by \(grid.rows) frames"
            )
    }

    private var summary: some View {
        let grid = sheetLayout
        let pages = grid.pages == 1 ? "1 page" : "\(grid.pages) pages"
        let frames = frameCount == 1 ? "1 frame" : "\(frameCount) frames"
        return VStack(alignment: .leading, spacing: 4) {
            Text("\(frames) · \(pages) · \(grid.columns) × \(grid.rows)")
                .font(.headline)
            Text("\(paper.title) · \(Int(marginMM)) mm margin · \(profile.title)")
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
    }

    private var stack: ScanStack? {
        if let selectedRoll, let match = rolls.first(where: { $0.id == selectedRoll }) {
            return match
        }
        return rolls.first
    }

    private var frameCount: Int {
        stack?.scans.count ?? 0
    }

    private var sheetLayout: ContactSheetLayout {
        ContactSheetLayout(
            paper: paper,
            frames: max(frameCount, 1),
            marginMM: marginMM
        )
    }

    private var rollSelection: Binding<String> {
        Binding(
            get: { stack?.id ?? "" },
            set: { selectedRoll = $0 }
        )
    }

    private func rollTitle(_ roll: ScanStack, index: Int) -> String {
        if let stock = roll.scans.first(where: { !$0.filmStock.isEmpty })?.filmStock {
            return stock
        }
        return "Roll \(index + 1)"
    }

    private func load() {
        do {
            let opened = try catalog ?? makeCatalog()
            catalog = opened
            rolls = try opened.stacks()
            let missing = !rolls.contains { $0.id == selectedRoll }
            if missing {
                selectedRoll = rolls.first?.id
            }
        } catch {
            message = "The catalog could not be opened."
        }
    }

    private func makeCatalog() throws -> Catalog {
        let directory = try FileManager.default.url(
            for: .applicationSupportDirectory,
            in: .userDomainMask,
            appropriateFor: nil,
            create: true
        )
        return try Catalog(
            url: directory.appendingPathComponent("catalog.sqlite")
        )
    }

    private func export() {
        guard let stack, !isExporting else { return }
        let scans = stack.scans
        let frames = scans.count == 1 ? "frame" : "frames"
        let captions = scans.enumerated().map { index, scan in
            let name = String(scan.name.prefix(12))
            return String(format: "%02d", index + 1) + " " + name
        }
        let title = rollTitle(stack, index: 0)
        let paper = self.paper
        let marginMM = self.marginMM
        let profile = self.profile
        isExporting = true
        message = "Rendering \(scans.count) \(frames)…"
        Task { @MainActor in
            let thumbnails = await Task.detached(priority: .userInitiated) {
                scans.map { PrintThumbnail.make(from: $0) }
            }.value
            let intent = ContactSheetPDF.OutputIntent(
                name: profile.title,
                icc: profile.iccData
            )
            let data = ContactSheetPDF.data(
                paper: paper,
                captions: captions,
                title: title,
                marginMM: marginMM,
                thumbnails: thumbnails,
                outputIntent: intent
            )
            let url = FileManager.default.temporaryDirectory
                .appendingPathComponent("C-41-contact-sheet.pdf")
            do {
                try data.write(to: url)
                pdf = url
                message = "Wrote \(captions.count) \(frames) to C-41-contact-sheet.pdf."
            } catch {
                pdf = nil
                message = "The PDF could not be written."
            }
            isExporting = false
        }
    }
}
#endif
