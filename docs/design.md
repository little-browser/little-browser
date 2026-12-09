# Little Browser — Design

---

## 1. TL;DR

- **Desktop (macOS, Windows, Linux):** a Chromium fork built the "patch set on top of upstream" way
  (like ungoogled-chromium / Brave), with a C++ UI in Chromium's own Views toolkit. This is the only
  approach that gives us full Chrome-extension support, DevTools, autofill, PiP and codec/DRM support
  without rebuilding them.
- **iOS:** **cannot be Chromium.** Apple requires WebKit worldwide; non-WebKit engines are only
  allowed in EU- and Japan-specific builds, and no major vendor has shipped Blink on iOS. So iOS is a
  native Swift app on `WKWebView`.
- **Android:** the same Chromium fork, sharing desktop's engine code and patches, with our own
  Java shell on Chromium's Android app ([android-ui.md](android-ui.md)).
- **Shared code:** a small **Rust core** (data model, rules, sync, importers, settings) bound to
  C++ (desktop and Android, whose Java reaches it through JNI) and Swift (iOS). This gives us one
  set of rules and one sync engine across three very different shells; the Chromium platforms also
  share our C++ engine code (section 4). Content blocking uses each engine's own blocker with the
  same filter lists: Chromium's subresource filter on desktop and Android, WebKit content rules on
  iOS.
- **Privacy:** block third-party cookies, a **built-in native ad/tracker blocker** (not an extension:
  Manifest V2 is now gone from Chrome, and extensions don't exist on mobile), tracking-parameter
  stripping, no telemetry, no Google services, HTTPS-First.
- **Sync without storing user data:** local-first, **end-to-end encrypted**, with two transports:
  (1) direct device-to-device and (2) the user's own cloud storage (iCloud / Google Drive / Dropbox /
  WebDAV / any synced folder). We run no sync server. No accounts, no emails, no passwords: devices
  pair by QR code.
- **Screen layout & interaction** follow Arc's sidebar-first approach — see [ux.md](ux.md); how the
  desktop sidebar is built is in [desktop-ui.md](desktop-ui.md).
- **Open source** under MPL-2.0 (section 13).
- **Principle for staying small:** prefer *build flag off* → *feature/pref off by default* → *hide in
  UI* → *patch code out*, in that order. Every line we patch must be rebased every 4 weeks, forever.

---

## 2. Goals

1. Minimal, fast, low-memory browser on all five platforms.
2. Private by default: no tracking, no telemetry, no vendor account.
3. A small set of distinctive features (spaces, peek preview, little window, flexible tabs, media).
4. Minimal server footprint: **we never hold readable user data.**

---

## 3. Platform reality

| Platform | Engine | Shell / UI | Extensions | Notes |
|---|---|---|---|---|
| macOS | Chromium (Blink/V8) | Chromium Views (C++) | Chrome Web Store, MV3 | Sign + notarize; Sparkle-style updates; a `.dmg` download or a Homebrew cask |
| Windows | Chromium | Chromium Views | Chrome Web Store, MV3 | Code signing; own updater |
| Linux | Chromium | Chromium Views | Chrome Web Store, MV3 | x64 and arm64, on ungoogled-chromium-portablelinux; .deb and .rpm from our own apt and dnf repos, and Flathub; no AppImage |
| Android | Chromium fork | Java, on Chromium's Android app | None | Play Store + F-Droid/APK |
| ChromeOS | The Android build | The Android build's | None | The Android app from Google Play, in a window, with the sidebar layout when wide; Play serves its arm64 and x64 builds, for both kinds of Chromebook. The Linux build, with extensions, also runs in ChromeOS's Linux environment (Crostini) where the user turns it on |
| iOS / iPadOS | **WebKit (WKWebView)** — required | Swift (UIKit/SwiftUI) | None (third-party browsers can't load Safari extensions) | App Store |

**iOS detail.** Since iOS 17.4 Apple allows other engines (via BrowserEngineKit and a special
entitlement) **only for apps distributed in the EU**, and since iOS 26.2 also in Japan. Those builds
must be region-specific and the engine must take security updates within tight deadlines. Nobody has
shipped Blink on iOS so far. We should not attempt it; WebKit gives us good privacy (Intelligent
Tracking Prevention) and native content-blocking rules anyway.

**Consequence:** "Chromium browser" is true on four platforms. On iOS we are a WebKit browser with the
same UI concepts, the same Rust core and the same sync.

---

## 4. Architecture

```
┌─────────────────────────── Little Browser ───────────────────────────┐
│                                                                       │
│  Desktop shell (C++ Views)  Android shell (Java)        iOS (Swift)   │
│  macOS, Windows, Linux      on Chromium's Android app   WKWebView     │
│        │                            │                    │            │
│  ┌─────┴────────────────────────────┴──────┐             │            │
│  │ Chromium layer (C++ in lb/, patches):   │             │            │
│  │ ad blocker, element hiding, tracking    │             │            │
│  │ params, prefs, saved tabs; JNI for Java │             │            │
│  └───────────────────┬─────────────────────┘             │            │
│                      └──────────┬─── FFI (cxx / UniFFI) ─┘            │
│                                 │                                     │
│                     ┌───────────┴───────────┐                         │
│                     │    lb-core (Rust)      │                        │
│                     ├────────────────────────┤                        │
│                     │ data model: spaces,    │                        │
│                     │  profiles,             │                        │
│                     │  tabs,                 │                        │
│                     │  settings, addresses   │                        │
│                     │ sync engine (CRDT+E2EE)│                        │
│                     │ transports: P2P, BYO   │                        │
│                     │  storage, file export  │                        │
│                     │ filter lists →         │                        │
│                     │  WKContentRuleList     │                        │
│                     │  (iOS content          │                        │
│                     │  blocker)              │                        │
│                     │ importers (Chrome-     │                        │
│                     │  family profiles, Arc) │                        │
│                     └────────────────────────┘                        │
└───────────────────────────────────────────────────────────────────────┘
```

Every platform has three layers, and a rule goes in the lowest one whose types it needs:
**lb-core** (Rust, all five platforms: rules and data on plain types), the **Chromium layer**
(C++ in our `lb/` tree and engine patches, on every Chromium platform: the ad blocker, element
hiding, tracking parameters, pref defaults, saved space tabs, the lb-core binding) and the
**shell** (Views on desktop, Java on Android, Swift on iOS). A new platform adds a shell, not a
second copy of the rules. What each layer holds and the shared repository layout are in
[android-ui.md](android-ui.md) ("What is shared, and where").

### 4.1 Desktop: how we fork Chromium

**How the fork is structured:**
- Base: upstream Chromium **stable** + the **ungoogled-chromium** patch set (BSD-3) as an upstream
  dependency. That patch set already removes Google sign-in, sync, telemetry, field-trial downloads and
  most background calls to Google. It is maintained by a community, so we inherit their rebases.
- Exceptions to the base patch set: ungoogled-chromium removes Safe Browsing and cuts extensions
  off from the Chrome Web Store; we **keep** Safe Browsing in standard mode and the store (install
  and update), so we skip or revert those patches (`desktop/README.md`).
- Our own code is licensed **MPL-2.0**, which lets us reuse Brave and adblock-rust code and is
  safe for App Store distribution.
- Our code lives in a **separate source tree** (`lb/`) that hooks into Chromium through as few
  and as small patches as possible (Brave's `brave-core` model: override files + thin patches).
  A patch changes engine code or view code, never both, so the engine half can serve Linux,
  Windows and Android as it is; patches for one platform's files are tagged for it
  (`desktop/patches/README.md`). Data-model rules every platform needs live in `lb-core`.
- Each desktop platform is one entry (`desktop/platforms/<name>.sh`): its ungoogled-chromium
  platform repo (macOS: ungoogled-chromium-macos; Linux: ungoogled-chromium-portablelinux), tarball
  and toolchain download, icons, pre-build tools and packaging. Every platform is on the same
  Chromium version and shares one desktop patch series. A platform repo that hasn't tagged the
  pinned release yet stays on its tag for an older one, and our rebased copies of its patches that
  no longer apply are in `desktop/carried/<platform>`, made for that tag (its `TAG` file), until
  it tags the release. Fetching,
  patching, domain substitution and the GN/Ninja build are shared, so a new platform is one more
  entry plus its args file and CI job.
- Release cadence: follow Chromium stable (new major every 4 weeks); ship security point releases
  within **days** of upstream, because Chromium security fixes become public in the source tree.

**UI technology:** Chromium Views (C++) for the window frame, sidebar, tab strip, peek overlay and
little window. It's cross-platform and much lighter than a web-based UI (Vivaldi-style). Settings and
other rarely used pages are WebUI (HTML), as in Chrome. The sidebar sits on upstream's vertical tab
strip, with Chromium's toolbar moved into its top (tabs on top and little windows keep it above the
page); see [desktop-ui.md](desktop-ui.md).

**User data** lives in its own folder, never Chromium's: on macOS
`~/Library/Application Support/Little Browser` (the admin initial-preferences file and the system
NativeMessagingHosts folder move with it). Windows and Linux follow with their builds.

### 4.2 Android

Android is a Chromium fork (the Brave/Cromite model). It shares the engine, our C++ engine code
and the engine patches with desktop, gives full cookie and network control, runs the native
blocker in the network stack, and already has incognito, DevTools over USB, PiP and media
notifications. The cost is a large build and our own Java shell, kept small by building on
Chromium's own Android models and views (tab model, tab groups, pinned and vertical tabs, the
link-preview sheet, Custom Tabs); how, and how each macOS feature maps to Android, is in
[android-ui.md](android-ui.md). There is no interim System WebView app: a WebView app can't keep the privacy promise (request blocking only
through `shouldInterceptRequest`, no cosmetic filtering at engine level, weaker incognito
isolation).

