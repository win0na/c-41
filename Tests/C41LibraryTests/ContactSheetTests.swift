import Testing

@testable import C41Library

@Test func a4FitsThirtySixFramesOnOnePage() {
    let layout = ContactSheetLayout(paper: .a4, frames: 36)

    #expect(layout.columns == 6)
    #expect(layout.rows == 9)
    #expect(layout.pages == 1)
    #expect(abs(layout.frame.widthMM - 28.33) < 0.1)
}

@Test func oneHundredFramesNeedTwoPages() {
    let layout = ContactSheetLayout(paper: .a4, frames: 100)

    #expect(layout.pages == 2)
    #expect(layout.columns == 6)
}

@Test func theFrameKeepsItsAspect() {
    let layout = ContactSheetLayout(paper: .letter, frames: 12, captionMM: 8)
    let picture = layout.frame.heightMM - 8

    #expect(abs(picture - layout.frame.widthMM / 1.5) < 0.001)
}
