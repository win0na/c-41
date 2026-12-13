import Foundation

/// A paper size a contact sheet can be printed on.
public enum PaperSize: String, CaseIterable, Identifiable, Sendable {
    case a4
    case letter
    case thirteenByNineteen

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .a4: "A4"
        case .letter: "US Letter"
        case .thirteenByNineteen: "13 × 19 in"
        }
    }

    /// Width and height in millimetres, portrait.
    public var millimeters: (width: Double, height: Double) {
        switch self {
        case .a4: (210, 297)
        case .letter: (215.9, 279.4)
        case .thirteenByNineteen: (330.2, 482.6)
        }
    }
}

/// How many frames fit on a contact sheet page and how large each one is.
public struct ContactSheetLayout: Equatable, Sendable {
    public struct Frame: Equatable, Sendable {
        public let widthMM: Double
        public let heightMM: Double
    }

    public let columns: Int
    public let rows: Int
    public let pages: Int
    public let frame: Frame

    public init(
        paper: PaperSize,
        frames: Int,
        marginMM: Double = 10,
        gutterMM: Double = 4,
        captionMM: Double = 8,
        frameAspect: Double = 1.5
    ) {
        precondition(frames > 0, "a contact sheet needs at least one frame")
        let availableWidth = max(paper.millimeters.width - 2 * marginMM, 1)
        let availableHeight = max(paper.millimeters.height - 2 * marginMM, 1)
        var best: (columns: Int, rows: Int, pages: Int, frame: Frame)?

        for columns in 1...8 {
            let width = (availableWidth - Double(columns - 1) * gutterMM) / Double(columns)
            guard width > 1 else { continue }
            let height = width / frameAspect + captionMM
            let rows = Int(((availableHeight + gutterMM) / (height + gutterMM)).rounded(.down))
            guard rows >= 1 else { continue }
            let pages = (frames + columns * rows - 1) / (columns * rows)
            let frame = Frame(widthMM: width, heightMM: height)
            if let current = best {
                let better =
                    pages < current.pages
                    || (pages == current.pages && width > current.frame.widthMM)
                if better {
                    best = (columns, rows, pages, frame)
                }
            } else {
                best = (columns, rows, pages, frame)
            }
        }

        let chosen =
            best
            ?? (
                columns: 1,
                rows: 1,
                pages: frames,
                frame: Frame(
                    widthMM: availableWidth,
                    heightMM: availableWidth / frameAspect + captionMM
                )
            )
        columns = chosen.columns
        rows = chosen.rows
        pages = chosen.pages
        frame = chosen.frame
    }
}
