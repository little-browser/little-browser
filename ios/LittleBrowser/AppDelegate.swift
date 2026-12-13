// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        configurationForConnecting connectingSceneSession: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        // Info.plist lists no scene configurations, so the delegate is chosen here.
        let configuration = UISceneConfiguration(
            name: "Default Configuration", sessionRole: connectingSceneSession.role)
        configuration.delegateClass = Self.sceneDelegateClass(for: connectingSceneSession.role)
        return configuration
    }

    /// The browser's window for the app's own scenes, and nothing for an external display, which
    /// then mirrors the device's screen.
    static func sceneDelegateClass(for role: UISceneSession.Role) -> AnyClass? {
        role == .windowApplication ? SceneDelegate.self : nil
    }
}
