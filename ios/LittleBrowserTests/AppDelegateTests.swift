// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import UIKit
import XCTest

@testable import LittleBrowser

/// The app's scenes and the Info.plist keys they and the web view rely on. The tests run hosted in
/// the app, so Bundle.main is the app's own bundle.
@MainActor
final class AppDelegateTests: XCTestCase {
    func testTheAppsOwnWindowIsTheBrowser() {
        XCTAssertTrue(AppDelegate.sceneDelegateClass(for: .windowApplication) == SceneDelegate.self)
    }

    func testAnExternalDisplayMirrorsTheDevice() {
        XCTAssertNil(AppDelegate.sceneDelegateClass(for: .windowExternalDisplayNonInteractive))
    }

    func testTheRunningAppShowsTheBrowser() {
        let scene = UIApplication.shared.connectedScenes.first { $0.session.role == .windowApplication }
        XCTAssertTrue(scene?.delegate is SceneDelegate)
        let window = (scene as? UIWindowScene)?.windows.first
        XCTAssertTrue(window?.rootViewController is BrowserViewController)
    }

    func testWebPagesMayLoadOverPlainHTTP() {
        let security = Bundle.main.object(forInfoDictionaryKey: "NSAppTransportSecurity") as? [String: Any]
        XCTAssertEqual(security?["NSAllowsArbitraryLoadsInWebContent"] as? Bool, true)
        XCTAssertNil(security?["NSAllowsArbitraryLoads"], "only web content, not the app's own connections")
    }

    func testTheAppHasOneWindow() {
        let manifest = Bundle.main.object(forInfoDictionaryKey: "UIApplicationSceneManifest") as? [String: Any]
        XCTAssertEqual(manifest?["UIApplicationSupportsMultipleScenes"] as? Bool, false)
    }
}