The Android build today is Chromium's own `chrome_public_apk` from a gclient checkout (the source
tarball has no Android SDK or NDK), at the Chromium version every platform pins
(`chromium/VERSIONS`), with our app ID, the engine patches every Chromium platform shares and our
C++ tree (`chromium/`), and our own Android privacy patches (`android/patches/`): no automatic
requests to Google and the desktop's privacy defaults. It is not based on ungoogled-chromium,
which has no maintained Android platform repo and tests its patches on desktop only. It builds on
Linux x64 only. Where it falls short of section 5 is listed in `android/README.md`.

### 4.3 iOS

Swift app, `WKWebView`, UIKit for the browser chrome (SwiftUI for settings). Key building blocks:
`WKContentRuleList` (compiled from the same filter lists by the Rust core), `WKWebsiteDataStore`
(persistent per profile / `nonPersistent()` for incognito), navigation policy decisions that strip
tracking parameters with the core's rules, `WKUserScript` for cosmetic tweaks, `isInspectable` for
Safari Web Inspector.

### 4.4 Rust core

- Exposed through **cxx** (C++) to the Chromium platforms, desktop and Android, whose Java calls
  the same C++ binding through Chromium's JNI generator (`jni_zero`), and through **UniFFI** to
  Swift on iOS, Mozilla's pattern for Firefox's shared components. Inside Chromium the C++ route
  needs no extra runtime or toolchain.
- Content blocking: desktop (and Android) use Chromium's own **subresource filter**, fed the
  filter lists the browser downloads itself; it blocks network requests, not page elements. Which
  lists, when to download them, which lines apply and how uBlock Origin's syntax is read are the
  core's (`adblock.rs`); each shell turns the prepared rules into its engine's format
  (desktop: `chromium/lb/browser/adblock`). Element hiding, which Chromium's filter doesn't do, is
  the core's own (`element_hiding.rs`): it indexes the lists' CSS hiding rules, and the desktop
  renderer inserts them into each page. On iOS the core will convert the same lists into WebKit
  content-blocker JSON. Brave's adblock-rust isn't used: Chromium doesn't vendor it.
- The rules every shell shares are the core's too: a new space's defaults and colours, which
  space a window opens on and how saved tabs are ordered (`spaces.rs`), the command bar's ranking
  (`command_bar.rs`), the search engine choice (`search_choice.rs`), what closing a pinned tab
  does, which tab to show, tab names and pinned links (`tabs.rs`), pinned groups
  (`pinned_groups.rs`), the load progress line (`load_progress.rs`) and the password managers first
  run offers (`password_manager.rs`). Shells
  keep their saved forms and their own types around them; the Chromium platforms reach them
  through `chromium/lb/core_bridge/rules.rs` and `tabs.rs`, and Android's Java through JNI on top
  (`chromium/lb/android`).
- Storage: SQLite per profile.
- **In the desktop build** the core is compiled by Chromium's own Rust toolchain as a GN
  `rust_static_library` (`fetch.sh` links `src/lb_core` to `core/lb-core`, as it links `src/lb`).
  The C++ binding is a separate small crate in `chromium/lb` with a `cxx` bridge of plain structs,
  so the core itself stays plain Rust and its cargo builds need no C++ compiler. The core's
  dependencies are limited to crates Chromium already vendors, at Chromium's versions and
  features, so no new third-party code enters the browser: `serde_json` reads other browsers'
  JSON files for import. Cargo builds use the crates.io release of the same version.
- The importers do no file or SQLite access themselves: the shell passes in file contents and the
  rows of its queries, so they need no SQLite binding and are tested with plain strings.
- On desktop the core is not the source of truth for Chromium's own models (bookmarks, prefs). We
  bridge: Chromium `BookmarkModel` / prefs ⇄ core via observers, and the core does sync.

---

## 5. Privacy and security baseline

