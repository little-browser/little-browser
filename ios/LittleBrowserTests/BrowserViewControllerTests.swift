// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import WebKit
import XCTest

@testable import LittleBrowser

@MainActor
final class BrowserViewControllerTests: XCTestCase {
    func testOpensAnAddressWithoutItsTrackingParameters() {
        XCTAssertEqual(
            BrowserViewController.destination(for: "example.com/a?utm_source=x&q=1"),
            URL(string: "https://example.com/a?q=1"))
    }

    func testOpensAnAddressWithoutTrackingParametersAsItIs() {
        XCTAssertEqual(
            BrowserViewController.destination(for: "https://example.com/a?q=1#b"),
            URL(string: "https://example.com/a?q=1#b"))
    }

    func testASearchOpensNothingYet() {
        XCTAssertNil(BrowserViewController.destination(for: "little browser"))
        XCTAssertNil(BrowserViewController.destination(for: ""))
    }

    func testTheAddressBarIsBelowThePage() {
        let controller = BrowserViewController()
        controller.loadViewIfNeeded()
        controller.view.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        controller.view.layoutIfNeeded()
        XCTAssertGreaterThan(controller.addressField.frame.minY, controller.webView.frame.minY)
        XCTAssertEqual(controller.addressField.accessibilityIdentifier, "address")
    }

    func testReturnWithASearchKeepsTheTypedText() {
        let controller = BrowserViewController()
        controller.loadViewIfNeeded()
        controller.addressField.text = "little browser"
        XCTAssertFalse(controller.textFieldShouldReturn(controller.addressField))
        XCTAssertEqual(controller.addressField.text, "little browser")
        XCTAssertNil(controller.webView.url)
    }

    func testReturnWithAnAddressLoadsIt() {
        let controller = BrowserViewController()
        controller.loadViewIfNeeded()
        controller.addressField.text = "example.com/?utm_campaign=y"
        XCTAssertTrue(controller.textFieldShouldReturn(controller.addressField))
        XCTAssertEqual(controller.addressField.text, "https://example.com/")
        XCTAssertEqual(controller.webView.url, URL(string: "https://example.com/"))
    }

    func testAPlainHTTPPageIsNotRefused() {
        // App Transport Security refuses a cleartext load at once; a host that doesn't exist fails
        // later, in the lookup (or at once offline), but never with ATS's error.
        let controller = BrowserViewController()
        controller.loadViewIfNeeded()
        let probe = NavigationProbe()
        controller.webView.navigationDelegate = probe
        let failed = expectation(description: "the load fails")
        probe.onFailure = { error in
            probe.error = error
            failed.fulfill()
        }
        controller.addressField.text = "http://lb-ats-test.invalid/"
        XCTAssertTrue(controller.textFieldShouldReturn(controller.addressField))
        wait(for: [failed], timeout: 30)
        let error = probe.error as? NSError
        XCTAssertEqual(error?.domain, NSURLErrorDomain)
        XCTAssertNotEqual(error?.code, NSURLErrorAppTransportSecurityRequiresSecureConnection)
    }
}

/// Reports a navigation's failure to the test.
@MainActor
private final class NavigationProbe: NSObject, WKNavigationDelegate {
    var onFailure: ((Error) -> Void)?
    var error: Error?

    func webView(
        _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
        withError error: Error
    ) {
        onFailure?(error)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        onFailure?(error)
    }
}
