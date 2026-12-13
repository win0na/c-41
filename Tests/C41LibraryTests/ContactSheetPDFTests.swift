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

    #expect(text.contains("(a\\(b\\))"))
}
