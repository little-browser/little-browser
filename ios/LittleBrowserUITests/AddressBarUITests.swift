// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import XCTest

/// The address bar in the running app: typing an address opens it without its tracking
/// parameters, shown in the bar.
@MainActor
final class AddressBarUITests: XCTestCase {
    func testTypedAddressOpensWithoutTrackingParameters() {
        let app = XCUIApplication()
        app.launch()
        let address = app.textFields["address"]
        XCTAssertTrue(address.waitForExistence(timeout: 10))
        address.tap()
        address.typeText("example.com/?utm_source=ui-test\n")
        XCTAssertEqual(address.value as? String, "https://example.com/")
    }
}
