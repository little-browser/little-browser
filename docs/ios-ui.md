# iOS — the Swift shell on WKWebView

How the iPhone and iPad browser is built: what it shares with the Chromium platforms, what is its
own, how each feature the macOS build has comes to iOS, and how it reaches the App Store. The
behaviour is in [ux.md](ux.md) (§10 for phones; iPads use the desktop layout, §2–§6, as Android
tablets do); the engine choice is in [design.md](design.md) §3 and §4.3.

**Built so far:** the skeleton (step 1 below): lb-core's UniFFI bindings built as an
xcframework, the Xcode project, an app with one page and the address bar at the bottom, which opens
a typed address without its tracking parameters (lb-core) and leaves a search for the first run's
engine choice, the `LBRules` package, the tests and their gate, and the `ios-arm64` CI job.
Everything else on this page is specified, not built; the order of work is at the end.

## Approach

iOS can't be Chromium: Apple requires WebKit, but in EU- and Japan-only builds (design.md §3). So
iOS is one universal Swift app for iPhone and iPad on `WKWebView`, with UIKit for the browser
chrome and SwiftUI for Settings. It gets lb-core and nothing from the Chromium layer, so
everything that layer does for desktop and Android is either WebKit's own on iOS or moves down into
lb-core first, where every platform then shares it.

| | |
|---|---|
| App ID | `app.littlebrowser.browser`, as on Android; one app for iPhone and iPad |
| Oldest iOS | iOS 18 (a persistent website data store per profile, `WKWebsiteDataStore(forIdentifier:)`, needs 17) |
| Default browser | The `com.apple.developer.web-browser` entitlement, so the user can make it the default and links from other apps open in it |
| Architectures | `arm64` devices; the `arm64` simulator on Apple silicon Macs |

### What is shared, and where

| Layer | On iOS | Where |
|---|---|---|
| **lb-core** (Rust) | Every rule it has, as on the other platforms, plus what only the Chromium layer has today (below) | `core/lb-core`, reached through `ios/lb-core-ffi` |
| **Store** (Rust) | Each profile's data where iOS has no engine model to keep it: spaces and their tabs, bookmarks, history, addresses, settings | `core/lb-store` |
| **Engine** | WebKit: content rule lists, website data stores, navigation policy, user scripts | — |
| **Shell** (Swift) | What the user sees and touches, and the WebKit glue | `ios/` |

- **lb-core through UniFFI.** `ios/lb-core-ffi` is a small crate with UniFFI's bindings over
  lb-core, as `chromium/lb/core_bridge` is the cxx bridge over it, so lb-core stays plain Rust
  with only the crates Chromium vendors. It builds an xcframework (`LBCoreFFI.xcframework`) with
  its generated Swift (the `LBCore` module): `ios/scripts/build-core.sh` writes both into
  `ios/LBCore`, a local Swift package the app links. It is run by hand before building the app
  and again after lb-core changes (Xcode resolves the package before it builds, so the script
  can't be a build phase); `ios/scripts/test.sh` runs it. The crates it adds (UniFFI, and the store's)
  never reach a Chromium build.
- **The store.** Chromium keeps a profile's bookmarks, history, addresses and prefs in its own
  models, which the desktop and Android mirror to sync; iOS has none of them. `core/lb-store`
  keeps them in SQLite, one database per profile (design.md §4.4), with spaces and their saved
  tabs in the same records the desktop keeps in `lb.spaces` and `lb.space_tabs`. It is a crate of
  its own beside lb-core, because SQLite's crate isn't one Chromium vendors; desktop and Android
  keep Chromium's models and never link it.
