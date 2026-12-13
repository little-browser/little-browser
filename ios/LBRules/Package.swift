// swift-tools-version: 6.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The iOS shell's own rules, in plain Swift with no UIKit, so `swift test` runs them on the Mac
// (docs/ios-ui.md, "What is shared, and where"). A rule another platform needs goes in lb-core.

import PackageDescription

let package = Package(
    name: "LBRules",
    platforms: [.iOS(.v18), .macOS(.v15)],
    products: [.library(name: "LBRules", targets: ["LBRules"])],
    targets: [
        .target(name: "LBRules"),
        .testTarget(name: "LBRulesTests", dependencies: ["LBRules"]),
    ]
)
