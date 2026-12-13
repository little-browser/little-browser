// swift-tools-version: 6.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// lb-core for Swift (docs/ios-ui.md): ios/lb-core-ffi's library and UniFFI's Swift over it, both
// written by ios/scripts/build-core.sh, which is run by hand before building the app and again
// after lb-core changes (ios/scripts/test.sh runs it).

import PackageDescription

let package = Package(
    name: "LBCore",
    platforms: [.iOS(.v18)],
    products: [.library(name: "LBCore", targets: ["LBCore"])],
    targets: [
        .binaryTarget(name: "LBCoreFFI", path: "LBCoreFFI.xcframework"),
        .target(name: "LBCore", dependencies: ["LBCoreFFI"]),
    ]
)
