import Foundation

/// A contact sheet as a PDF, with a numbered frame and caption slot per image.
///
/// The writer uses the standard Helvetica font and no compression, so the bytes
/// stay inspectable and the module needs only Foundation.
public enum ContactSheetPDF {
    /// An ICC profile embedded as the PDF output intent.
    public struct OutputIntent: Sendable {
        public let name: String
        public let icc: Data

        public init(name: String, icc: Data) {
            self.name = name
            self.icc = icc
        }
    }

    /// One frame picture as bare RGB samples, row-major from the top.
    public struct Thumbnail: Sendable {
        public let width: Int
        public let height: Int
        public let rgb: Data

        public init(width: Int, height: Int, rgb: Data) {
            self.width = width
            self.height = height
            self.rgb = rgb
        }

        var isValid: Bool {
            width > 0 && height > 0 && rgb.count == width * height * 3
        }
    }

    public static func data(
        paper: PaperSize,
        captions: [String],
        title: String? = nil,
        marginMM: Double = 10,
        gutterMM: Double = 4,
        captionMM: Double = 8,
        frameAspect: Double = 1.5,
        thumbnails: [Thumbnail?] = [],
        outputIntent: OutputIntent? = nil
    ) -> Data {
        let layout = ContactSheetLayout(
            paper: paper,
            frames: max(captions.count, 1),
            marginMM: marginMM,
            gutterMM: gutterMM,
            captionMM: captionMM,
            frameAspect: frameAspect
        )
        let points = 72.0 / 25.4
        let pageWidth = paper.millimeters.width * points
        let pageHeight = paper.millimeters.height * points
        let margin = marginMM * points
        let gutter = gutterMM * points
        let frameWidth = layout.frame.widthMM * points
        let frameHeight = layout.frame.heightMM * points
        let pictureHeight = frameHeight - captionMM * points
        let perPage = layout.columns * layout.rows
        let pages = max(layout.pages, 1)

        var contents: [String] = []
        var pageImages: [[String]] = Array(repeating: [], count: pages)
        var imageObjects: [Data] = []
        for page in 0..<pages {
            var stream = "0.5 w\n"
            if let title {
                stream += text(title, size: 9, x: margin, y: pageHeight - margin + 4)
            }
            for slot in 0..<perPage {
                let index = page * perPage + slot
                guard index < captions.count else { break }
                let column = slot % layout.columns
                let row = slot / layout.columns
                let x = margin + Double(column) * (frameWidth + gutter)
                let top = margin + Double(row) * (frameHeight + gutter)
                let y = pageHeight - top - pictureHeight
                stream += rect(x: x, y: y, width: frameWidth, height: pictureHeight)
                stream += text(captions[index], size: 7, x: x, y: y - 7)
                let thumbnail = index < thumbnails.count ? thumbnails[index] : nil
                if let thumbnail, thumbnail.isValid {
                    let name = "Im\(imageObjects.count)"
                    let objectID = 4 + pages * 2 + imageObjects.count
                    pageImages[page].append("/\(name) \(objectID) 0 R")
                    stream += picture(
                        name,
                        thumbnail,
                        x: x,
                        y: y,
                        width: frameWidth,
                        height: pictureHeight
                    )
                    imageObjects.append(imageObject(thumbnail))
                }
            }
            contents.append(stream)
        }

        let imageBase = 4 + pages * 2 + imageObjects.count
        let iccID = imageBase
        let intentID = iccID + 1

        var kids: [String] = []
        for page in 0..<pages {
            kids.append("\(4 + page * 2) 0 R")
        }

        var objects: [Data] = []
        var catalog = "<< /Type /Catalog /Pages 2 0 R"
        if outputIntent != nil {
            catalog += " /OutputIntents [\(intentID) 0 R]"
        }
        catalog += " >>"
        objects.append(Data(catalog.utf8))
        let kidsList = kids.joined(separator: " ")
        let pagesDictionary = "<< /Type /Pages /Kids [\(kidsList)] /Count \(pages) >>"
        objects.append(Data(pagesDictionary.utf8))
        let fontDictionary = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"
        objects.append(Data(fontDictionary.utf8))
        for (page, stream) in contents.enumerated() {
            let contentID = 5 + page * 2
            var resources = "<< /Font << /F1 3 0 R >>"
            if !pageImages[page].isEmpty {
                let list = pageImages[page].joined(separator: " ")
                resources += " /XObject << \(list) >>"
            }
            resources += " >>"
            let pageDictionary =
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(number(pageWidth)) "
                + "\(number(pageHeight))] /Resources \(resources) "
                + "/Contents \(contentID) 0 R >>"
            objects.append(Data(pageDictionary.utf8))
            let length = stream.utf8.count
            let streamObject = "<< /Length \(length) >>\nstream\n\(stream)endstream"
            objects.append(Data(streamObject.utf8))
        }
        objects.append(contentsOf: imageObjects)
        if let outputIntent {
            objects.append(iccStream(outputIntent))
            objects.append(
                Data(outputIntentDictionary(outputIntent, iccID: iccID).utf8)
            )
        }

        var output = Data("%PDF-1.4\n".utf8)
        var offsets: [Int] = []
        for (index, object) in objects.enumerated() {
            offsets.append(output.count)
            output.append(Data("\(index + 1) 0 obj\n".utf8))
            output.append(object)
            output.append(Data("\nendobj\n".utf8))
        }
        let xref = output.count
        var tail = "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for offset in offsets {
            tail += String(format: "%010d 00000 n \n", offset)
        }
        tail += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\n"
        tail += "startxref\n\(xref)\n%%EOF\n"
        output.append(Data(tail.utf8))
        return output
    }

    private static func picture(
        _ name: String,
        _ thumbnail: Thumbnail,
        x: Double,
        y: Double,
        width: Double,
        height: Double
    ) -> String {
        let horizontal = width / Double(thumbnail.width)
        let vertical = height / Double(thumbnail.height)
        let scale = min(horizontal, vertical)
        let drawWidth = Double(thumbnail.width) * scale
        let drawHeight = Double(thumbnail.height) * scale
        let originX = x + (width - drawWidth) / 2
        let originY = y + (height - drawHeight) / 2
        return "q \(number(drawWidth)) 0 0 \(number(drawHeight)) "
            + "\(number(originX)) \(number(originY)) cm /\(name) Do Q\n"
    }

    private static func imageObject(_ thumbnail: Thumbnail) -> Data {
        let header =
            "<< /Type /XObject /Subtype /Image /Width \(thumbnail.width) "
            + "/Height \(thumbnail.height) /ColorSpace /DeviceRGB "
            + "/BitsPerComponent 8 /Length \(thumbnail.rgb.count) >>\nstream\n"
        var object = Data(header.utf8)
        object.append(thumbnail.rgb)
        object.append(Data("\nendstream".utf8))
        return object
    }

    private static func iccStream(_ intent: OutputIntent) -> Data {
        let count = intent.icc.count
        let header = "<< /N 3 /Alternate /DeviceRGB /Length \(count) >>\nstream\n"
        var stream = Data(header.utf8)
        stream.append(intent.icc)
        stream.append(Data("\nendstream".utf8))
        return stream
    }

    private static func outputIntentDictionary(
        _ intent: OutputIntent,
        iccID: Int
    ) -> String {
        let name = escaped(intent.name)
        return "<< /Type /OutputIntent /S /GTS_PDFX "
            + "/OutputConditionIdentifier (\(name)) /Info (\(name)) "
            + "/DestOutputProfile \(iccID) 0 R >>"
    }

    private static func rect(
        x: Double,
        y: Double,
        width: Double,
        height: Double
    ) -> String {
        "\(number(x)) \(number(y)) \(number(width)) \(number(height)) re S\n"
    }

    private static func text(
        _ value: String,
        size: Int,
        x: Double,
        y: Double
    ) -> String {
        "BT /F1 \(size) Tf \(number(x)) \(number(y)) Td (\(escaped(value))) Tj ET\n"
    }

    private static func escaped(_ value: String) -> String {
        let safe = String(
            value.unicodeScalars.map { scalar in
                (32...126).contains(scalar.value) ? Character(scalar) : "?"
            }
        )
        return
            safe
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "(", with: "\\(")
            .replacingOccurrences(of: ")", with: "\\)")
    }

    private static func number(_ value: Double) -> String {
        String(format: "%.2f", value)
    }
}