| Area | Default | Notes |
|---|---|---|
| Third-party cookies | **Blocked** | Plus Chromium's storage partitioning. Google abandoned its own plan to deprecate them, so this is on us. |
| Ads & trackers | **Native blocker on** | EasyList, EasyPrivacy, uBlock filters and Peter Lowe's list, downloaded from their maintainers over HTTPS every 4 days (they aren't signed). Desktop and Android: Chromium's subresource filter blocks matching requests on every site, and element hiding hides what is left of an ad (an empty slot, an "Advertisement" label) with the lists' CSS rules: a site's own rules, and generic ones for the class and id names a page uses. Rules that need script (scriptlets, uBlock Origin's procedural operators) aren't applied, since a list could then run code in every page. Ads can be allowed per site, which turns off both: the site-info panel's "Cookies and site data" has an Ads switch, the command bar has "Allow ads on this site" (desktop), and Settings → Site settings → Ads lists those sites. No per-site record of the blocking is kept. |
| Tracking parameters | Stripped | A page navigation, and each redirect along the way, loses `utm_*`, `fbclid`, `gclid`, `mc_eid` and other parameters that only track (lb-core's built-in list, updated with each release); the address bar and history show the clean address. Iframes, a page's own requests and forms sent with POST keep theirs. There is no per-site exception: the list holds only parameters that don't change what a page shows. Bounce-tracking mitigations on. |
| Fingerprinting | Reduce | Reduced user-agent (upstream), block known fingerprinting scripts via lists. Brave-style randomisation ("farbling") is a later, separate project. |
| HTTPS | HTTPS-First, Balanced mode | Chromium's own default, kept. Pages load over HTTPS, with a warning before a site opens over plain HTTP, except where HTTPS can't be expected (local network names). Strict mode, which warns for every HTTP site, is in Settings → Privacy and security → Security. |
| DNS | System resolver, with DNS-over-HTTPS upgrade when available | User can pick a provider. |
| Telemetry | **None** | No UMA/UKM, no field trials from Google. Crash reporting is opt-in. |
| Google services | Removed | Sign-in, sync, Lens, on-device AI models, Google-hosted suggestions, promos. Help (the Help menu, its shortcut, Settings' "Get help", Android's Help & feedback) opens our site's guide, littlebrowser.app/features, not Google's Chrome help. |
| Search | **No default — choice screen on first run** | Offer privacy-respecting engines first (e.g. DuckDuckGo, Brave Search, Startpage), plus the mainstream ones. Search **suggestions off by default** (each keystroke would go to the provider). |
| Safe Browsing | **Standard mode on** | Local database of hash prefixes; only a short hash prefix is sent to Google on a match, never the URL. "Enhanced" (real-time) mode removed. The threat lists need an agreement with Google; until it is in place the database stays empty ([legal/safe-browsing.md](legal/safe-browsing.md)). |
| Site isolation | **On** | Costs memory but is our main defence against Spectre-class attacks. Not negotiable. |
| Extensions | Chrome Web Store, **MV3 only**, updated without pings | Install from the store's pages and update automatically from it, as in Chrome. An update check sends, per extension: its id and version, whether it is enabled (and why not), how it was installed, its install date and store cohort, and hashes of update files the browser already has; and once per check: the browser version, OS and its version, architecture, language and whether the computer is in a managed domain. No hardware details, no active-user or roll-call pings, no install ids, no install/update/uninstall events. Extensions not from the store that name no update server are checked against the store too, as in Chrome. The store page gets no referrer chain (the pages that led to it); as in Chrome, it can see which extensions are installed and turn them on or off (`chrome.management`), and extensions can't see or block its requests. Chrome removed the last Manifest V2 switches in mid-2026. Keeping MV2 alive means patching code upstream has deleted, every release. Our native blocker makes it unnecessary; uBlock Origin Lite (MV3) still works for those who want it. |
| Incognito | Extensions off by default, all third-party storage blocked, wiped on close | |

---

## 6. Performance and memory

The engine dominates memory, so savings come from **running less** and **sleeping more**, not from
magic. Targets must be measured, not promised.

**Run less**
- Release builds: official build, PGO, ThinLTO, no symbols in shipped binaries.
- Remove or default-off: on-device AI model downloads (multiple GB), Lens, Translate, Cast/Media
  Router (opt-in), Google sync/sign-in, real-time Safe Browsing, field trials, promos, shopping,
  reading list, side-panel features we don't use.
- Lighter UI: Views, not a web-based UI.

**Sleep more**
- Memory Saver on by default; tabs in **inactive spaces** are discarded after N minutes
  (configurable), pinned tabs keep only their state.
- Lazy session restore: restore tabs as placeholders, load on first focus.
- Freeze background tabs that are not playing media or holding a WebRTC/WebSocket connection.
- Preloading off by default (ungoogled-chromium's default): a page loads only when it is opened,
  so no site is contacted, and no hidden page runs, ahead of a click. Settings → Performance →
  Preload pages can turn on standard preloading.

**Measure**
- Benchmarks in CI on every rebase: Speedometer 3, memory at idle / 10 tabs / 50 tabs, startup time,
  binary size. Compare against same-version Chrome and Brave. Block releases on regressions.
- Targets: idle memory ≥ 20% below same-version Chrome with the same
  tabs; cold start not slower than Chrome.

---

## 7. Features

Legend: ✅ planned for the platform · 🟡 adapted · ⏳ later · ❌ not on this platform

Built so far, on macOS desktop: spaces and profiles, the command bar, the first-run search-engine
and password-manager choices, Chrome Web Store extensions (MV3), the ad blocker (network filtering),
Peek, the little window, tab groups and split view (Chromium's own), Safe Browsing in standard mode,
the quit warning, the updater, import from other browsers (§7.6), and everything Chromium already
provides (incognito, DevTools, PiP). On Android: spaces and profiles (a window per profile),
the phone shell (the bar at the bottom, search, home, the spaces sheet), the tablet
sidebar on Chromium's vertical tabs, Peek, the little window, the first-run choices, the ad blocker,
Safe Browsing settings in standard mode and bookmarks file import. The rest of the table is
specified but not built. How Android gets each macOS feature, and how far each is built, is in
[android-ui.md](android-ui.md) ("Features, macOS → Android").

| Feature | Desktop | Android | iOS |
|---|---|---|---|
| Spaces & profiles | ✅ | 🟡 swipe between | 🟡 swipe between |
| Peek (link preview overlay) | ✅ Shift+click | 🟡 long-press → sheet | 🟡 long-press → sheet |
| Tab position left/top | ✅ | 🟡 address bar top/bottom | 🟡 address bar top/bottom |
| Little window | ✅ | 🟡 as Custom Tabs provider | ⏳ |
| Import from other browsers | ✅ | 🟡 file / via sync | 🟡 file / via sync |
| Incognito | ✅ | ✅ | ✅ |
| Form autofill | ✅ addresses | 🟡 OS autofill + addresses | 🟡 OS AutoFill |
| Developer tools | ✅ built-in | 🟡 remote over USB | 🟡 Safari Web Inspector |
| Picture-in-Picture | ✅ | ✅ | ✅ |
| Streaming-site compatibility | ✅ | ✅ | ✅ |
| Update check and prompt | ✅ | 🟡 via the app store | 🟡 via the App Store |

### 7.1 Spaces and profiles
- A **space** = name, icon/colour, its own pinned and today tabs, and the **profile** it runs in.
- A **profile** = one Chromium profile: logins, cookies, history and extensions.
  Profiles are named (Arc model). Everyone starts with the **default profile** and all spaces share
  it, like Arc Spaces. A space can switch to another profile or a new one (e.g. "Work" vs
  "Personal" Google accounts); **several spaces can share a profile**. Each extra profile costs
  memory, so "New profile" explains that. A new profile starts with empty cookies (we don't copy
  logins across).
- Switch: Ctrl+1…9, Ctrl+Option+←/→ (Linux: Ctrl+Shift+1…9, Alt+Shift+←/→), the footer
  or a swipe on the sidebar. Inactive spaces' tabs sleep (section 6).
- On the desktop, windows of one profile can share a space (a new window opens on its opener's):
  one list of tabs, pinned and today, each page open in one window at a time (ux.md §5). Android
  has one window per profile.
- Chromium has tab groups and "saved tab groups"; we build spaces as our own model in the core and
  use Chromium profiles for logins, not tab groups.

### 7.2 Peek (quick preview overlay)
- Trigger: Shift+click. Not built yet: other triggers as a setting (Alt+click, middle-click,
  long-press), and the rule that links from a pinned tab that leave its site open in Peek (Arc does
  this).
- UI: a floating card over the current page, as tall as the window and a little narrower than the
  page, over the dimmed window, with the page's site above it and round buttons beside it:
  "close", "open as tab", "open in split view" (Esc / ⌘W / click outside also close it). Scrolling
  and interaction work inside it.
- Implementation: a separate `WebContents` with the helpers a tab's page needs from its first load
  (ad blocking, passwords, ...) and a popup blocker of its own (Chromium's blocks only in tabs),
  hosted in a child widget over the whole window; on
  "open as tab" we **move** that `WebContents` into the tab strip, so nothing reloads
  (desktop-ui.md).
- Mobile: long-press on a link → on iOS the system link-preview menu via `WKUIDelegate` with our
  actions added; on Android our bottom-sheet Peek (ux.md §10).

### 7.3 Tabs with configurable position
- **Left or top only** — exactly what upstream Chromium supports (Chrome shipped native vertical
  tabs in 2026). We add no layout patches; we only expose the choice in our settings and make sure
  our sidebar (space switcher) sits with the vertical tab strip.
- If upstream later adds more positions, we get them for free.
- Mobile: address bar at the bottom by default (top as an option), home with page
  previews; tablets use the sidebar layout when wide (ux.md §10).

### 7.3a Tab groups
- Manual, Arc-style groups among today's tabs, one-click suggestions by project/site, optional
  auto-grouping; full behaviour in ux.md §6.1.
- Built on **Chromium's own tab groups** (tab group model + saved tab groups), so extensions
  (`chrome.tabGroups`), session restore and open-tab sync keep working; no parallel model.
- The project/site key uses the Public Suffix List (already in Chromium) plus a small built-in list
  of shared hosts in `lb-core`, so iOS and Android group the same way.

### 7.4 Little window
- A minimal window with **no tab strip**: just the page and a compact address/actions bar.
  Shortcut ⌥⌘N (Linux: Ctrl+Alt+N, and the ⋮ menu's "New little window"), through the command
  bar.
- Links coming from **other apps** (mail, chat, `open <url>`) open in a little window, not the
  main window.
- "Open in ‹space›" turns it into a normal tab without reloading (same `WebContents` move).
- Built on Chromium's popup window type: its one-row toolbar (address only) plus our two buttons.
- Android equivalent: serve **Custom Tabs** for other apps — a small overlay browser that other apps
  open, which is exactly the "little window" idea on mobile.

### 7.5 Pinned tabs and tab groups
- Per space, shown as list rows (icon and title) under the space name; groups (Arc-style folders)
  among the today tabs are Chromium's own tab groups. Chromium can't group pinned tabs, so groups
  among the pinned tabs (pinned groups, ux.md §6.1) are our own, over Chromium's pinned tabs: the
  tabs stay pinned for Chromium and extensions, and the sidebar draws the group.
- Pinned tabs and groups are saved with the space (Local State, section 8 for sync).

### 7.6 Import
- What the user sees, and what comes from which browser: [ux.md](ux.md) §13. Desktop imports from
  Chrome-family browsers (Brave, Chrome, Chromium, Edge, Opera, Vivaldi) and Arc, with their
  profiles, spaces and tabs, Firefox, Safari, Safari's export file and bookmarks HTML. Mobile imports
  a bookmarks HTML file, or (simplest) syncs from a desktop.
- **No passwords or payment cards**: users move passwords with their password manager's own
  import. **Cookies only when asked** (unticked by default): reading them means decrypting another
  browser's data with its key from the macOS keychain, and macOS asks first; on Linux from the
  desktop's keyring through the Secret Service, or KWallet on KDE, which may ask to be unlocked.
- **lb-core reads and decides.** Its `import` module parses Chrome-family `Local State`
  (profiles), `Bookmarks` and `Preferences` (extensions), and Arc's `StorableSidebar.json` (spaces,
  pinned tabs with their folders, unpinned tabs, Favourites); it takes the rows of `History`,
  `Web Data` (search shortcuts, addresses) and `Cookies` as plain structs. Out comes an import plan in our own terms:
  spaces and profiles, tabs, a bookmark merge against the existing tree, history pages, search
  shortcuts, addresses, extension ids, cookies. The table of browsers and where each keeps its data
  is in lb-core too.
- **The shell reads files and writes the plan.** It copies a profile's files to a temporary folder
  (so the other browser can stay open), runs the SQL queries on the copies, reads the keychain (or
  on Linux the keyring) and decrypts cookies, and writes the plan through its engine's own services. Desktop details:
  [desktop-ui.md](desktop-ui.md) "Import".
- **Chromium's importers stay** for Firefox, Safari's bookmarks and bookmarks HTML (they run in a
  utility process); Safari's export file is unzipped, its bookmarks file goes to Chromium's
  bookmarks-file importer and lb-core reads its `History*.json` files (one per Safari profile). Their bookmarks go through the
  same merge as ours. Chrome-family open tabs come from the browser's session files,
  read with Chromium's session code because the format is Chromium's own; lb-core decides where
  the tabs go.
- Safari's bookmarks need Full Disk Access; without it, the dialog points to Safari's export.

### 7.7 Incognito
- Desktop/Android: Chromium off-the-record profile + the stricter defaults in section 5.
- iOS: `WKWebsiteDataStore.nonPersistent()`; app switcher snapshot blurred; optional Face ID lock.

### 7.8 Form autofill
- Desktop: Chromium address autofill, **off by default** (`chromium/lb/browser/prefs/pref_defaults.*`),
  so a form gives no "Save address?" prompt; Settings' "Save and fill addresses" turns it on. The
  import dialog brings addresses along only while it is on. **Payment cards disabled**, **password manager disabled and
  hidden** (pref off + UI removed, rather than deleting code — far cheaper to maintain): Settings'
  page is "Autofill", with no Password Manager card and no "Related services" (Password Manager,
  Google Wallet, Google Account), and "You and Google" is "Profile", with no sign-in, sync, Google
  services or Google Account rows (`desktop/patches/lb/settings-no-google-ui.patch`). Passwords
  are an extension's job: on first run the user can pick 1Password, Bitwarden or Proton Pass, which
  installs from the Chrome Web Store after Chromium's install prompt ([ux.md](ux.md) §12).
- Android: Android Autofill framework (password managers plug in here) + Chromium addresses.
- iOS: system AutoFill (contacts, passwords from third-party credential providers). Behaviour inside `WKWebView` must be verified.

### 7.9 Developer tools
- Desktop: Chromium DevTools as-is.
- Android: remote debugging over USB (`chrome://inspect` on a desktop).
- iOS: `WKWebView.isInspectable = true` → Safari Web Inspector on a Mac. Optional later: an
  on-device console for quick checks.

### 7.10 Picture-in-Picture
- Desktop: Chromium video PiP and Document PiP are built in. We add (a) a "pop-out" button that
  appears on hover over any playing video, and (b) **auto-PiP** when you switch tab/space while a
  video is playing (per-site setting, on by default for video sites).
- Android: Chromium's PiP when leaving the app during video; extend it to non-fullscreen video.
- iOS: `allowsPictureInPictureMediaPlayback`, an `AVAudioSession` in playback mode and the "Audio,
  AirPlay and Picture in Picture" background mode (iOS requires this mode for PiP itself; we do
  **not** use it to keep hidden pages playing).

### 7.11 Background and lock-screen playback — not supported
We do not work around sites that pause media when the page is hidden.
Whatever the engine does by default stays as it is (e.g. desktop tabs keep playing in the
background; mobile sites that pause themselves stay paused).

### 7.12 Streaming-site compatibility (YouTube, Twitch, BiliBili, Vimeo, Dailymotion, …)
These sites need standard web media features, all present in Chromium/WebKit if we build them in:

| Need | Desktop | Android | iOS |
|---|---|---|---|
| H.264 / AAC | Build with proprietary codecs; OS decoders on Mac/Win; on Linux ffmpeg's own decoders, in the browser (§13) | OS decoders | Native |
| VP9, AV1, Opus | Built in | Built in | Built in (AV1 depends on device hardware) |
| HEVC (used by some BiliBili streams) | Hardware decoders via OS, where available | Hardware decoders | Native |
| HLS / DASH (Media Source Extensions) | Built in | Built in | Built in (HLS native) |
| DRM — Netflix, Disney+, Spotify, paid YouTube content | **Widevine, off until first use**: licensed and signed, but downloaded from Google only after the user agrees on the first site that needs it | Widevine via the OS | FairPlay via WebKit, works out of the box |

**DRM details.** Paid streaming sites send encrypted media; the browser decrypts it through the
EME web standard using a closed-source Content Decryption Module (CDM). Streaming services only accept
Widevine (Google), FairPlay (Apple) or PlayReady (Microsoft). For desktop we need: (1) a Widevine
licence agreement with Google (small browsers report long waits); (2) a
Widevine-approved ("VMP") signature on our Windows/macOS binaries, without which most services refuse
to play or drop quality; (3) the CDM download, served by Google and only triggered when a site needs
it **and** the user agrees ("This site needs Widevine from Google. Enable?"). Expect third-party
desktop browsers to be capped at roughly 720p–1080p by services; 4K usually needs hardware DRM.
On Linux the CDM exists for x64 only: Google publishes none for Linux arm64, so there a site that
needs DRM is told it can't play, instead of being asked to download Widevine. The Linux CDM has no
VMP, so Linux needs no signature, and services cap it lower still.
Mobile needs none of this. Application process, checklist and drafts: [legal/widevine.md](legal/widevine.md).

Plus:
- Make sure the content blocker doesn't break players (sites fight ad blockers; filter lists need
  fast updates — ship list updates independently of browser releases).
- A **compatibility test matrix** (the sites above + Netflix/Spotify with Widevine enabled) runs before each
  release: playback, seeking, quality switch, fullscreen, PiP, live streams.

### 7.13 Update check and prompt
The desktop browser checks for a new version and asks the user to update. On macOS that is
Sparkle (`chromium/lb/browser/update/`), which `package-macos.sh` adds to a release: it reads the
update feed (§9, §14) every four hours while the browser runs. When a newer version is out it shows
its small update window once the user is in the browser: right away if the browser was just opened
or the computer was idle, otherwise the next time the user comes back to the browser, so it never
takes the keyboard mid-typing. The window, and the download's progress after it, stays above the
front browser window, also after a click in that window; when that window closes it comes back
above the next one. The browser's own dialogs, bubbles and menus still open above it. It offers **Install Update**, which downloads it, checks its EdDSA signature against
the key built into the app (and its Apple signature) and offers to restart into it; **Remind Me
Later**; or **Skip This Version**. Later holds that version back for a day. A security release says
it is an important update, can't be skipped, and asks again at the next check. The restart into an
update doesn't ask "Quit Little Browser?". The check sends only the current version and platform
(Sparkle's user agent); Sparkle's system profile is off. The app menu has **Check for
Updates…** right after About Little Browser, and the About page has a button of the same name next
to the version: the user's own check, which shows Sparkle's progress, then "You're up to date" or
the update window, also for a version put off with Later. Development builds have no updater, and
neither shows.
A copy installed with Homebrew (§14) updates itself the same way: its cask says so
(`auto_updates`), so `brew upgrade` leaves it to the browser. Windows will get our own updater.
Linux updates come from our apt and dnf repos or from Flathub, so there the prompt points to the
package manager or Flatpak instead of updating itself; no Linux package updates itself. Android and iOS
leave updates to the app stores.

---

## 8. Sync without storing user data

### 8.1 The problem
Chromium's sync talks to Google; our iOS app isn't Chromium anyway. We need our own sync, and we
don't want a server that holds user data.

### 8.2 Transports
**Local-first, end-to-end encrypted, transport-agnostic.** The Rust core keeps an encrypted change
log; a transport just moves opaque encrypted blobs. We run no server that stores user data.

| Transport | Our servers | Works when devices are never online together | Cross-ecosystem (iPhone ↔ Windows) |
|---|---|---|---|
| **A. Device-to-device** (LAN discovery + internet hole-punching, relayed if needed) | Only a relay that forwards encrypted bytes and stores nothing | ❌ | ✅ |
| **B. User's own cloud storage** (iCloud Drive, Google Drive, Dropbox, OneDrive, WebDAV/Nextcloud, any synced folder) | None | ✅ | ✅ if the user has a common provider |
| **E. Export/import file** (manual fallback) | None | ✅ | ✅ |

- **A** gives instant sync when devices are online together.
- **B** serves devices that are never online at the same time (most phones).
- Known gap: a user with no shared cloud storage whose devices are never online together only
  syncs when both are open; the UI says so and suggests B.
- Connecting devices across the internet usually needs a relay that forwards encrypted bytes
  (stores nothing). We use the public relays of the P2P library we pick (e.g. iroh) as a fallback
  and let users set their own; LAN-only works with no relay at all.

### 8.3 How it works
- **Pairing:** the first device generates a random sync key. Adding a device: show a QR code on one
  device, scan with the other; a short-code fallback for desktop↔desktop. Pairing uses an
  authenticated key exchange, so the relay never learns the key.
- **Recovery:** optional recovery phrase (24 words). If you lose every device and the phrase, the
  synced data is gone — that's the price of us holding nothing, and the UI must say so clearly.
- **Removing a device:** rotate the key and re-share it with the remaining devices.
- **Merging:** a CRDT so devices can edit offline and merge without conflicts. Bookmarks
  need a *movable tree*. The CRDT library is not chosen yet: candidates are **Loro** (has a
  movable-tree type) and **Automerge** (both Rust), with simple last-writer-wins records with hybrid logical clocks for flat data as the fallback.
- **Encryption:** XChaCha20-Poly1305 for payloads, keys derived per data type; metadata (sizes,
  timings) padded/batched to leak less.
- **Mobile background limits:** iOS gives apps little background time, so phones sync mainly when
  the app opens; that's why B matters for phones.

### 8.4 Firewalls, NAT and VPNs

| Transport | Behind firewall / NAT / VPN | Why |
|---|---|---|
| **B — own cloud storage** | Works on almost any network | Each device only makes normal outbound HTTPS to the provider; devices never connect to each other |
| **A — device-to-device**, tried in order: | | |
| 1. Same LAN (mDNS discovery) | Works unless a VPN blocks local traffic (common with corporate VPNs) | Direct local connection |
| 2. Direct over the internet (hole punching) | Works through most home/mobile routers; often fails on strict corporate NAT, carrier-grade NAT, some VPNs | Both devices dial out at the same moment |
| 3. Relay fallback | Works almost everywhere | Both devices make outbound HTTPS to the relay, which forwards ciphertext only and stores nothing |

Where sync can still fail:
- **Locked-down corporate networks** (allow-lists, TLS interception that rejects non-browser
  traffic): relay/provider may be blocked → recommend B with an allowed provider.
- **Censored networks** blocking relay or provider domains → user-configured relay or WebDAV server.
- **Devices never online together** → only B helps.

**Do we run servers for this? No.**
- **WebDAV:** never ours. It's one option for users who already have one (Nextcloud, NAS, hosting
  provider). Most users pick iCloud / Google Drive / Dropbox / OneDrive.
- **Relay: we host our own** as the default, with the library's public relays as a fallback and a
  user-configurable relay URL. The relay stores nothing and only forwards end-to-end-encrypted
  bytes.
  - What it is: a single open-source binary (e.g. iroh's relay) behind HTTPS on port 443, plus STUN
    for hole punching. Stateless, so instances can be added or replaced freely.
  - Deployment: 2–3 small cloud VMs in different regions (e.g. EU, US, Asia), DNS per region,
    automatic TLS certificates, health checks. Only *relayed* sessions cost bandwidth; most syncs are
    direct or via cloud storage, and sync payloads are small.
  - Privacy: the relay sees IP addresses, timing and sizes of encrypted traffic. Policy: **no
    request logging**, only aggregate metrics (connections, bytes); publish this in the privacy policy.
  - Abuse: per-device rate and bandwidth limits; only paired devices (authenticated keys) can open
    relayed connections, so it can't be used as a general-purpose proxy.
  - Ops: a small but permanent cost (VMs + bandwidth + on-call for outages). Config and deployment
    scripts live in this repo so others can run identical relays.
- Risk: relay outage → sync falls back to public relays, direct connections, or cloud storage.

UX: sync settings show the route in use per device (**Local · Direct · Relayed · Cloud**) and a
clear message when no route works, suggesting cloud storage.

The chosen P2P library must be tested behind a corporate VPN, on hotel/captive Wi-Fi, and on mobile
carrier networks.

### 8.5 What syncs

| Data | Default | Note |
|---|---|---|
| Bookmarks | On | |
| Spaces, profiles & pinned tabs | On | Space layout only on desktop; logins don't sync |
| Open tabs | On | "Send tab to device" for free |
| Settings | On | Platform-specific settings stay local |
| Autofill addresses | Opt-in | |
| History | **Off** | Large and sensitive; opt-in, last 30 days |
| Extensions list | Desktop only, opt-in | Re-installs from Chrome Web Store |
| Passwords, cards | **Never** | That's the password manager's job |

---

## 9. Servers we still need (none hold user data)

| Purpose | What it is | Sees |
|---|---|---|
| Updates and downloads (desktop) | Static files on `downloads.littlebrowser.app` (S3 + CloudFront): the releases, `releases.json`, and on macOS one Sparkle feed per architecture, `updates/macos-arm64.xml` and `updates/macos-x64.xml`, with signed update files under `updates/` (later: Windows' equivalent, and Linux's signed apt and dnf repos; Linux's Flatpak is on Flathub, built from our released files). Homebrew installs download the same files, from a cask in our tap on GitHub (§14), which GitHub serves to `brew` | IP, version and platform. Its log keeps only each request's time, method, file, status and bytes sent (no IP address or user agent), for a week, to count downloads (§14) |
| Mobile distribution | App Store, Google Play, F-Droid/APK | — (store's own data) |
| Filter-list updates | Every 4 days, straight from the lists' maintainers: `easylist.to`, `ublockorigin.github.io`, `pgl.yoyo.org`; an hour later after a failed download | IP, version (the user agent); no cookies |
| Widevine DRM component | Downloaded from Google, only after the user agrees on first use | IP, version |
| Safe Browsing | Google's update API (hash prefixes only) | Hash prefixes, IP |
| Extensions (desktop) | The Chrome Web Store: its pages, the extension download, update checks to `update.googleapis.com` every few hours while extensions are installed, and `chromewebstore.googleapis.com` for the details of an extension being installed from the first-run password manager choice or an import, one another program installed, or one being repaired | IP, the update check's contents (§5): installed extensions' ids, versions, state and install dates, browser version, OS, language; the store page also sees which extensions are installed |
| Crash reports | **Opt-in** only, self-hosted | Crash dump |
| P2P relay for device-to-device sync — **ours by default** (2–3 regions), public/user relays as fallback | Forwards encrypted bytes, stores nothing, no request logs | IP, timing/size of encrypted traffic |

---

## 10. Engineering reality (cost)

- A Chromium source tree is ~15 GB plus 10–25 GB of output; a clean build took ~2.5 h on a 14-core
  M4 Pro. We need dedicated builders with build caching, plus macOS and Windows signing, from day
  one — see §14.
- Every 4 weeks a new Chromium major: rebase, fix patches, run the test matrix, release. Security
  point releases in days. This is **permanent** work: plan for 1–2 engineers on it, always.

---

---

## 11. Build status

| Area | State |
|---|---|
| macOS desktop | Builds and runs: sidebar, spaces and profiles, pinned tabs as a list, command bar, search-engine and password-manager choices, Chrome Web Store extensions (MV3), the ad blocker (network filtering), Peek, the little window, Safe Browsing (standard), branding, quit warning, the updater (Sparkle; in releases packaged with the update key), import from other browsers, tracking-parameter stripping, element hiding |
| Linux (x64, arm64) desktop | Builds in CI, with its unit tests, but hasn't been run as a browser yet: its platform entry (on ungoogled-chromium-portablelinux), its data folder and keyring name, the CI jobs that build both architectures on the x64 build runners (arm64's tests run on an arm64 runner), and the Linux halves of the macOS features (import, the window buttons in the title row, the hidden sidebar's edge, the little window's menu item and shortcut, the space keys, the quit warning) |
| Windows desktop | Not built: its platform recipe isn't wired up |
| Auto-PiP, on-demand Widevine | Specified, not built |
| `lb-core` | Data model, the sync `Transport` trait with an in-memory transport, the import readers, and the rules every platform shares (spaces, the command bar, filter lists and element hiding, tracking parameters, the search engine choice, pinned close and the tab to show, tab names and pinned links, pinned groups, the password-manager list); linked into the desktop and Android builds through `cxx` bridges, and reached from Android's Java through JNI |
| Android | Chromium with our privacy patches and app ID: build scripts, a patch check and build jobs in CI for arm64 (merge requests that touch the browser) and x64 (manual; Intel and AMD Chromebooks), on the `lb-linux-build` runner. It links our C++ tree, applies the engine patches every Chromium platform shares (`chromium/`), and has the engine's features: the ad blocker with element hiding and its per-site Ads switch, tracking parameters and the shared privacy defaults. `android-arm64` and `android-x64` build it and run its Robolectric tests, and the engine features work on a phone emulator. The shell has spaces, the bottom bar, search, the home, Peek, the little window, first run's password-manager question, a window per profile (reopened with its tabs, one entry in Recents), the tablet sidebar on vertical tabs and bookmarks file import; what is left of parity with macOS is in [android-ui.md](android-ui.md), in the order it is built |
| Sync, iOS | Not started |

The order of work is desktop, then Android (android-ui.md, "Order of work"), then iOS and sync.
Android comes first because it shares the engine and the Chromium layer with desktop, so each
desktop feature costs it a shell, not a rewrite. From then on a feature is built for every
platform supported at the time (AGENTS.md).

---

## 12. Main risks

| Risk | Impact | Mitigation |
|---|---|---|
| Rebase burden grows with every feature | Releases slip, security fixes late | Minimal patch policy (section 1), separate source tree, upstream features first (e.g. vertical tabs) |
| Sites break due to blocking | Users leave | Per-site toggle, fast list updates, compatibility matrix |
| Widevine licence slow or refused | Netflix/Spotify don't work on desktop | Apply early; desktop can ship without it if needed |
| Sync UX too hard without accounts | Low adoption of sync | QR pairing, clear recovery story, guided own-cloud-storage setup |
| Multi-profile on Android | Chromium's Android Java mostly assumes one profile | Each window's profile provider gives its own profile, and the window in front is the last used profile, so what asks for "the" profile follows it, as on the desktop (android-ui.md, Multi-profile) |
| iOS feature parity limits | Different behaviour across platforms | Document differences, same concepts not identical behaviour |

---

## 13. Open-source release

Little Browser is open source. What that means in practice:

| Topic | Plan |
|---|---|
| Licence | Our code: **MPL-2.0**. Chromium: BSD-3 (its third-party notices are generated into `about:credits`). Each file carries the MPL header. |
| Repository | Hosted on **GitLab**, which runs CI and releases. A **read-only mirror on GitHub** (`github.com/little-browser/little-browser`) carries the protected branches (`main`) and release tags; feature, fix and `bump/*` branches stay on GitLab. GitHub pull requests are off, because the next push would overwrite a merge there; GitHub Issues are on for bug reports. The **Homebrew tap**, `github.com/little-browser/homebrew-tap` (MPL-2.0), holds only the cask the release pipeline writes (§14), with its issues and pull requests off: reports go to the main repository. |
| Name and IDs | **Little Browser**; site **littlebrowser.app**. App IDs use its reverse: macOS `app.littlebrowser.LittleBrowser`, Android `app.littlebrowser.browser`; iOS takes the same `app.littlebrowser.` prefix. An app ID can't change after release without breaking updates and store listings. Logo and usage rules: `branding/`. |
| Contributions | **DCO** sign-off (`git commit -s`) rather than a CLA — lighter for contributors; see `CONTRIBUTING.md`. |
| Trademark | MPL grants no rights to the name or logo. Forks must rebrand (Firefox model). |
| What stays private | Code-signing keys, update-feed signing keys, the Homebrew tap's deploy key, app-store accounts, the Widevine licence and VMP certificate (forks need their own). |
| Closed parts we use | The Widevine CDM (downloaded from Google only on user consent); OS media decoders. Nothing closed is in our repo. |
| Filter lists | Not bundled; downloaded at runtime from their maintainers — keeps their licences (GPL / CC BY-SA) separate from ours. |
| Codecs | H.264/AAC are a **patent** question, separate from open-source licensing. macOS and Windows decode them with the OS's decoders. Linux has none, so its builds ship ffmpeg's own H.264/AAC decoders, as other Chromium-based browsers on Linux do, and we carry that patent risk. |
| Security | `SECURITY.md`: private reporting through GitHub's private vulnerability reporting; we follow Chromium security releases within days. |
| Trust | Publish build arguments and an SBOM per release; reproducible builds as a goal. |
| Governance | Core team decides for now; write a governance doc before accepting outside maintainers. |

## 14. Build and release pipeline

| Job | Runs on | When |
|---|---|---|
| Fast checks: Rust core, script lint, `patch-check` and `android-patch-check`, release bot | `lb-linux`: small AWS Linux spot | Every push and merge request |
| Chromium build, macOS arm64 and x64 | Macs of our own, one per architecture, each building natively: `lb-macos-arm64` (Apple silicon) and `lb-macos-x64` (Intel), shell runners with a local compiler cache. The Apple silicon Mac signs both architectures' builds (§14, step 5), through a GitLab ID token (`LB_MACOS_SIGNING_ROLE_ARN`). Or, with `LB_MACOS_HOST` `ec2`, arm64 on an EC2 Mac host (mac2-m2pro) allocated per release by the `macos-arm64-host` job | **Release tags only**: hours per version bump; the x64 build is started by hand, as an Intel Mac's cold build takes over 15 hours |
| Chromium build, Linux x64 and arm64 / Windows | 64 vCPU AWS **spot** instances (300–400 GB disk), one job per host. Linux builds both architectures on the x64 runners, because Chromium's clang and Rust exist for x64 hosts only: arm64 is cross-compiled against Chromium's arm64 sysroot, as Google builds Chrome for arm64 Linux. Its unit tests run natively on a Graviton runner (`lb-linux-arm64-build`, the `linux-arm64-tests` job), from the build job's test binaries. `lb-linux-build` / `lb-windows-build` for merge requests, `lb-linux-release` / `lb-windows-release` for protected refs | Linux (`linux-x64`, `linux-arm64`, `linux-arm64-tests`): every merge request that touches the browser, otherwise manual; release tags join with the Linux packages. Windows: once its recipe exists |
| Chromium build, Android arm64 and x64 (`android-arm64`, `android-x64`: x64 for Intel and AMD Chromebooks) | `lb-linux-build`, through the `.linux-chromium` CI template the Linux desktop builds use as well: a fresh `ubuntu:26.04` per job, prepared by `desktop/scripts/linux-build-host.sh` (fetch tools, sccache) | `android-arm64`: every merge request that touches the browser, otherwise manual. `android-x64`: **manual**, until the APK ships |
| Compiler cache | **sccache** via GN `cc_wrapper`, with Clang modules off (sccache caches no compile that uses them), keyed by file content, so it survives `fetch.sh` recreating the tree. S3 bucket for the spot instances, with separate `sccache/mr/` and `sccache/release/` prefixes and roles (a job's container uses its host's role), and a read-only user for builds on our own Linux machines (`android/README.md`); on our own Macs, their own disk (on the EC2 Mac only when it keeps a persistent data volume). Same checkout path on every runner so keys match | Always |

**What a build costs.** A change to our own code on the same Chromium version mostly hits the
cache: minutes. A Chromium version bump, about weekly, changes headers that nearly everything
includes, so it is close to a full rebuild: about an hour on a 64+ core spot instance, several hours
on the macOS runner. A patch to a widely included header can cost almost as much.

**A release, step by step**
1. **Watch.** A scheduled pipeline (`upstream-watch`, `desktop/scripts/release-bot.sh bump`) checks
   for ungoogled-chromium (and platform repo) tags newer than `chromium/VERSIONS`
   (`desktop/scripts/upstream.sh`). On a new one it pushes `bump/<ungoogled tag>-macos-<macOS tag>-linux-<Linux tag>` with `VERSIONS` updated
   and the line numbers of our patches' moved hunks refreshed
   (`chromium/scripts/check_patches.py --refresh`), and opens a merge request. Checks there: every patch applies (`patch-check`:
   `fetch.sh --patches-only`, no compile), then the Linux and Android arm64 builds (and Windows' once it exists).
   A bump follows ungoogled-chromium's own tag, and all platforms move to it together; none waits
   for another. A platform repo that hasn't tagged the release yet keeps its tag for an older one,
   the bump's title names that repo and tag after the Chromium version (`Chromium 158.0.8127.107
   (macOS repo still at 157.0.8103.78-1.1)`), and its patches that no longer apply are rebased into
   `desktop/carried/<platform>` on the bump's branch (`patch-check` says which), with the tag
   they were made for in its `TAG`. A bump that moves such a repo to a newer tag still behind
   fails `patch-check` until a person checks the copies against that tag and rewrites `TAG`, as
   its description says. A later bump that takes that repo's tag for the release deletes the
   copies. A bump that keeps the Chromium
   version (a new ungoogled-chromium revision, or a platform repo tagging a newer release or
   catching up) is titled by the tags that move, then the repos still behind
   (`macOS repo 157.0.8103.78-1.1 to 158.0.8127.88-1.1, on Chromium 158.0.8127.107 (macOS repo
   still behind)`).
2. **Merge.** A person reviews and merges the bump, fixing patches on the branch if needed.
3. **Tag.** Merging a change to `VERSIONS`' pins tags `v<CHROMIUM_VERSION>-1` (e.g.
   `v157.0.8103.78-1`) automatically (`auto-tag`); a bump on the same Chromium version gets the
   next free revision. Only the pins of platforms whose builds are released count (`RELEASED_PINS`
   in `desktop/scripts/release-bot.sh`): a bump of Linux's pin alone, or a change to the file's
   comments, tags nothing, and the bump's merge request says which it is.
   Releases of our own changes on the same Chromium version are tagged by hand with the next
   revision (`-2`, `-3`, …). A revision is 1 to 9999 without leading zeros: CI's release jobs run
   on tags of that form only, and the scripts take no other (`release_revision` in
   `chromium/scripts/lib.sh`).
4. **Build.** On the tag, builders run `desktop/scripts/fetch.sh` + `build.sh` from scratch, with
   the compiler cache; keys (Safe Browsing, Widevine signing) are injected from protected
   CI/CD variables, never committed. `LB_RELEASE=<version>` (the tag without its `v`) gives the
   build its revision (GN `lb_release_revision`), so the About page and `chrome://version` show
   the release, `157.0.8103.78-3`, on macOS and Android alike (`lb::ReleaseVersion()`), and so
   does the macOS update prompt for the installed version; the user agent and everything else sent
   to sites keep the Chromium version alone. A build without it shows the Chromium version, and
   one with it stops on a tree that isn't on the release's Chromium version.
5. **Sign.** macOS Developer ID + notarization → `.dmg`; Windows code signing → installer; Linux
   `.deb`/`.rpm` signed with our repo key (GPG) into the apt and dnf repos, and Flathub's manifest
   moved to the new build. On macOS `package-macos.sh --release <version>` stops on a build made
   for another revision (it reads the build's `args.gn`), adds the updater (Sparkle, pinned by
   checksum) with the feed address and the update public key, sets the app's `CFBundleVersion` to
   `<Chromium build>.<patch>.<revision>` so the updater can tell releases on the same Chromium
   version apart, and signs the finished `.dmg` with the update key (EdDSA,
   `little-browser/signing/sparkle-ed25519`) into a `.update.json` next to it.
   `CFBundleShortVersionString` stays the Chromium version: Chromium's web-app shims find the
   framework's version folder by it, and Finder shows it. Both architectures are signed on the
   Apple silicon Mac: the Intel Mac's codesign refuses our Developer ID key
   (`errSecInternalComponent`), so `macos-x64` packs its unsigned app, its `args.gn` and its
   entitlements with `pack-macos-build.sh`, and `macos-x64-package` signs that tarball there
   (`package-macos.sh --input`).
6. **Internal channel.** The signed `.dmg` is kept as a pipeline artifact for 30 days; internal
   testers download it from the tag's pipeline.
7. **Publish (manual), one build at a time.** Each platform and architecture has its own chain of
   jobs (build, package, publish, then the GitLab release and, on macOS, the Homebrew cask, both
   needing only the publish), each needing only the one before it, so a build is published as
   soon as it is ready rather than when the slowest one is. After internal
   testing, a person runs that build's `publish-<platform>-<arch>` job
   (`desktop/scripts/publish-release.sh`): it uploads the same file to
   `downloads.littlebrowser.app/<version>/` and adds it, with its size and SHA-256, to
   `releases.json` in the `beta` channel, with the release's notes. littlebrowser.app reads that
   file for its download button, its list of builds (each file's full SHA-256 with a button to
   copy it) and its release notes page, which shows each release's notes under its own anchor. The notes (`release_notes.py`) are the
   `Release-note:` lines of the commits since the release before it (by version), oldest first
   and without those of commits reverted in the meantime, after a line naming the Chromium
   version when it is new and saying when the release has security fixes; `LB_RELEASE_NOTES` on
   the release's first publish job (notes separated by `|`) replaces the commits' notes. The
   update prompt doesn't show them (§7.13). Once a build is public, its
   `release-<platform>-<arch>` job writes GitLab's release for the tag from the published
   `releases.json` (`gitlab_release.py`), once that lists the build: the notes and the builds
   out so far. The first build creates the release and each later one updates it, so whichever
   job runs last lists every build; the text is generated, so an edit made on GitLab is replaced
   by the next build's job. The
   same file also goes to `updates/<version>/`, the updater's copy, and its architecture's feed,
   `updates/macos-<arch>.xml` (`arm64` or `x64`; each app reads the one it was built for), is
   rewritten to offer it (`update_feed.py`: only the newest release with that architecture's
   build, marked critical for versions older than the newest security release up to it, whichever
   architectures that release had). Each architecture's build is published on its own, so a later
   one joins its release, which keeps the notes and security flag its first build set (its job
   stops if `LB_RELEASE_NOTES` or `LB_SECURITY_RELEASE` is set); `releases.json` stays in version
   order, and the website offers each build's newest file, which can be a release older than the
   newest. A release is a security release when `LB_SECURITY_RELEASE=1` is set on its first
   publish job, or, unset, when it is on a newer Chromium version than the release before it. Without a `.update.json` (no update key yet) the release is a download only.
   Published files are never replaced or deleted. Later: the exact build arguments and an SBOM
   alongside. Nothing is rebuilt.
8. **Homebrew.** Once a macOS build is public, its `homebrew-macos-<arch>` job
   (`desktop/scripts/publish-homebrew.sh`) points the cask at it: people install with
   `brew install --cask little-browser/tap/little-browser`, from our tap,
   `github.com/little-browser/homebrew-tap`. The job writes the whole cask from the published
   `releases.json` (`homebrew_cask.py`) and pushes it to the tap's `main`. The cask offers what
   the updater offers: each architecture gets the newest release whose build has the updater, in
   its own `on_arm` / `on_intel` block, and an architecture with no such build yet is left out
   (`depends_on arch`); a download-only build (no update key) is never offered. The job reads
   `releases.json` again until it lists the build and offers each architecture at least at the
   version the tap already has, so a stale copy never takes the cask back, whichever job runs
   last offers both, and a job run again changes nothing. The cask downloads the same file as
   the website, says the browser updates itself (`auto_updates`, §7.13), requires the oldest of
   the offered builds' minimum macOS versions (Homebrew takes one for the whole cask), and lists
   the data folders `brew uninstall --zap` removes. The job pushes it with the tap's deploy key
   (write access to the tap only) from Secrets Manager, `little-browser/homebrew/tap-deploy-key`,
   through a role only release-tag jobs can assume with their GitLab ID token; while the secret
   is empty it prints the cask and pushes nothing. An edit made in the tap is replaced by the next
   build's job.

**Download counts.** CloudFront logs each request to `downloads.littlebrowser.app` with only its
time, method, file, status, bytes sent and byte range, into a private bucket that deletes them after
a week. A daily scheduled job (`download-stats`, `desktop/scripts/download-stats.sh`) counts, per
file, the responses that delivered its last byte (so a resumed download counts once and HEAD
requests or cut-off downloads don't), separately for the download (`<version>/…`) and the updater's
copy (`updates/<version>/…`), and publishes the running totals as `stats.json` there. Each run adds
the days up to two days ago that it hasn't counted, so late logs still count and none counts
twice. The website's list of releases shows each file's downloads and updates.

The website itself is the `site/` folder, uploaded to `littlebrowser.app` by the `site` job when it
changes on `main` (`desktop/scripts/deploy-site.sh`).

Security releases follow Chromium's (roughly weekly) within days, so only steps 2 and 7 wait on a
person.

**Prerequisites:** Apple Developer account (US$99/yr), a Windows signing identity, the update
signing key (Sparkle's `generate_keys`, kept in Secrets Manager) and the macOS runner (`desktop/README.md`).
The pipeline lives in `.gitlab-ci.yml`. Of its Chromium builds, Android's (`android-arm64`, `android-x64`) and Linux's (`linux-x64`, `linux-arm64`, with `linux-arm64-tests`) have run; the macOS jobs haven't run on the Mac host yet, and the Windows ones don't exist until its platform recipe does.

---

## References

- Chrome removing the last MV2 workarounds (mid-2026):
  [9to5Google](https://9to5google.com/2026/06/15/google-chromes-next-update-will-mark-the-end-of-popular-ad-blockers/),
  [AlternativeTo](https://alternativeto.net/news/2026/6/chrome-moves-to-fully-block-mv2-extensions-effectively-killing-ublock-origin-workarounds/),
  [Michael Tsai](https://mjtsai.com/blog/2026/07/30/dropping-manifest-v2-extensions/)
- Alternative browser engines on iOS:
  [Apple — EU](https://developer.apple.com/jp/support/alternative-browser-engines/),
  [Apple — Japan](https://developer.apple.com/support/alternative-browser-engines-jp),
  [Michael Tsai — iOS 26.2 in Japan](https://mjtsai.com/blog/2026/01/06/ios-26-2-alternative-browser-engines-in-japan/)
- Native vertical tabs in Chrome (April 2026):
  [TechCrunch](https://techcrunch.com/2026/04/07/chrome-is-finally-getting-vertical-tabs/),
  [Chrome Unboxed](https://chromeunboxed.com/google-is-officially-rolling-out-native-vertical-tabs-to-the-stable-version-of-chrome/)
