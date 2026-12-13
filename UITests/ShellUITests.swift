import XCTest

final class ShellUITests: XCTestCase {
    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    func testTabs() throws {
        let app = XCUIApplication()
        app.launch()

        let library = app.buttons["Library"].firstMatch
        XCTAssertTrue(library.waitForExistence(timeout: 15), "the tab bar did not appear")
        capture(app, named: "01-library")

        app.buttons["Develop"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["Exposure"].waitForExistence(timeout: 5),
            "the develop inspector did not appear"
        )
        app.buttons["Tone"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Curve"].waitForExistence(timeout: 5),
            "the tone inspector lost the curve"
        )
        app.buttons["Colour"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Saturation"].waitForExistence(timeout: 5),
            "the colour inspector did not appear"
        )
        XCTAssertFalse(app.sliders["Exposure"].exists)
        XCTAssertTrue(
            app.switches["Monochrome"].waitForExistence(timeout: 5),
            "the monochrome toggle did not appear"
        )
        let proof = app.descendants(matching: .any)["softProof"]
        XCTAssertTrue(
            proof.waitForExistence(timeout: 5),
            "the proof picker did not appear"
        )
        XCTAssertTrue(
            app.sliders["Shadow tone"].waitForExistence(timeout: 5),
            "the colour inspector lost the shadow tone control"
        )
        capture(app, named: "02-develop")
        app.buttons["Detail"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Noise"].waitForExistence(timeout: 5),
            "the detail inspector lost the noise control"
        )
        XCTAssertTrue(app.sliders["Grain"].exists, "the grain control did not appear")
        XCTAssertTrue(
            app.descendants(matching: .any)["longEdge"].waitForExistence(timeout: 5),
            "the detail inspector lost the long edge picker"
        )
        app.buttons["Crop"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Left"].waitForExistence(timeout: 5),
            "the crop inspector did not appear"
        )
        XCTAssertTrue(
            app.descendants(matching: .any)["rotation"].waitForExistence(timeout: 5),
            "the crop inspector lost the rotate picker"
        )
        XCTAssertTrue(
            app.sliders["Straighten"].waitForExistence(timeout: 5),
            "the crop inspector lost the straighten control"
        )
        app.buttons["Colour"].firstMatch.tap()
        app.buttons["Export"].firstMatch.tap()
        app.buttons["16-bit TIFF"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["Exported 16-bit TIFF"].waitForExistence(timeout: 15),
            "the TIFF export did not finish"
        )
        app.buttons["Export"].firstMatch.tap()
        app.buttons["sRGB JPEG"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["Exported sRGB JPEG"].waitForExistence(timeout: 15),
            "the JPEG export did not finish"
        )

        app.buttons["Print"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["No Contact Sheets"].waitForExistence(timeout: 5),
            "the print empty state did not appear"
        )
        capture(app, named: "03-print")

        app.buttons["Settings"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["About"].waitForExistence(timeout: 5),
            "the about section did not appear"
        )
        capture(app, named: "04-settings")
    }

    private func capture(_ app: XCUIApplication, named name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
