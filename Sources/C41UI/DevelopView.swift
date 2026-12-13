#if canImport(SwiftUI)
import C41Engine
import C41Library
import Foundation
import SwiftUI

enum DevelopTool: String, CaseIterable, Identifiable {
    case invert = "Invert"
    case tone = "Tone"
    case colour = "Colour"
    case detail = "Detail"
    case crop = "Crop"

    var id: String { rawValue }

    var systemImage: String {
        switch self {
        case .invert: "circle.lefthalf.filled"
        case .tone: "slider.horizontal.3"
        case .colour: "paintpalette"
        case .detail: "wand.and.rays"
        case .crop: "crop"
        }
    }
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
}

public struct DevelopView: View {
    @Environment(\.dismiss) private var dismiss
    private let scan: Data
    private let caption: String
    private let onSave: ((ScanMetadata) -> Void)?
    private let showsDone: Bool
    @State private var film: ScanMetadata
    @State private var saved = false
    @State private var settings = DevelopSettings()
    @State private var frame = 0
    @State private var tool: DevelopTool = .tone
    @State private var image: CGImage?
    @State private var preview: EnginePreview?
    @State private var dust: [EngineDustSpot] = []
    @State private var dustThreshold = 0.08
    @State private var exported: String?
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var undoStack: [DevelopSettings] = []
    @State private var redoStack: [DevelopSettings] = []
    @State private var editStart: DevelopSettings?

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
    }

    public var body: some View {
        NavigationStack {
            layout
                .background(Theme.canvas)
                .navigationTitle("Develop")
                .navigationBarTitleDisplayMode(.inline)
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
                    }
                    ToolbarItem(placement: .primaryAction) {
                        Menu("Export", systemImage: "square.and.arrow.up") {
                            Button("16-bit TIFF") { export(as: .tiff) }
                            Button("sRGB JPEG") { export(as: .jpeg) }
                        }
                        .keyboardShortcut("e", modifiers: .command)
                    }
                }
                .task(id: settings) {
                    let values = settings
                    let preview = await Task.detached(priority: .userInitiated) {
                        try? EngineDevelop.preview(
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
                            cropLeft: values.cropLeft,
                            cropTop: values.cropTop,
                            cropRight: values.cropRight,
                            cropBottom: values.cropBottom,
                            rotation: UInt32(values.rotation),
                            flip: values.flip,
                            straighten: values.straighten,
                            shadowTint: values.shadowTint,
                            highlightTint: values.highlightTint
                        )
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
                    .frame(height: 72)
                Divider()
                inspector
                    .frame(height: 250)
            }
        } else {
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    canvas
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    Divider()
                    filmstrip
                        .frame(height: 92)
                }
                Divider()
                inspector
                    .frame(width: 300)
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
                } else {
                    RoundedRectangle(cornerRadius: 6)
                        .fill(Color(white: 0.2))
                }
            }
            .overlay(alignment: .bottomLeading) {
                Text(caption)
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.9))
                    .padding(10)
            }
            .padding(24)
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
                        .frame(width: 36, height: 30)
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
        .background(Color.black.opacity(0.25))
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
                    slider("Exposure", value: $settings.exposure, range: -5...5)
                    slider("Contrast", value: $settings.contrast, range: -100...100)
                    slider("Curve", value: $settings.curve, range: -100...100)
                    slider("Vignette", value: $settings.vignette, range: 0...100)
                case .colour:
                    Text("Colour")
                        .font(.headline)
                    slider("Saturation", value: $settings.saturation, range: -100...100)
                    slider("Shadow tone", value: $settings.shadowTint, range: -100...100)
                    slider("Highlight tone", value: $settings.highlightTint, range: -100...100)
                    Toggle("Monochrome", isOn: $settings.monochrome)
                    if settings.monochrome {
                        slider("Red mix", value: $settings.mixRed, range: 0...100)
                        slider("Green mix", value: $settings.mixGreen, range: 0...100)
                    }
                    Picker("Soft proof", selection: $settings.proof) {
                        // The label is the menu title; the identifier is for tests.
                        Text("Off").tag(EngineProof.none)
                        Text("sRGB").tag(EngineProof.srgb)
                        Text("Adobe RGB").tag(EngineProof.adobeRgb)
                        Text("ProPhoto").tag(EngineProof.proPhoto)
                    }
                    .accessibilityIdentifier("softProof")
                case .detail:
                    Text("Film")
                        .font(.headline)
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
                    slider("Sharpen", value: $settings.sharpen, range: 0...100)
                    slider("Mask", value: $settings.sharpenMask, range: 0...100)
                    slider("Grain", value: $settings.grain, range: 0...100)
                    slider("Halation", value: $settings.halation, range: 0...100)
                    slider("Noise", value: $settings.noise, range: 0...100)
                    slider("Output sharpen", value: $settings.outputSharpen, range: 0...100)
                    Picker("Long edge", selection: $settings.longEdge) {
                        Text("Original").tag(0)
                        Text("2048").tag(2048)
                        Text("3072").tag(3072)
                        Text("4096").tag(4096)
                    }
                    .accessibilityIdentifier("longEdge")
                    Text("Dust")
                        .font(.headline)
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
                    if dust.isEmpty {
                        Button("Detect Dust") { detectDust() }
                    } else {
                        Text(dust.count == 1 ? "1 spot" : "\(dust.count) spots")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Button("Heal All") {
                            if let preview {
                                let healed = EngineDevelop.heal(preview, spots: dust)
                                self.preview = healed
                                image = healed.makeImage()
                                dust = []
                            }
                        }
                        ForEach(dust.indices, id: \.self) { index in
                            HStack {
                                Text("(\(dust[index].x), \(dust[index].y))")
                                    .monospacedDigit()
                                Spacer()
                                Button("Accept") {
                                    dust.remove(at: index)
                                }
                            }
                            .font(.subheadline)
                        }
                    }
                case .crop:
                    Text("Crop")
                        .font(.headline)
                    slider("Left", value: $settings.cropLeft, range: 0...40)
                    slider("Top", value: $settings.cropTop, range: 0...40)
                    slider("Right", value: $settings.cropRight, range: 0...40)
                    slider("Bottom", value: $settings.cropBottom, range: 0...40)
                    Picker("Rotate", selection: $settings.rotation) {
                        Text("0°").tag(0)
                        Text("90°").tag(1)
                        Text("180°").tag(2)
                        Text("270°").tag(3)
                    }
                    .accessibilityIdentifier("rotation")
                    slider("Straighten", value: $settings.straighten, range: -45...45)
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
        .background(Color(white: 0.11))
    }

    private func detectDust() {
        guard let preview else { return }
        dust = EngineDevelop.dust(preview, threshold: Float(dustThreshold))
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

    private func slider(
        _ title: String,
        value: Binding<Double>,
        range: ClosedRange<Double>
    ) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                Spacer()
                Text(value.wrappedValue, format: .number.precision(.fractionLength(1)))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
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
        }
    }
}

#Preview {
    DevelopView()
}
#endif
