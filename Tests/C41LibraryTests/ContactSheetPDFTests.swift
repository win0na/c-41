import Foundation
import Testing

@testable import C41Library

@Test func writesAnA4Sheet() {
    let captions = (1...36).map { String(format: "%02d", $0) }
    let data = ContactSheetPDF.data(paper: .a4, captions: captions)
    let text = String(decoding: data, as: UTF8.self)

    #expect(text.hasPrefix("%PDF-1.4"))
    #expect(text.contains("/Count 1"))
    #expect(text.contains("/MediaBox [0 0 595.28 841.89]"))
    #expect(text.contains("(01)"))
    #expect(text.contains("(36)"))
    #expect(text.hasSuffix("%%EOF\n"))
}

@Test func spillsToASecondPage() {
    let captions = (1...100).map(String.init)
    let data = ContactSheetPDF.data(paper: .a4, captions: captions)
    let text = String(decoding: data, as: UTF8.self)

    #expect(text.contains("/Count 2"))
}

@Test func escapesCaptions() {
    let data = ContactSheetPDF.data(paper: .letter, captions: ["a(b)"])
    let text = String(decoding: data, as: UTF8.self)

    #expect(text.contains("(a\\(b\\)) Tj"))

    let unicode = ContactSheetPDF.data(paper: .a4, captions: ["café"])
    let decoded = String(decoding: unicode, as: UTF8.self)
    #expect(decoded.contains("(caf?) Tj"))
}

@Test func titlesTheSheet() {
    let data = ContactSheetPDF.data(paper: .a4, captions: ["01"], title: "Roll 04")
    let text = String(decoding: data, as: UTF8.self)

    #expect(text.contains("(Roll 04) Tj"))
    #expect(text.contains("/F1 9 Tf"))
}

@Test func embedsAnOutputIntent() {
    var icc = Data(repeating: 0, count: 128)
    icc.replaceSubrange(36..<40, with: Data("acsp".utf8))
    let data = ContactSheetPDF.data(
        paper: .a4,
        captions: ["01"],
        outputIntent: .init(name: "Adobe RGB (1998)", icc: icc)
    )
    let text = String(decoding: data, as: UTF8.self)

    #expect(text.contains("/OutputIntents [7 0 R]"))
    #expect(text.contains("/S /GTS_PDFX"))
    #expect(text.contains("/OutputConditionIdentifier (Adobe RGB \\(1998\\))"))
    #expect(text.contains("/N 3 /Alternate /DeviceRGB /Length 128"))
    #expect(data.range(of: icc) != nil)
}

@Test func embedsFramePictures() {
    let picture = ContactSheetPDF.Thumbnail(
        width: 2,
        height: 1,
        rgb: Data([255, 0, 0, 0, 255, 0])
    )
    let data = ContactSheetPDF.data(
        paper: .a4,
        captions: ["01"],
        thumbnails: [picture]
    )
    let text = String(decoding: data, as: UTF8.self)

    #expect(text.contains("/Subtype /Image"))
    #expect(text.contains("/Width 2 /Height 1"))
    #expect(text.contains("/XObject << /Im0 6 0 R >>"))
    #expect(text.contains("/Im0 Do Q"))
    #expect(data.range(of: picture.rgb) != nil)
}

@Test func skipsABrokenPicture() {
    let broken = ContactSheetPDF.Thumbnail(width: 2, height: 2, rgb: Data([1, 2, 3]))
    let data = ContactSheetPDF.data(
        paper: .a4,
        captions: ["01"],
        thumbnails: [broken]
    )
    let text = String(decoding: data, as: UTF8.self)

    #expect(!text.contains("/Subtype /Image"))
    #expect(!text.contains("Do Q"))
}

@Test func placesPicturesBeforeTheOutputIntent() {
    let picture = ContactSheetPDF.Thumbnail(
        width: 1,
        height: 1,
        rgb: Data([9, 9, 9])
    )
    var icc = Data(repeating: 0, count: 128)
    icc.replaceSubrange(36..<40, with: Data("acsp".utf8))
    let data = ContactSheetPDF.data(
        paper: .a4,
        captions: ["01"],
        thumbnails: [picture],
        outputIntent: .init(name: "sRGB", icc: icc)
    )
    let text = String(decoding: data, as: UTF8.self)

    #expect(text.contains("/OutputIntents [8 0 R]"))
    #expect(text.contains("/DestOutputProfile 7 0 R"))
}
