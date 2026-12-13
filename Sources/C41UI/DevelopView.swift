#if canImport(SwiftUI)
import C41Engine
import C41Library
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
}

public struct DevelopView: View {
    @Environment(\.dismiss) private var dismiss
    private let scan: Data
    private let caption: String
    private let metadata: ScanMetadata
    private let showsDone: Bool
    @State private var settings = DevelopSettings()
    @State private var frame = 0
    @State private var tool: DevelopTool = .tone
    @State private var image: CGImage?
    @State private var exported = false

    public init(
        scan: Data? = nil,
        caption: String = "Sample scan",
        metadata: ScanMetadata = ScanMetadata(),
        showsDone: Bool = false
    ) {
        self.scan = scan ?? SampleScan.data
        self.caption = caption
        self.metadata = metadata
        self.showsDone = showsDone
    }

    public var body: some View {
        NavigationStack {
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
            .background(Theme.canvas)
            .navigationTitle("Develop")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if showsDone {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Done") { dismiss() }
                    }
                }
                ToolbarItem(placement: .primaryAction) {
                    Button("Export TIFF") {
                        export()
                    }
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
                        monochrome: false
                    )
                }.value
                image = preview?.makeImage()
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
                case .colour:
                    Text("Colour")
                        .font(.headline)
                    slider("Saturation", value: $settings.saturation, range: -100...100)
                case .detail:
                    Text("Film")
                        .font(.headline)
                    if metadata == ScanMetadata() {
                        Text("No sidecar fields.")
                            .foregroundStyle(.secondary)
                    } else {
                        if !metadata.filmStock.isEmpty {
                            labeled("Stock", metadata.filmStock)
                        }
                        if let iso = metadata.iso {
                            labeled("ISO", "\(iso)")
                        }
                        if !metadata.camera.isEmpty {
                            labeled("Camera", metadata.camera)
                        }
                        if !metadata.notes.isEmpty {
                            Text(metadata.notes)
                                .font(.subheadline)
                        }
                    }
                case .crop:
                    Text(tool.rawValue)
                        .font(.headline)
                    Text("Controls arrive with the engine.")
                        .foregroundStyle(.secondary)
                }
            }
            .padding(20)
            if exported {
                Text("Exported 16-bit TIFF")
                    .font(.caption)
                    .foregroundStyle(Theme.accent)
                    .padding(.bottom, 12)
            }
        }
        .background(Color(white: 0.11))
    }

    private func export() {
        let values = settings
        Task {
            let data = await Task.detached(priority: .userInitiated) {
                try? EngineDevelop.tiff(
                    scan: scan,
                    exposure: values.exposure,
                    contrast: values.contrast,
                    saturation: values.saturation,
                    monochrome: false
                )
            }.value
            guard let data else { return }
            let url = FileManager.default.temporaryDirectory
                .appendingPathComponent("c41-export.tiff")
            try? data.write(to: url)
            exported = true
        }
    }

    private func labeled(_ title: String, _ value: String) -> some View {
        HStack {
            Text(title)
                .foregroundStyle(.secondary)
            Spacer()
            Text(value)
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
        }
        .font(.subheadline)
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
            Slider(value: value, in: range)
                .accessibilityLabel(title)
        }
    }
}

#Preview {
    DevelopView()
}
#endif
