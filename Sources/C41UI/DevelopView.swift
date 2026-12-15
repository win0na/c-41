#if canImport(SwiftUI)
import C41Engine
import C41Library
import Foundation
import SwiftUI

enum DevelopTool: String, CaseIterable, Identifiable {
    case invert = "Invert"
    case tone = "Tone"
    case color = "Color"
    case detail = "Detail"
    case crop = "Crop"

    var id: String { rawValue }

    var systemImage: String {
        switch self {
        case .invert: "circle.lefthalf.filled"
        case .tone: "slider.horizontal.3"
        case .color: "paintpalette"
        case .detail: "wand.and.rays"
        case .crop: "crop"
        }
    }
}

private struct PreviewRequest: Equatable {
    let settings: DevelopSettings
    let showsFullFrame: Bool
}

struct DevelopSettings: Equatable {
    var inversion = true
    var exposure = 0.0
    var contrast = 0.0
    var saturation = 0.0
    var grain = 0.0
    var vignette = 0.0
    var sharpen = 0.0
    var sharpenMask = 0.0
    var halation = 0.0
    var noise = 0.0
    var curve = 0.0
    var monochrome = false
    var mixRed = 0.0
    var mixGreen = 0.0
    var proof = EngineProof.none
    var outputSharpen = 0.0
    var cropLeft = 0.0
    var cropTop = 0.0
    var cropRight = 0.0
    var cropBottom = 0.0
    var rotation = 0
    var flip = false
    var straighten = 0.0
    var shadowTint = 0.0
    var highlightTint = 0.0
    var longEdge = 0
    var heals: [EngineHealSpot] = []
}

public struct DevelopView: View {
    @Environment(\.dismiss) private var dismiss
    private let scan: Data
    private let caption: String
    private let onSave: ((ScanMetadata) -> Void)?
    private let showsDone: Bool
    @State private var film: ScanMetadata
    @State private var saved = false
    @State private var settings: DevelopSettings
    @State private var frame = 0
    @State private var tool: DevelopTool = .tone
    @State private var image: CGImage?
    @State private var preview: EnginePreview?
    @State private var dust: [EngineDustSpot] = []
    @State private var dustThreshold = 0.08
    @State private var exported: String?
    @State private var showsSheet = false
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var undoStack: [DevelopSettings] = []
    @State private var redoStack: [DevelopSettings] = []
    @State private var editStart: DevelopSettings?
    @ScaledMetric(relativeTo: .body) private var compactFilmstrip: CGFloat = 72
    @ScaledMetric(relativeTo: .body) private var regularFilmstrip: CGFloat = 92
    @ScaledMetric(relativeTo: .body) private var inspectorSide: CGFloat = 300
    @ScaledMetric(relativeTo: .body) private var inspectorBottom: CGFloat = 300
    @ScaledMetric(relativeTo: .body) private var toolTile: CGFloat = 44

    public init(
        scan: Data? = nil,
        caption: String = "Sample scan",
        metadata: ScanMetadata = ScanMetadata(),
        showsDone: Bool = false,
        onSave: ((ScanMetadata) -> Void)? = nil
    ) {
        self.scan = scan ?? SampleScan.data
        self.caption = caption
        self.showsDone = showsDone
        self.onSave = onSave
        _film = State(initialValue: metadata)
        _settings = State(initialValue: DevelopDefaults.settings())
    }

