# iOS / iPadOS — Swift app on WKWebView

Apple requires WebKit outside EU/Japan-specific builds, so this is not a Chromium build. How it is
built, what it shares through `lb-core` (UniFFI) and how it reaches the App Store are in
[docs/ios-ui.md](../docs/ios-ui.md); the engine choice is in
[docs/design.md §4.3](../docs/design.md#43-ios). Only the skeleton is built so far.

## Building

On an Apple silicon Mac with Xcode, its iOS platform (`xcodebuild -downloadPlatform iOS`) and
Rust:

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
ios/scripts/build-core.sh          # lb-core's xcframework and Swift, into ios/LBCore
open ios/LittleBrowser.xcodeproj   # then run the LittleBrowser scheme on a simulator
```

Run `build-core.sh` again after changing lb-core or `lb-core-ffi` (`--debug` builds faster).
`ios/scripts/test.sh [simulator name]` runs every iOS test: lb-core-ffi's checks, `LBRules`'
tests on the Mac, the scripts' tests and the test gate, and the app's unit and UI tests on an
iPhone simulator (by default one of the newest iOS runtime). It leaves a debug build of lb-core
in `ios/LBCore`: run `build-core.sh` again before a release build.

| Path | What |
|---|---|
| `LittleBrowser/` | The app (UIKit); the project's folders are synchronized, so a new file needs no project edit |
| `LittleBrowserTests/`, `LittleBrowserUITests/` | Its XCTest unit tests and UI tests |
| `LBRules/` | The shell's plain Swift rules, tested on the Mac with `swift test` |
| `LBCore/` | lb-core for Swift: the package around the generated xcframework and Swift |
| `lb-core-ffi/` | The UniFFI crate over lb-core |
| `scripts/` | `build-core.sh`, `test.sh` and the simulator it picks (`pick_simulator.py`), `check_ios_tests.py`, and their tests |

The app icon's files link to `branding/exports/ios/AppIcon.appiconset`.
