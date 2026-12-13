import Foundation

/// A contact sheet as a PDF, with a numbered frame and caption slot per image.
///
/// The writer uses the standard Helvetica font and no compression, so the bytes
/// stay inspectable and the module needs only Foundation.
public enum ContactSheetPDF {
    public static func data(
        paper: PaperSize,
        captions: [String],
        marginMM: Double = 10,
        gutterMM: Double = 4,
        captionMM: Double = 8,
        frameAspect: Double = 1.5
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

        var kids: [String] = []
        var contents: [String] = []
        for page in 0..<pages {
            let pageID = 4 + page * 2
            kids.append("\(pageID) 0 R")
            var stream = "0.5 w\n"
            for slot in 0..<perPage {
                let index = page * perPage + slot
                guard index < captions.count else { break }
                let column = slot % layout.columns
                let row = slot / layout.columns
                let x = margin + Double(column) * (frameWidth + gutter)
                let top = margin + Double(row) * (frameHeight + gutter)
                let y = pageHeight - top - pictureHeight
                stream += rect(x: x, y: y, width: frameWidth, height: pictureHeight)
                let baseline = y - 7
                stream += text(captions[index], x: x, y: baseline)
            }
            contents.append(stream)
        }

        var objects: [String] = []
        objects.append("<< /Type /Catalog /Pages 2 0 R >>")
        let kidsList = kids.joined(separator: " ")
        objects.append("<< /Type /Pages /Kids [\(kidsList)] /Count \(pages) >>")
        objects.append("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
        for (page, stream) in contents.enumerated() {
            let contentID = 5 + page * 2
            objects.append(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(number(pageWidth)) "
                    + "\(number(pageHeight))] /Resources << /Font << /F1 3 0 R >> >> "
                    + "/Contents \(contentID) 0 R >>"
            )
            let length = stream.utf8.count
            objects.append("<< /Length \(length) >>\nstream\n\(stream)endstream")
        }

        var output = "%PDF-1.4\n"
        var offsets: [Int] = []
        for (index, object) in objects.enumerated() {
            offsets.append(output.utf8.count)
            output += "\(index + 1) 0 obj\n\(object)\nendobj\n"
        }
        let xref = output.utf8.count
        output += "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for offset in offsets {
            output += String(format: "%010d 00000 n \n", offset)
        }
        output += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\n"
        output += "startxref\n\(xref)\n%%EOF\n"
        return Data(output.utf8)
    }

    private static func rect(
        x: Double,
        y: Double,
        width: Double,
        height: Double
    ) -> String {
        "\(number(x)) \(number(y)) \(number(width)) \(number(height)) re S\n"
    }

    private static func text(_ value: String, x: Double, y: Double) -> String {
        let escaped =
            value
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "(", with: "\\(")
            .replacingOccurrences(of: ")", with: "\\)")
        return "BT /F1 7 Tf \(number(x)) \(number(y)) Td (\(escaped)) Tj ET\n"
    }

    private static func number(_ value: Double) -> String {
        String(format: "%.2f", value)
    }
}