- **Sync moves down.** lb-core already has sync's data, files, keys, engine, store client,
  driver, pairing and recovery phrase, sans-IO. What the Chromium layer adds on top
  (`chromium/lb/browser/sync`) moves into lb-core before iOS uses it, and the desktop and Android
  then call it there: the service's state and its turning on and off (`sync_rules`,
  `sync_start`, `SyncService`'s state machine), which kinds of data sync (`sync_data`), the
  secrets' saved form (`sync_secrets`), profile ids (`sync_profiles`), the devices list and
  renaming, Send to device's pages (`send_to_device`, `sent_tabs`), the mirrors' rules (when to
  export and apply, what was just applied, `mirror_rules`, `keyed_sync`), and pinned and today
  tabs as records (`pinned_records`). The C++ keeps only Chromium's types around them (profiles,
  `BookmarkModel`, autofill, history service, prefs, network); on iOS the store is the mirrors'
  other side, so iOS's sync needs no Swift of its own but the network and the timer.
- **Crypto.** The `Crypto` trait (design.md §8.5) is CryptoKit, through a UniFFI callback
  interface. CryptoKit has no CPace (§8.6), so `ios/lb-core-ffi` implements CPACE-X25519-SHA512
  from RustCrypto crates, tested against the CPace specification's test vectors; with it an iPhone or iPad
  both shows a code to add a device and types one to join, as macOS and Android do.
- **Content blocking.** lb-core turns the filter lists it already reads into WebKit
  content-blocker JSON (`adblock.rs`, design.md §4.4): blocking rules and the element-hiding
  rules as `css-display-none`, read as for mobile (`env_mobile`), split into lists under WebKit's
  limit of rules per list. The shell compiles them into `WKContentRuleList`s once per list
  update and adds them to every web view; a site's Ads switch off is an `ignore-previous-rules`
  rule for its domain.
- **Rules first in plain Swift.** A decision the shell makes (what a tap, drag or close does)
  that lb-core doesn't already have goes in a plain Swift type in `ios/LBRules`, a Swift package
  with no UIKit, tested on the Mac with `swift test`; a rule Android or the desktop needs too goes
  into lb-core instead.

### Repository layout

```
ios/
  LittleBrowser.xcodeproj  the project, its folders synchronized: a new file needs no project edit
  LittleBrowser/           the app: UIKit shell, SwiftUI settings, WebKit glue
  LBCore/                  lb-core's package: the xcframework and its Swift, both generated
  LBRules/                 plain Swift rules, no UIKit (swift test)
  LittleBrowserTests/      XCTest unit tests on the simulator
  LittleBrowserUITests/    XCUITest flows, one per demo
  lb-core-ffi/             UniFFI bindings over lb-core, CPace
  scripts/                 build-core.sh (the xcframework), test.sh (every iOS test), the gate
core/
  lb-core/                 shared rules and sync
  lb-store/                the store (SQLite), iOS only
```

## Features, macOS → iOS

Every feature the macOS build has, and how iOS gets it. Phones follow Android's phone shell
(ux.md §10); iPads follow the desktop layout, as Android tablets do.