    public var body: some View {
        NavigationStack {
            layout
                .background(Theme.canvas)
                .navigationTitle("Develop")
                .navigationBarTitleDisplayMode(
                    sizeClass == .compact ? .inline : .large
                )
                .toolbar {
                    if showsDone {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Done") { dismiss() }
                        }
                    }
                    ToolbarItemGroup(placement: .secondaryAction) {
                        Button("Undo", systemImage: "arrow.uturn.backward") {
                            undo()
                        }
                        .keyboardShortcut("z", modifiers: .command)
                        .disabled(undoStack.isEmpty)
                        Button("Redo", systemImage: "arrow.uturn.forward") {
                            redo()
                        }
                        .keyboardShortcut("z", modifiers: [.command, .shift])
                        .disabled(redoStack.isEmpty)
                        Button("Contact sheet", systemImage: "rectangle.grid.3x2") {
                            showsSheet = true
                        }
                        .keyboardShortcut("p", modifiers: .command)
                    }
                    ToolbarItem(placement: .primaryAction) {
                        Menu("Export", systemImage: "square.and.arrow.up") {
                            Button("16-bit TIFF") { export(as: .tiff) }
                            Button("sRGB JPEG") { export(as: .jpeg) }
                        }
                        .keyboardShortcut("e", modifiers: .command)
                    }
                }
                .sheet(isPresented: $showsSheet) {
                    NavigationStack {
                        ContactSheetView()
                            .toolbar {
                                ToolbarItem(placement: .confirmationAction) {
                                    Button("Done") { showsSheet = false }
                                }
                            }
                    }
                }
                .task(
                    id: PreviewRequest(
                        settings: settings,
                        showsFullFrame: tool == .crop
                    )
                ) {
                    let values = settings
                    let fullFrame = tool == .crop
                    let preview: EnginePreview? = await Task.detached(
                        priority: .userInitiated
                    ) { () -> EnginePreview? in
                        guard
                            let base = try? EngineDevelop.preview(
                                scan: scan,
                                exposure: values.exposure,
                                contrast: values.contrast,
                                saturation: values.saturation,
                                monochrome: values.monochrome,
                                invert: values.inversion,
                                grain: values.grain,
                                vignette: values.vignette,
                                sharpen: values.sharpen,
                                mask: values.sharpenMask,
                                halation: values.halation,
                                noise: values.noise,
                                curve: values.curve,
                                proof: values.proof,
                                mixRed: values.mixRed,
                                mixGreen: values.mixGreen,
                                cropLeft: fullFrame ? 0 : values.cropLeft,
                                cropTop: fullFrame ? 0 : values.cropTop,
                                cropRight: fullFrame ? 0 : values.cropRight,
                                cropBottom: fullFrame ? 0 : values.cropBottom,
                                rotation: UInt32(values.rotation),
                                flip: values.flip,
                                straighten: values.straighten,
                                shadowTint: values.shadowTint,
                                highlightTint: values.highlightTint
                            )
                        else { return nil }
                        return values.heals.isEmpty || fullFrame
                            ? base
                            : EngineDevelop.heal(base, heals: values.heals)
                    }.value
                    self.preview = preview
                    image = preview?.makeImage()
                    dust = []
                }
        }
    }

    @ViewBuilder
    private var layout: some View {
        if sizeClass == .compact {
            VStack(spacing: 0) {
                canvas
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                Divider()
                filmstrip
                    .frame(height: compactFilmstrip)
                    .background(Theme.strip)
                Divider()
                inspector
                    .frame(height: inspectorBottom)
            }
        } else {
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    canvas
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    Divider()
                    filmstrip
                        .frame(height: regularFilmstrip)
                        .background(Theme.strip)
                }
                Divider()
                inspector
                    .frame(width: inspectorSide)
            }
        }
    }

    private var canvas: some View {
        ZStack {
            Theme.canvas
            Group {
                if let image {
                    Image(decorative: image, scale: 1)
                        .resizable()
                        .scaledToFit()
                        .overlay {
                            GeometryReader { proxy in
                                ZStack(alignment: .topLeading) {
                                    if tool == .crop {
                                        cropOverlay(size: proxy.size)
                                    }
                                    if tool == .detail && !dust.isEmpty {
                                        dustMarkers(size: proxy.size)
                                    }
                                }
                            }
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                        }
                } else {
                    RoundedRectangle(cornerRadius: 6)
                        .fill(Color(white: 0.2))
                }
            }
            .overlay(alignment: .bottomLeading) {
                Text(caption)
                    .font(.caption)
                    .foregroundStyle(.white)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .padding(6)
                    .background(.black.opacity(0.5), in: .rect(cornerRadius: 4))
                    .padding(10)
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 24)
            .padding(.top, sizeClass == .compact ? 60 : 24)
        }
        .overlay(alignment: .top) {
            toolStrip.padding(.top, 14)
        }
    }

    private var toolStrip: some View {
        HStack(spacing: 4) {
            ForEach(DevelopTool.allCases) { item in
                Button {
                    tool = item
                } label: {
                    Label(item.rawValue, systemImage: item.systemImage)
                        .labelStyle(.iconOnly)
                        .frame(width: toolTile, height: toolTile)
                        .background(
                            tool == item ? Theme.accent.opacity(0.25) : .clear,
                            in: RoundedRectangle(cornerRadius: 6)
                        )
                }
                .buttonStyle(.plain)
                .accessibilityLabel(item.rawValue)
                .accessibilityAddTraits(tool == item ? [.isSelected] : [])
            }
        }
        .padding(6)
        .background(.regularMaterial, in: Capsule())
    }

    private var filmstrip: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 10) {
                ForEach(0..<3, id: \.self) { index in
                    Button {
                        frame = index
                    } label: {
                        RoundedRectangle(cornerRadius: 4)
                            .fill(Color(white: 0.22 + Double(index) * 0.12))
                            .frame(width: 76, height: 50)
                            .overlay {
                                Text("\(index + 1)")
                                    .font(.caption2)
                                    .foregroundStyle(.white.opacity(0.8))
                            }
                            .overlay {
                                RoundedRectangle(cornerRadius: 4)
                                    .strokeBorder(
                                        index == frame ? Theme.accent : .clear,
                                        lineWidth: 2
                                    )
                            }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Frame \(index + 1)")
                    .accessibilityAddTraits(index == frame ? [.isSelected] : [])
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
        }
    }

    private var inspector: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                switch tool {
                case .invert:
                    Toggle("Invert negative", isOn: $settings.inversion)
                case .tone:
                    Text("Tone")
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    slider("Exposure", $settings.exposure, -5...5, unit: " EV")
                    percentSlider("Contrast", $settings.contrast, -100...100)
                    percentSlider("Curve", $settings.curve, -100...100)
                    percentSlider("Vignette", $settings.vignette, 0...100)
                case .color:
                    Text("Color")
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    percentSlider("Saturation", $settings.saturation, -100...100)
                    percentSlider("Shadows", $settings.shadowTint, -100...100)
                    percentSlider("Highlights", $settings.highlightTint, -100...100)
                    Toggle("Monochrome", isOn: $settings.monochrome)
                    if settings.monochrome {
                        percentSlider("Red mix", $settings.mixRed, 0...100)
                        percentSlider("Green mix", $settings.mixGreen, 0...100)
                    }
                    LabeledContent("Soft proof") {
                        Picker("Soft proof", selection: $settings.proof) {
                            Text("Off").tag(EngineProof.none)
                            Text("sRGB").tag(EngineProof.srgb)
                            Text("Adobe RGB").tag(EngineProof.adobeRgb)
                            Text("ProPhoto").tag(EngineProof.proPhoto)
                        }
                        .labelsHidden()
                        .accessibilityIdentifier("softProof")
                    }
                case .detail:
                    Text("Film")
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    TextField("Stock", text: $film.filmStock)
                    TextField("ISO", value: $film.iso, format: .number)
                    TextField("Camera", text: $film.camera)
                    TextField("Notes", text: $film.notes, axis: .vertical)
                    if let onSave {
                        Button("Save Sidecar") {
                            onSave(film)
                            saved = true
                        }
                        if saved {
                            Text("Saved")
                                .font(.caption)
                                .foregroundStyle(Theme.accent)
                        }
                    }
                    Divider()
                    percentSlider("Sharpen", $settings.sharpen, 0...100)
                    percentSlider("Sharpen mask", $settings.sharpenMask, 0...100)
                    percentSlider("Grain", $settings.grain, 0...100)
                    percentSlider("Halation", $settings.halation, 0...100)
                    percentSlider("Noise", $settings.noise, 0...100)
                    percentSlider("Output sharpen", $settings.outputSharpen, 0...100)
                    LabeledContent("Long edge") {
                        Picker("Long edge", selection: $settings.longEdge) {
                            Text("Original").tag(0)
                            Text("2048 px").tag(2048)
                            Text("3072 px").tag(3072)
                            Text("4096 px").tag(4096)
                        }
                        .labelsHidden()
                        .accessibilityIdentifier("longEdge")
                    }
                    Text("Dust")
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    HStack {
                        Text("Threshold")
                        Spacer()
                        Text(dustThreshold, format: .number.precision(.fractionLength(2)))
                            .monospacedDigit()
                            .foregroundStyle(.secondary)
                    }
                    .font(.subheadline)
                    Slider(value: $dustThreshold, in: 0.02...0.30)
                        .accessibilityLabel("Dust threshold")
                    if !settings.heals.isEmpty {
                        HStack {
                            Text(healSummary)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Spacer()
                            Button("Clear") {
                                let before = settings
                                settings.heals = []
                                record(before)
                            }
                            .accessibilityLabel("Clear heals")
                        }
                    }
                    if dust.isEmpty {
                        Button("Detect Dust") { detectDust() }
                    } else {
                        Text(dust.count == 1 ? "1 spot" : "\(dust.count) spots")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Button("Heal All") { healAll() }
                        ForEach(Array(dust.enumerated()), id: \.offset) {
                            index, spot in
                            HStack {
                                Text("(\(spot.x), \(spot.y))")
                                    .monospacedDigit()
                                Spacer()
                                Button("Accept") {
                                    if index < dust.count {
                                        dust.remove(at: index)
                                    }
                                }
                            }
                            .font(.subheadline)
                        }
                    }
                case .crop:
                    Text("Crop")
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    percentSlider("Left", $settings.cropLeft, 0...40)
                    percentSlider("Top", $settings.cropTop, 0...40)
                    percentSlider("Right", $settings.cropRight, 0...40)
                    percentSlider("Bottom", $settings.cropBottom, 0...40)
                    LabeledContent("Rotate") {
                        Picker("Rotate", selection: $settings.rotation) {
                            Text("0°").tag(0)
                            Text("90°").tag(1)
                            Text("180°").tag(2)
                            Text("270°").tag(3)
                        }
                        .labelsHidden()
                        .accessibilityIdentifier("rotation")
                    }
                    slider("Straighten", $settings.straighten, -45...45, unit: "°")
                    Toggle("Flip", isOn: $settings.flip)
                }
            }
            .padding(20)
            if let exported {
                Text(exported)
                    .font(.caption)
                    .foregroundStyle(Theme.accent)
                    .padding(.bottom, 12)
            }
        }
        // The panel stops at the content edge: bleeding into the safe area made
        // the navigation bar look like a continuation of the sidebar.
        .background(Theme.panel, ignoresSafeAreaEdges: [])
    }

    private var healSummary: String {
        settings.heals.count == 1 ? "1 heal" : "\(settings.heals.count) heals"
    }

    private func cropOverlay(size: CGSize) -> some View {
        let left = size.width * CGFloat(settings.cropLeft / 100)
        let right = size.width * CGFloat(settings.cropRight / 100)
        let top = size.height * CGFloat(settings.cropTop / 100)
        let bottom = size.height * CGFloat(settings.cropBottom / 100)
        let width = max(size.width - left - right, 0)
        let height = max(size.height - top - bottom, 0)
        let rect = CGRect(x: left, y: top, width: width, height: height)
        return ZStack(alignment: .topLeading) {
            Path { path in
                path.addRect(CGRect(origin: .zero, size: size))
                path.addRect(rect)
            }
            .fill(Color.black.opacity(0.45), style: FillStyle(eoFill: true))
            Rectangle()
                .strokeBorder(Color.white, lineWidth: 1.5)
                .frame(width: rect.width, height: rect.height)
                .offset(x: rect.minX, y: rect.minY)
        }
    }

    private func dustMarkers(size: CGSize) -> some View {
        let frameWidth = CGFloat(max(preview?.width ?? 1, 1))
        let frameHeight = CGFloat(max(preview?.height ?? 1, 1))
        return ForEach(Array(dust.enumerated()), id: \.offset) { _, spot in
            let radius =
                max(
                    CGFloat(spot.radius) / frameWidth * size.width + 6,
                    8
                )
            Circle()
                .strokeBorder(Color.white, lineWidth: 2)
                .background(
                    Circle().strokeBorder(Theme.accent, lineWidth: 1)
                )
                .frame(width: radius * 2, height: radius * 2)
                .position(
                    x: CGFloat(spot.x) / frameWidth * size.width,
                    y: CGFloat(spot.y) / frameHeight * size.height
                )
        }
    }

    private func detectDust() {
        guard let preview else { return }
        dust = EngineDevelop.dust(preview, threshold: Float(dustThreshold))
    }

    private func healAll() {
        guard let preview, !dust.isEmpty else { return }
        let frameWidth = Double(max(preview.width, 1))
        let frameHeight = Double(max(preview.height, 1))
        let added = dust.map { spot in
            EngineHealSpot(
                x: Double(spot.x) / frameWidth,
                y: Double(spot.y) / frameHeight,
                radius: Double(spot.radius) / frameWidth
            )
        }
        let before = settings
        settings.heals.append(contentsOf: added)
        dust = []
        record(before)
    }

    private func record(_ before: DevelopSettings) {
        guard before != settings else { return }
        undoStack.append(before)
        redoStack.removeAll()
    }

    private func undo() {
        guard let last = undoStack.popLast() else { return }
        redoStack.append(settings)
        settings = last
    }

    private func redo() {
        guard let next = redoStack.popLast() else { return }
        undoStack.append(settings)
        settings = next
    }

    private func export(as format: EngineDevelop.EngineExport) {
        let values = settings
        Task {
            let data = await Task.detached(priority: .userInitiated) {
                try? EngineDevelop.export(
                    scan: scan,
                    exposure: values.exposure,
                    contrast: values.contrast,
                    saturation: values.saturation,
                    monochrome: values.monochrome,
                    invert: values.inversion,
                    grain: values.grain,
                    vignette: values.vignette,
                    sharpen: values.sharpen,
                    mask: values.sharpenMask,
                    halation: values.halation,
                    noise: values.noise,
                    curve: values.curve,
                    mixRed: values.mixRed,
                    mixGreen: values.mixGreen,
                    outputSharpen: values.outputSharpen,
                    cropLeft: values.cropLeft,
                    cropTop: values.cropTop,
                    cropRight: values.cropRight,
                    cropBottom: values.cropBottom,
                    rotation: UInt32(values.rotation),
                    flip: values.flip,
                    straighten: values.straighten,
                    shadowTint: values.shadowTint,
                    highlightTint: values.highlightTint,
                    longEdge: UInt32(values.longEdge),
                    heals: values.heals,
                    format: format
                )
            }.value
            guard let data else { return }
            let name = format == .tiff ? "C-41-export.tiff" : "C-41-export.jpg"
            let url = FileManager.default.temporaryDirectory
                .appendingPathComponent(name)
            try? data.write(to: url)
            exported = format == .tiff ? "Exported 16-bit TIFF" : "Exported sRGB JPEG"
        }
    }

    private func percentSlider(
        _ title: String,
        _ value: Binding<Double>,
        _ range: ClosedRange<Double>
    ) -> some View {
        slider(title, value, range, unit: "%")
    }

    private func slider(
        _ title: String,
        _ value: Binding<Double>,
        _ range: ClosedRange<Double>,
        unit: String
    ) -> some View {
        let readout =
            value.wrappedValue.formatted(.number.precision(.fractionLength(1)))
            + unit
        return VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                Spacer()
                Text(readout)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
            }
            .font(.subheadline)
            Slider(
                value: value,
                in: range,
                onEditingChanged: { editing in
                    if editing {
                        editStart = settings
                    } else if let before = editStart {
                        record(before)
                        editStart = nil
                    }
                }
            )
            .accessibilityLabel(title)
            .accessibilityValue(readout)
        }
    }
}

#Preview {
    DevelopView()
}
#endif
