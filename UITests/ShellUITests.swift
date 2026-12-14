import XCTest

final class ShellUITests: XCTestCase {
    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    func testTabs() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-C41DemoRoll"]
        app.launch()

        XCTAssertTrue(
            app.staticTexts["Portra 400 · 3 frames"].waitForExistence(timeout: 20),
            "the demo roll did not load in Library"
        )
        capture(app, named: "01-library")

        app.staticTexts["Contact sheets"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["Contact sheet"].waitForExistence(timeout: 10),
            "the contact sheet did not open from Library"
        )
        XCTAssertTrue(
            app.staticTexts["Portra 400"].waitForExistence(timeout: 10),
            "the contact sheet lost the roll"
        )
        capture(app, named: "02-contact-sheet")

        app.navigationBars.buttons["Library"].firstMatch.tap()

        app.buttons["Develop"].firstMatch.tap()
        app.buttons["Colour"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Saturation"].waitForExistence(timeout: 10),
            "the colour inspector did not appear"
        )
        XCTAssertTrue(
            app.switches["Monochrome"].waitForExistence(timeout: 5),
            "the monochrome toggle did not appear"
        )
        XCTAssertTrue(
            app.descendants(matching: .any)["softProof"].waitForExistence(timeout: 5),
            "the proof picker did not appear"
        )
        capture(app, named: "03-develop")

        app.buttons["Detail"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Noise"].waitForExistence(timeout: 5),
            "the detail inspector lost the noise control"
        )
        XCTAssertTrue(
            app.descendants(matching: .any)["longEdge"].waitForExistence(timeout: 5),
            "the detail inspector lost the long edge picker"
        )
        capture(app, named: "04-develop-detail")

        app.buttons["Crop"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Straighten"].waitForExistence(timeout: 5),
            "the crop inspector lost the straighten control"
        )
        XCTAssertTrue(
            app.descendants(matching: .any)["rotation"].exists,
            "the crop inspector lost the rotate picker"
        )
        capture(app, named: "05-develop-crop")

        app.buttons["Colour"].firstMatch.tap()
        app.buttons["Export"].firstMatch.tap()
        app.buttons["16-bit TIFF"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["Exported 16-bit TIFF"].waitForExistence(timeout: 20),
            "the TIFF export did not finish"
        )
        app.buttons["Export"].firstMatch.tap()
        app.buttons["sRGB JPEG"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["Exported sRGB JPEG"].waitForExistence(timeout: 20),
            "the JPEG export did not finish"
        )

        let direct = app.buttons["Contact sheet"].firstMatch
        if direct.waitForExistence(timeout: 2) {
            direct.tap()
        } else {
            app.buttons["More"].firstMatch.tap()
            XCTAssertTrue(
                app.buttons["Contact sheet"].firstMatch
                    .waitForExistence(timeout: 5),
                "the contact sheet is not in the Develop menu"
            )
            app.buttons["Contact sheet"].firstMatch.tap()
        }
        XCTAssertTrue(
            app.staticTexts["Contact sheet"].waitForExistence(timeout: 10),
            "the contact sheet did not open from Develop"
        )
        capture(app, named: "06-contact-sheet-menu")
        app.buttons["Done"].firstMatch.tap()

        app.buttons["Settings"].firstMatch.tap()
        XCTAssertTrue(
            app.staticTexts["About"].waitForExistence(timeout: 5),
            "the about section did not appear"
        )
        capture(app, named: "07-settings")
    }

    /// Runs only when the simulator is already in dark appearance.
    func testDarkSurfaces() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-C41DemoRoll"]
        app.launch()

        XCTAssertTrue(
            app.staticTexts["Portra 400 · 3 frames"].waitForExistence(timeout: 20),
            "the demo roll did not load in Library"
        )
        capture(app, named: "01-library-dark")

        app.buttons["Develop"].firstMatch.tap()
        app.buttons["Colour"].firstMatch.tap()
        XCTAssertTrue(
            app.sliders["Saturation"].waitForExistence(timeout: 10),
            "the colour inspector did not appear"
        )
        capture(app, named: "02-develop-dark")
    }

    private func capture(_ app: XCUIApplication, named name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
