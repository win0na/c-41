#if canImport(SwiftUI)
import C41Engine
import C41Library
import Foundation
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

struct ContactSheetView: View {
    @State private var catalog: Catalog?
    @State private var rolls: [ScanStack] = []
    @State private var selectedRoll: String?
    @State private var paper: PaperSize = .a4
    @State private var marginMM: Double = 10
    @State private var profile: EngineProfile = .srgb
    @State private var pdf: URL?
    @State private var isExporting = false
    @State private var message: String?
    @State private var failed = false
    @State private var error: String?
    @State private var images: [String: UIImage] = [:]

    init() {}

    var body: some View {
        Group {
            if let error {
                unavailable(error)
            } else if rolls.isEmpty {
                empty
            } else {
                settings
            }
        }
        .navigationTitle("Contact sheet")
        .toolbar {
            if stack != nil {
                ToolbarItem(placement: .primaryAction) {
                    Button("Export PDF", systemImage: "arrow.down.document") {
                        export()
                    }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
                    .disabled(isExporting)
                }
            }
            ToolbarItem(placement: .secondaryAction) {
                if let pdf {
                    ShareLink(item: pdf) {
                        Label("Share PDF", systemImage: "doc.richtext")
                    }
                    Button("Print", systemImage: "printer") { printPDF() }
                }
            }
        }
        .task { load() }
        .task(id: stack?.id) { await loadThumbnails() }
    }

    private var empty: some View {
        ContentUnavailableView {
            Label("No Rolls", systemImage: "rectangle.grid.3x2")
        } description: {
            Text("Import a roll in Library to build a contact sheet.")
        }
    }

    private func unavailable(_ text: String) -> some View {
        ContentUnavailableView {
            Label("Cannot Open the Catalog", systemImage: "exclamationmark.triangle")
        } description: {
            Text(text)
        } actions: {
            Button("Try Again") { load() }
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
                    LabeledContent("Output profile") {
                        Picker("Output profile", selection: $profile) {
                            ForEach(EngineProfile.allCases) { choice in
                                Text(choice.title).tag(choice)
                            }
                        }
                        .labelsHidden()
                    }
                }
                sheet
                summary
                status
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

    /// The sheet as the PDF lays it out: paper millimetres, the PDF's gutter and
    /// caption band, and only the frames that exist.
    private var sheet: some View {
        GeometryReader { geometry in
            let aspect = paper.millimeters.width / paper.millimeters.height
            let width = min(geometry.size.width, 700, 560 * aspect)
            proof(width: width)
                .frame(
                    maxWidth: .infinity,
                    maxHeight: .infinity,
                    alignment: .center
                )
        }
        .frame(height: 560)
    }

    private func proof(width: CGFloat) -> some View {
        let layout = sheetLayout
        let scale = width / paper.millimeters.width
        let margin = marginMM * scale
        let gutter = 4 * scale
        let frameWidth = layout.frame.widthMM * scale
        let frameHeight = layout.frame.heightMM * scale
        let caption = 8 * scale
        let picture = max(frameHeight - caption, 1)
        let height = paper.millimeters.height * scale
        let scans = stack?.scans ?? []
        return ZStack(alignment: .topLeading) {
            Rectangle().fill(.white)
            ForEach(0..<(layout.columns * layout.rows), id: \.self) { index in
                if index < frameCount {
                    frameCell(
                        index: index,
                        scan: index < scans.count ? scans[index] : nil,
                        width: frameWidth,
                        picture: picture,
                        caption: caption
                    )
                    .offset(
                        x: margin
                            + CGFloat(index % layout.columns) * (frameWidth + gutter),
                        y: margin
                            + CGFloat(index / layout.columns) * (frameHeight + gutter)
                    )
                }
            }
        }
        .frame(width: width, height: height, alignment: .topLeading)
        .clipShape(RoundedRectangle(cornerRadius: 3))
        .overlay {
            RoundedRectangle(cornerRadius: 3)
                .strokeBorder(Color.black.opacity(0.12))
        }
        .shadow(color: .black.opacity(0.16), radius: 10, y: 3)
        .environment(\.colorScheme, .light)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            "Contact sheet preview, \(layout.columns) by \(layout.rows) frames"
        )
    }

    private func frameCell(
        index: Int,
        scan: ScanRecord?,
        width: CGFloat,
        picture: CGFloat,
        caption: CGFloat
    ) -> some View {
        VStack(spacing: 0) {
            ZStack {
                if let scan, let image = images[scan.id] {
                    Image(uiImage: image)
                        .resizable()
                        .scaledToFill()
                } else {
                    Color(white: 0.93)
                }
            }
            .frame(width: width, height: picture)
            .clipped()
            Text(captionText(for: index, scan: scan))
                .font(.system(size: max(6, width * 0.075)))
                .foregroundStyle(.black.opacity(0.72))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(width: width, height: caption)
        }
    }

    private func captionText(for index: Int, scan: ScanRecord?) -> String {
        let number = String(format: "%02d", index + 1)
        let name = scan.map { String($0.name.prefix(12)) } ?? ""
        return name.isEmpty ? number : number + " " + name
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

    @ViewBuilder
    private var status: some View {
        if isExporting {
            let label = frameCount == 1 ? "1 frame" : "\(frameCount) frames"
            ProgressView("Rendering \(label)…")
        } else if let message {
            HStack(alignment: .firstTextBaseline) {
                Text(message)
                    .font(.footnote)
                    .foregroundStyle(failed ? Theme.accent : .secondary)
                Spacer()
                if let pdf {
                    ShareLink(item: pdf) {
                        Label("Share", systemImage: "square.and.arrow.up")
                    }
                    .font(.footnote)
                }
            }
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

    private func loadThumbnails() async {
        guard let scans = stack?.scans else { return }
        for scan in scans where images[scan.id] == nil {
            if let image = await ThumbnailStore.shared.image(
                for: scan,
                pixelSize: 480
            ) {
                images[scan.id] = image
            }
        }
    }

    private func load() {
        do {
            let opened = try catalog ?? makeCatalog()
            catalog = opened
            rolls = try opened.stacks()
            error = nil
            let missing = !rolls.contains { $0.id == selectedRoll }
            if missing {
                selectedRoll = rolls.first?.id
            }
        } catch {
            self.error = "The library could not be opened. \(error.localizedDescription)"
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
            captionText(for: index, scan: scan)
        }
        let title = rollTitle(stack, index: 0)
        let paper = self.paper
        let marginMM = self.marginMM
        let profile = self.profile
        isExporting = true
        failed = false
        message = nil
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
                message = "Exported \(captions.count) \(frames)."
            } catch {
                pdf = nil
                failed = true
                message = "The PDF could not be written. \(error.localizedDescription)"
            }
            isExporting = false
        }
    }

    #if canImport(UIKit)
    private func printPDF() {
        guard let pdf else { return }
        let info = UIPrintInfo(dictionary: nil)
        info.outputType = .general
        info.jobName = "C-41 contact sheet"
        let controller = UIPrintInteractionController.shared
        controller.printInfo = info
        controller.printingItem = pdf
        guard
            let scene = UIApplication.shared.connectedScenes
                .first(where: { $0 is UIWindowScene }) as? UIWindowScene,
            let root = scene.keyWindow?.rootViewController
        else { return }
        controller.present(from: root.view.bounds, in: root.view, animated: true)
    }
    #endif
}
#endif