| macOS feature | On iOS | Reuse | iOS's own |
|---|---|---|---|
| Sidebar, spaces, the space tint, saved tabs per space | iPhone: the bar at the bottom, home, the spaces sheet and the page panel, as Android's phone shell. iPad: the sidebar layout, its title and address rows, "Pinned" and "Tabs", the footer with every space, the page inset on the space's colour; the hidden sidebar slides in from the window's left edge | lb-core `spaces.rs`, `tabs.rs`, `pinned_groups.rs`, `load_progress.rs`; the store's spaces | The shell's views; a `WKWebView` per live tab, released when it sleeps |
| Command bar | iPhone: the search screen growing upward from the bar. iPad: the address row's search, and ⌘T and ⌘L from a hardware keyboard | lb-core `command_bar.rs`, `search_choice.rs` | Suggestions from the store's history and bookmarks; no search suggestions from the engine until the user turns them on |
| Pinned tabs, closing one sleeps it, tab names and pinned links, tab groups, pinned groups, auto-archive | Same as Android's phone shell and tablet sidebar | lb-core | — |
| Bookmarks | The page panel's Bookmark tile; the search finds them; a bookmarks screen | The store | — |
| Profiles per space | A `WKWebsiteDataStore(forIdentifier:)` per profile, so cookies and site data stay apart. iPad: a window (`UIScene`) per profile; iPhone: one window, spaces of every profile on the spaces sheet | The store, a database per profile | — |
| Windows sharing a space, split view | ❌ As on Android: a window per profile, no second window of one | — | — |
| Peek | Long-press a link → Preview page: the Peek sheet; open in tab without reloading (the same `WKWebView` moves into the tab) | — | `WKUIDelegate`'s link menu and preview |
| Little window | A link from another app (Little Browser as the default browser) opens in the little window: a sheet over the browser with the address, Copy URL and "Open in ‹space›", which moves the page into that space without reloading | — | The sheet. ❌ Opening over the other app: iOS has no way for a browser to show over another app |
| Load progress line | Along the bar on iPhone, above the framed page on iPad | lb-core `load_progress.rs` | From `WKWebView.estimatedProgress` |
| Ad blocker, element hiding, per-site Ads switch | Content rule lists (above); the switch in the page panel | lb-core `adblock.rs`, `element_hiding.rs` | Compiling and adding the lists |
| Tracking-parameter stripping | Navigations the user starts and links followed: the navigation policy cancels and reloads the cleaned address. ❌ Subresource requests: WebKit lets an app see only navigations | lb-core `tracking_params.rs` | `decidePolicyFor` |
| Safe Browsing (standard) | WebKit's fraudulent-website warning (`isFraudulentWebsiteWarningEnabled`), on | — | — |
| Privacy defaults | Third-party cookies blocked and tracking prevention on (WebKit's own); HTTPS-First through WebKit's HTTPS upgrade; no search suggestions until turned on; no telemetry | — | Web view configuration |
| Incognito | Tabs on a `nonPersistent()` data store, on home's mask page; the app switcher's snapshot blurred | — | — |
| First run: search engine, password manager, auto-archive, other asked settings | The same questions, asked once per profile through `setting_question::should_ask`; the password-manager question opens the manager's App Store page, then iOS's AutoFill settings | lb-core `search_choice.rs`, `password_manager.rs`, `setting_question.rs` | Each manager's App Store link beside its Android package |
| Form autofill | iOS's AutoFill: passwords from the user's password manager, contacts | — | — |
| Sync and Send to device | Settings → Sync as on Android: on and off, the devices, Add a device and Join, the recovery phrase, a switch per kind of data (no Extensions). It checks when the app comes to the front and on a timer while in front, and in a background refresh task when iOS gives one | lb-core sync, the store as the mirrors' other side | `URLSession`, `BGAppRefreshTask` |
| Import from other browsers | A file: a bookmarks HTML file, or Safari's own export (Settings → Apps → Safari → Export), picked from Files | lb-core import readers | — |
| Picture-in-Picture, media | `allowsPictureInPictureMediaPlayback`; the audio session in playback mode with the "Audio, AirPlay and Picture in Picture" background mode; FairPlay works in WebKit | — | — |
| Developer tools | `WKWebView.isInspectable`: Safari's Web Inspector on a Mac | — | — |
| Extensions | ❌ Third-party browsers can't load Safari's extensions (design.md §3) | — | — |
| Updater, Check for Updates | ❌ The App Store updates the app | — | — |
| Quit warning, Dock, menu bar, keychain name | ❌ macOS app concepts; on iPad the hardware keyboard's commands (`UIKeyCommand`) take the menu bar's shortcuts | — | — |
| Branding | App name, icon and logos | `branding/` | `branding/exports/ios/` |

## Testing

- lb-core and lb-store: cargo tests, in the coverage gate (`core/scripts/coverage.sh`).
- `ios/lb-core-ffi`: cargo tests of the bindings and of CPace against the specification's test
  vectors, in CI's `ios-ffi` on every push, so a change to lb-core that breaks iOS fails before it
  merges.
- `ios/LBRules`: `swift test` on the Mac, every rule and its edge cases.
- The app: XCTest on the simulator for the WebKit glue (rule lists compiled, a navigation's
  parameters stripped, a profile's data store), and an XCUITest per flow only a running app shows,
  started with `-lb-demo <name>`, as `--lb-sidebar-demo` is on the desktop.
- `ios/scripts/check_ios_tests.py` (a gate, as `check_lb_tests.py`, in CI's `ios-tests` on every
  push) checks that each Swift source has its tests: each `LBRules` source a `<Name>Tests.swift`
  with a `@Test`, each app source one under `LittleBrowserTests` with a `func test…()`, but the
  scene delegate, which only makes the window the UI tests use. The scripts in `ios/scripts`
  have Python tests of their own.
- `ios/scripts/test.sh` runs all of the iOS tests (lb-core-ffi's checks, `LBRules`, the scripts'
  tests and the gate, the app's unit and UI tests; lb-core's own tests and coverage run in the
  `core` jobs); CI's `ios-arm64` runs it on the `lb-macos-arm64` runner, on `main` when `ios/`,
  lb-core or the iOS icon changes and by hand on other protected refs, since that runner takes
  protected refs only. Merge requests have `ios-ffi` and `ios-tests`.

## Order of work

Each step ends with its tests and docs, and is usable on a device.

1. **Skeleton.** In place: `ios/lb-core-ffi` and the xcframework, the Xcode project, an app that
   opens a typed address in a `WKWebView` through `LBRules` (`AddressInput`) and lb-core
   (tracking parameters), the CI job and its test gate.
2. **Engine parity.** The content rule lists with element hiding and the per-site Ads switch,
   tracking parameters, the privacy defaults, the fraudulent-website warning.
3. **The store.** `core/lb-store`: spaces and their saved tabs, bookmarks, history, settings and
   addresses per profile.
4. **The phone shell.** As Android's step 3 and its second pass (android-ui.md, steps 3 and 8):
   the bar, search, home with Pinned and Tabs, the spaces sheet, the page panel, groups, pinned
   groups, auto-archive.
5. **Peek, the little window, first run.** With the default-browser entitlement.
6. **Multi-profile and iPad.** A data store per profile, the iPad sidebar layout and its second
   pass (android-ui.md, steps 6 and 9), a window per profile, the hardware keyboard's commands.
7. **Import.** Bookmarks HTML and Safari's export.
8. **Sync.** First the Chromium layer's sync moves down into lb-core (above), with the desktop
   and Android calling it there; then CryptoKit, CPace, the store's mirrors and Settings → Sync on
   iOS.
9. **Release.** TestFlight, then the App Store (below).

## Release

- **Accounts and IDs.** The Apple Developer account the macOS releases sign with; the App ID
  above with its capabilities (default browser, background modes); the default-browser
  entitlement, which Apple grants on request to an app that meets its rules for browsers (an
  address field, search, opening any web page itself).
- **Signing and upload.** An Apple Distribution certificate and an App Store provisioning
  profile, in AWS Secrets Manager beside the Developer ID (`little-browser/signing/`). On a
  release tag, CI's `ios-arm64-package` archives and signs the app, and `ios-arm64-testflight`, in
  the `stores` stage, uploads it to TestFlight with the App Store Connect API key the macOS
  notarisation uses.
- **App Store Connect.** The listing (name, subtitle, description, keywords, in the site's
  languages), screenshots for the 6.9" iPhone and the 13" iPad, support and privacy-policy URLs on
  littlebrowser.app, the age rating (a browser is rated for unrestricted web access), the privacy
  label (no data collected: sync's data is end-to-end encrypted and never readable by us), the
  privacy manifest (`PrivacyInfo.xcprivacy`, with the required reasons for the APIs it uses), and
  export compliance (standard encryption for the user's own data).
- **Review.** Guideline 2.5.6: web browsing through WebKit, which the app uses.
