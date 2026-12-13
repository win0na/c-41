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
        app.buttons["Colour"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Saturation"].waitForExistence(timeout: 5),
            "the colour inspector did not appear"
        )
        XCTAssertFalse(app.sliders["Exposure"].exists)
        capture(app, named: "02-develop")
        app.buttons["Export TIFF"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["Exported 16-bit TIFF"].waitForExistence(timeout: 15),
            "the export did not finish"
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
