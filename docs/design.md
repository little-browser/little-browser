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
  stripping, no telemetry, no Google services beyond the few section 9 lists, HTTPS-First.
- **Sync without readable user data:** local-first, **end-to-end encrypted**. Devices sync
  through Little Browser's servers, which only ever hold ciphertext, or through the user's own
  cloud storage (iCloud Drive / Google Drive / Dropbox / OneDrive / WebDAV / any synced folder);
  they never need to be online at the same time. No accounts, no emails, no passwords: a device
  joins by typing an 8-digit code another device of the group shows.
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
| Android | Chromium fork | Java, on Chromium's Android app | None | Google Play; the signed APK on littlebrowser.app, kept up to date by our own F-Droid repository |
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
│                     │ sync engine (records,  │                        │
│                     │  E2EE); routes: sync   │                        │
│                     │  store, own storage    │                        │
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
requests to Google but Safe Browsing's lists, and the desktop's privacy defaults. It is not based on ungoogled-chromium,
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
- Crypto for sync (§8.5) comes from the platform through a small `Crypto` trait: BoringSSL on
  desktop and Android, CryptoKit on iOS. lb-core's cargo tests implement it with RustCrypto
  crates, which are dev-dependencies only and never reach the browser.
- **In the desktop build** the core is compiled by Chromium's own Rust toolchain as a GN
  `rust_static_library` (`fetch.sh` links `src/lb_core` to `core/lb-core`, as it links `src/lb`).
  The C++ binding is a separate small crate in `chromium/lb` with a `cxx` bridge of plain structs,
  so the core itself stays plain Rust and its cargo builds need no C++ compiler. The core's
  dependencies are limited to crates Chromium already vendors, at Chromium's versions and
  features, so no new third-party code enters the browser: `serde_json` reads other browsers'
  JSON files for import, and `flate2` (its pure-Rust deflate backend) compresses sync files
  (§8.5). Cargo builds use the crates.io release of the same version.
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
| Telemetry | **None** | No UMA/UKM, no field trials from Google, no crash reports: no build has an address to send them to. |
| Google services | Removed | Sign-in, sync, Lens, Gemini in Chrome (no Gemini button, menu items or requests), on-device AI models, Google-hosted suggestions, promos. Help (the Help menu, its shortcut, Settings' "Get help", Android's Help & feedback) opens our site's guide, littlebrowser.app/features, not Google's Chrome help. |
| Web push | **Android only**, for sites allowed to send notifications | A site's messages come through Google's push service (Firebase Cloud Messaging) and Google Play services, so they arrive with the browser closed; a phone without Play services gets none. The browser registers with it when such a site subscribes, never before. Google is given the site's address (its origin, never a page's) when it subscribes and unsubscribes, and sees when its messages come, not what they say: they are encrypted for the browser. They reach only the profile the app starts with, so a site in another profile is told there is no push service (`push-first-profile-only.patch`). On desktop ungoogled-chromium's `disable-gcm.patch` removes it, as it would keep a connection to Google open; a site's notifications there come only while the browser runs it. |
| Search | **No default — choice screen on first run** | Offer privacy-respecting engines first (e.g. DuckDuckGo, Brave Search, Startpage), plus the mainstream ones. Search **suggestions off by default** (each keystroke would go to the provider). |
| Safe Browsing | **Standard mode on** | Local database of hash prefixes, on Android too (where Chromium would ask Google Play services instead); only a short hash prefix is sent to Google on a match, never the URL. "Enhanced" (real-time) mode removed, and neither Settings nor a warning page offers it. Release builds carry a Google API key (the CI variable `LB_GOOGLE_API_KEY`, for a Google Cloud project that enables the Safe Browsing API only), which the threat-list downloads need: features that start once a key is configured, such as translation, stay off, and Google refuses the key to any other API. Google's API refuses a key some lists, such as the malicious-binary and billing ones, and one refused list fails the whole update, so the database downloads only the lists known to be given (`chromium/patches/safe-browsing-public-lists.patch`, `lb::DownloadsSafeBrowsingList`): phishing, malware and unwanted software, and on desktop the extension-malware and download-allowlist lists. Downloads aren't checked against malicious binaries. Dev builds have none, so their database stays empty. |
| Site isolation | **On** | Costs memory but is our main defence against Spectre-class attacks. Not negotiable. |
| Extensions | Chrome Web Store, **MV3 only**, updated without pings | Install from the store's pages and update automatically from it, as in Chrome. An update check sends, per extension: its id and version, whether it is enabled (and why not), how it was installed, its install date and store cohort, and hashes of update files the browser already has; and once per check: the browser version, OS and its version, architecture, language and whether the computer is in a managed domain. No hardware details, no active-user or roll-call pings, no install ids, no install/update/uninstall events. Extensions not from the store that name no update server are checked against the store too, as in Chrome. The store page gets no referrer chain (the pages that led to it); as in Chrome, it can see which extensions are installed and turn them on or off (`chrome.management`), and extensions can't see or block its requests. Chrome removed the last Manifest V2 switches in mid-2026. Keeping MV2 alive means patching code upstream has deleted, every release. Our native blocker makes it unnecessary; uBlock Origin Lite (MV3) still works for those who want it. |
| Incognito | Extensions off by default, all third-party storage blocked, wiped on close | |

---

## 6. Performance and memory

The engine dominates memory, so savings come from **running less** and **sleeping more**, not from
magic. Targets must be measured, not promised.

**Run less**
- Release builds: official build, PGO, ThinLTO, no symbols in shipped binaries.
- Remove or default-off: on-device AI model downloads (multiple GB), Gemini in Chrome, Lens,
  Translate, Cast/Media Router (opt-in), Google sync/sign-in, real-time Safe Browsing, field
  trials, promos, shopping, reading list, side-panel features we don't use.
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
the quit warning, the updater, import from other browsers (§7.6), auto-archive (ux.md §6), sync
through Little Browser's servers (§8) with Send to device, the device unlock and the browser lock
(§7.14), and everything Chromium already
provides (incognito, DevTools, PiP). On Android: spaces and profiles (a window per profile),
the phone shell (the bar at the bottom, search, home, the spaces sheet), the tablet
sidebar on Chromium's vertical tabs, Peek, the little window, the first-run choices, the ad blocker,
Safe Browsing in standard mode, bookmarks file import, auto-archive, sync with Send to device, and
the device unlock and the browser lock. The rest of the table is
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
| Auto-PiP for any playing video | ✅ tab, space, covered window | ✅ tab, space; leaving the app shrinks the whole app | ⏳ |
| Streaming-site compatibility | ✅ | ✅ | ✅ |
| Web push (§5) | ❌ it would keep a connection to Google open | ✅ for sites allowed to send notifications, through Google Play services | ❌ Android only (§5) |
| Update check and prompt | ✅ | 🟡 via the app store | 🟡 via the App Store |
| Device unlock before a recovery phrase or adding a device, and the browser lock (§7.14) | ✅ macOS; ❌ Linux has no system prompt for it | ✅ from Android 11 | ⏳ |
| Sync (§8) | ✅ shows a group's 8 digits to add a device; types a group's 8 digits to join | ✅ shows a group's 8 digits to add a device; types a group's 8 digits to join | ⏳ types a group's 8 digits to join, with a CPace of its own, since CryptoKit has none (§8.6) |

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
  "close", "open as tab", "open in split view", "reload" (Esc / ⌘W / click outside also close it).
  Scrolling, interaction and find in page work inside it.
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
- Pinned tabs and groups are saved with the space (Local State; sync in section 8).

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
- iOS: `WKWebsiteDataStore.nonPersistent()`; app switcher snapshot blurred; the browser lock (§7.14)
  covers its tabs too.

### 7.8 Form autofill
- Desktop: Chromium address autofill, **off by default** (`chromium/lb/browser/prefs/pref_defaults.*`),
  so a form gives no "Save address?" prompt; Settings' "Save and fill addresses" turns it on. The
  import dialog brings addresses along only while it is on. **Payment cards disabled**, **password manager disabled and
  hidden** (pref off + UI removed, rather than deleting code — far cheaper to maintain): Settings'
  page is "Autofill", with no Password Manager card and no "Related services" (Password Manager,
  Google Wallet, Google Account), and "You and Google" is "Profile", with no sign-in, sync, Google
  services or Google Account rows (`desktop/patches/lb/settings-no-google-ui.patch`). The ⋮
  menu's "Passwords and autofill" is "Autofill" (Payment methods, Addresses and more and
  Chromium's other autofill items), with no Password Manager, in its menu built from actions
  (behind a flag) too, and no Password Manager tutorial or shortcut tip points into it; a
  password field's context menu has
  no "Import passwords"; chrome://password-manager isn't served, so it leads nowhere, and
  chrome://chrome-urls doesn't list it; Delete browsing data's "Manage other data" has no
  "Passwords and passkeys" and says nothing of passwords; Safety Hub has no Passwords card;
  Settings' menu shows "Autofill" with a pencil, not a key; the address bar has no "Manage
  passwords" action (`chromium/patches/no-password-manager.patch`,
  `desktop/patches/lb/no-password-manager*.patch`).
  Passwords are an extension's job: on first run the user can pick 1Password, Bitwarden or Proton
  Pass, which installs from the Chrome Web Store after Chromium's install prompt ([ux.md](ux.md) §12).
- Android: Android Autofill framework (password managers plug in here) + Chromium addresses. No
  Google Password Manager either: not in Settings' "Autofill" page, nor "Saved passwords" in Delete
  browsing data (`settings-no-google.patch`; its Google services page keeps Touch to Search, and
  Google's own switches only while they are on), in the tablet's ⋮ menu, whose "Autofill" submenu
  has Payment methods and Addresses and more (`PhoneMenu`; Chromium's own menu, in a window
  without the shell, likewise: `shell-menu.patch`), or as the address bar's "Manage
  passwords" action (the shared patch).
- iOS: system AutoFill (contacts, passwords from third-party credential providers). Behaviour inside `WKWebView` must be verified.

### 7.9 Developer tools
- Desktop: Chromium DevTools as-is.
- Android: remote debugging over USB (`chrome://inspect` on a desktop).
- iOS: `WKWebView.isInspectable = true` → Safari Web Inspector on a Mac. Optional later: an
  on-device console for quick checks.

### 7.10 Picture-in-Picture
- Desktop: Chromium video PiP and Document PiP are built in, and so is Chromium's automatic PiP for
  a site that registers for it (a video call, say): switching tabs pops it out, and the first time
  its window asks whether to keep allowing that (the "auto-picture-in-picture" site setting). We add
  (a) a "pop-out" button that appears on hover over any playing video, and (b) **auto-PiP** for any
  playing video (ux.md §6), on Chromium's browser-initiated automatic PiP
  (`BrowserInitiatedAutomaticPictureInPicture`, on), changed where its rules differ from ours:
  - *Which video*: one playing with sound in the page's top frame, on an https or file page that
    Safe Browsing finds safe. Chromium's media session holds the players with audio, a muted
    one included, so each player tells whether it, or its tab, is muted, and a muted video never
    pops out. Of several, the one shown large enough
    (`AutoPictureInPictureVideoHeuristics`, on) with the largest video; Chromium's rule of exactly
    one player goes. The choice is a plain function in `//lb:media_rules`, which content's media
    session calls, with unit tests.
  - *Which sites*: every site unless blocked. The auto-picture-in-picture content setting is on
    unless it is Block: Chromium's default, Ask, is what its Settings page shows as allowed, and Ask
    counts as Allow, so there is no "keep allowing?" question and media engagement doesn't count.
    A site set to Block in Page Info never pops out. The default is asked in a first-run question,
    once per profile, and follows sync with Settings, as the ads setting does.
  - *When*: another tab of the window becomes active, the window shows another space, or the
    window is covered (`AutoPictureInPictureOnWindowOccluded`, on), minimised, hidden with its app
    or on another desktop (a hidden window counts as covered; Chromium leaves it as it is).
    Switching app with the window still in view doesn't. Coming back to the tab closes the PiP
    window, as in Chromium.
  - *A space switch*: the shown tab leaves the tab strip with its space and is parked; a tab in no
    tab strip counts as inactive. Parked tabs sleep (frozen), but the shown tab stays awake when its
    video pops out (`lb::StaysAwakeForAutoPip`), with a stand-in for the window's WebContents
    delegate that opens and closes the PiP window; the window's "back to tab" switches the window
    back to the tab's space. It sleeps once its PiP window closes, or if none opens.
  - *Incognito*: never (`lb::EffectiveAutoPipSetting`).
- Android: the same rules. Switching tab or space in the app pops the video out into the same
  video-only PiP window (Chromium's `PictureInPictureActivity`, `AutoPictureInPictureAndroid`, on).
  Leaving the app (Home, or switching app) takes the whole app into PiP instead, as Chromium does
  for a fullscreen video: Android lets no app open a window once the user has left it, so the
  video-only one can't open then. On leaving (`onUserLeaveHint`), Chromium's fullscreen video
  controller also accepts a video that isn't fullscreen when the shown tab's auto-PiP helper says
  auto-PiP would pop it out (`AutoPip.canPopOutOnLeave`), and the app shrinks to the PiP window,
  page and all; coming back, or tapping the window, brings it back. Chromium checks the page with
  Safe Browsing only once its tab is hidden, too late when the app goes, so the helper checks it
  while the shown tab plays. The video-only window's expand button closes it and leaves the tab
  where it is: Android removes Chromium's window instead of telling it that PiP ended, so Chromium
  takes it as closed and pauses the video (Chromium's own behaviour, as for a site's PiP).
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
| H.264 / AAC | Build with proprietary codecs: ffmpeg's own decoders, in the browser, for AAC and small H.264, and the OS's for larger and encrypted H.264 on Mac/Win (§12) | The same: ffmpeg's decoders, and Android's (MediaCodec) for larger and encrypted H.264 | Native |
| VP9, AV1, Opus | Built in | Built in | Built in (AV1 depends on device hardware) |
| HEVC (used by some BiliBili streams) | Hardware decoders via OS, where available | Hardware decoders | Native |
| HLS / DASH (Media Source Extensions) | Built in | Built in | Built in (HLS native) |
| DRM — Netflix, Disney+, Spotify, paid YouTube content | **Widevine**: the CDM is downloaded from Google at startup and kept up to date, and used without asking when a site needs it; the build has no VMP signature | Widevine via the OS | FairPlay via WebKit, works out of the box |

**DRM details.** Paid streaming sites send encrypted media; the browser decrypts it through the
EME web standard using a closed-source Content Decryption Module (CDM). Streaming services only accept
Widevine (Google), FairPlay (Apple) or PlayReady (Microsoft). On desktop the CDM is served by Google
through Chromium's component updater: the one component it fetches, at startup, and checks for
updates every few hours. On macOS the CDM runs in a helper of its own, "Little Browser Helper
(Plugin)", signed without library validation: every other helper loads only libraries signed by
Apple or by our team, and the CDM is Google's. Playing contacts no one but the site: the CDM runs locally, and the site's
own licence server gives the keys. Chromium's Protected content setting (Site settings) turns
playback off. The macOS build carries no Widevine-approved ("VMP") signature, without which most
services refuse to play or drop quality; with one, services still cap third-party desktop
browsers at roughly 720p–1080p, as 4K usually needs hardware DRM. On Linux the CDM exists for x64
only: Google publishes none for Linux arm64, so there sites that need DRM can't play. The Linux
CDM has no VMP, so Linux needs no signature, and services cap it lower still. Android and iOS use
the OS's DRM (MediaDrm, and FairPlay through WebKit).

**Checked before each release** ([media-check.md](media-check.md)): `chromium/scripts/media_check.py`
opens a check page in the release's build, on macOS, Linux and Android alike, and reads over
DevTools what the engine says it decodes (the codecs above at 720p), that Media Source Extensions
work, that ClearKey and Widevine answer a licence request (on macOS, from the CDM's own helper),
and that picture-in-picture and fullscreen are there; then the sites above, and Netflix and
Spotify, are played by hand with the ad blocker on, in a table per build.

### 7.13 Update check and prompt
The desktop browser checks for a new version and asks the user to update. On macOS that is
Sparkle (`chromium/lb/browser/update/`), which `package-macos.sh` adds to a release: it reads the
update feed (§9, §13) every four hours while the browser runs. When a newer version is out it shows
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
A copy installed with Homebrew (§13) updates itself the same way: its cask says so
(`auto_updates`), so `brew upgrade` leaves it to the browser. Windows will get our own updater.
Linux updates come from our apt and dnf repos or from Flathub, so there the prompt points to the
package manager or Flatpak instead of updating itself; no Linux package updates itself. Android and iOS
leave updates to the app stores.

### 7.14 Device unlock and the browser lock
The behaviour is in [ux.md](ux.md) (section 16, "Device unlock"): the system's unlock before
making a recovery phrase, before letting a device into the sync group and before this one joins or
restores a group, a notice on the other devices of a new phrase or device (§8.7), and an optional
lock on the whole browser.

**What it protects against.** Someone who holds the device while it is unlocked and uses the
browser as it is: a snatched phone, a borrowed Mac. It doesn't encrypt anything, and it doesn't
stop someone who can unlock the device, or who runs programs as its user: they can read the
profile's files, or change the setting where it is stored. Full-disk encryption and the system's own
lock are what protect the data at rest. Settings doesn't promise more than that.

**No PIN of our own.** The system's prompt already falls back to the phone's PIN, pattern or
password, or the Mac's password. One of ours would have to be stored, limited in tries and reset
when forgotten, which without an account means wiping the browser, to guard only against someone who
knows the device's own.

**The unlock** is a `device_reauth::DeviceAuthenticator`, Chromium's interface for it, and no
earlier unlock ever answers for a later one.
- macOS: ours, over Local Authentication (`mac_unlock.*`), whose one prompt takes Touch ID, an Apple
  Watch or the Mac's password. Chromium's own asks for the password through Authorization Services
  on a Mac without Touch ID, which holds up the whole browser until it is answered and can't be
  cancelled.
- Android: Chromium's, from `ChromeDeviceAuthenticatorFactory`, with a validity of zero:
  `BiometricPrompt` with the screen lock as its fallback, whose title is "Verify it's you".
  It needs a `FragmentActivity`: over an activity of another kind, *Unlock* opens the browser's
  own window, which asks. Chromium keeps its own incognito lock off below Android 11, for a
  possible fault in the prompt there, and so do we
  (`IncognitoReauthManager.isIncognitoReauthFeatureAvailable`).
- Linux: Chromium has no authenticator there, so there is no unlock and no lock.
- iOS: Local Authentication, with the passcode as its fallback.
- `lb::DeviceUnlock` (`//lb:engine`) wraps it, over the adapter that finds the platform's
  (`system_unlock.*`, `//lb:browser`): whether this device can ask, and asking, one question at a
  time: a new one ends the last. A success, or a device that can't ask, gives an `UnlockProof`,
  which nothing else can make and which can't be copied. `SyncService`'s calls that make a phrase,
  give a finished one's words, let a device in, join a group and restore one take a proof, and so
  does `BrowserLock::Set`: code that forgot to ask doesn't compile.
- An unlock for anything opens a locked browser too; a proof without a question doesn't.

**When the browser is locked** is one rule for every platform, in lb-core (`browser_lock.rs`), over
a small state: the setting, whether the device can ask, whether it was unlocked since it started,
and how long it has been away. The same module has the choices each platform offers and their
default; the shared `lb::BrowserLock` (`//lb:engine`) keeps the setting and what was unlocked when.
The shells only say since when their user is away, never from before the last unlock:
- Android: since the last of the app's activities stopped (`LockCover`); one made again, as when the
  phone turns, isn't away.
- macOS: since the last input in any app (`ui::CalculateIdleTime`), or since a video in the browser
  last kept the display on, if that was later (`away_time.*`). The time runs on when the screen
  locks or the Mac sleeps, since the password typed to come back is input too.
- Time away is counted on a clock that runs on through sleep and that nobody can set
  (`CLOCK_BOOTTIME`, `mach_continuous_time`), never the wall clock.

The setting is Local State's `lb.browser_lock` (one number: never, only when it starts, or after how
long away), with `lb.browser_lock_asked` for its first-run question (`setting_question`). Neither
syncs: a device may have no screen lock, and a stolen one mustn't turn off the others' lock.

**The lock screen** covers, and never closes, what is there, so tabs, forms and playing sound stay
as they are.
- macOS: a view over the whole of every browser window (little windows, installed sites and DevTools
  windows too), which takes the keyboard. Bubbles, dialogs and Peeks are windows of their own above
  it, and stay open but out of sight: transparent, taking no click or key, and hidden from VoiceOver
  (`WindowHider`, `lock_windows_mac.mm`). Closing one, or ordering it out, would answer it. As
  Chromium changes a window's transparency whenever it likes, every window is looked at each time
  before anything is drawn, which also catches those that open meanwhile. An installed site's
  windows are drawn by a process of its own, so there it goes through their widgets. A hidden
  window that stays the key one, as a sheet does, has nothing in it with the keyboard, so Edit and
  Services in the menu bar have nothing to act on; what had it gets it back. Menus that are open
  close. A question that the whole app waits for, as on quitting, would stop the lock's own timer
  and every click, so it looks at the time itself and ends as the browser locks, as if cancelled
  (`RunQuestion`, `lock_question_mac.h`). A page's own question (`confirm`, `prompt`) is answered as
  when its tab is left.
  Window titles are "Little Browser" meanwhile, commands go through one list of what stays allowed
  (`locked_commands.*`), menus that name pages are hidden, File › Share, the Touch Bar and Handoff
  have no page, extensions' shortcuts do nothing, nothing can be dropped on a window, and
  AppleScript gets no windows, tabs or bookmarks. Covered pages count as hidden, as those of a
  covered window do, but that pops out no video. The cover is up as soon as the time is, not when
  the window comes to the front, so a window in sight beside another app, or in Mission Control,
  doesn't show its page first.
- Android: a full-screen view over each activity of the app, put up before its first frame by one
  `ActivityLifecycleCallbacks` (`LockCover`), so a new kind of screen is covered without being
  listed. Only the window of a video popped out stays as it is: a Custom Tab made small, whose card
  names its page, is covered (`LockCover.LittleWindow`). The
  cover takes the window's keys, touches, mouse and drops, and Back leaves the app, or closes a
  Custom Tab opened in another app's task. Dialogs, menus and popups are windows of their own, of
  which Android tells nothing: they are hidden, and looked for while the lock screen shows. An
  activity can show before the browser's native side runs: until then the setting as last seen, kept
  in the app's preferences, says whether to cover it, and the browser is started to ask. Recents'
  picture is off while the setting is on (`Activity.setRecentsScreenshotEnabled`, Android 13;
  before, `FLAG_SECURE` for as long as the setting is on, since one set as the app goes can come
  after the picture). While locked every window has `FLAG_SECURE`, so what is under the cover goes
  to no screenshot. Chromium sets both for pages of its own (incognito), so one owner,
  `SecureWindow`, keeps who wants what. The assistant and Handoff are given no page while locked;
  Recents doesn't name a Custom Tab's page, and the bookmarks widget lists none, while the setting
  is on (`browser-lock-hides.patch`).
- Links, files and shares that come while locked wait in the shell, before any tab is made for them,
  and so does what a tap on a notification does. On Android one that opens a new activity waits
  there, its start put off until the unlock, with no tab made nor a preloaded one taken, and goes on
  to the activity made again meanwhile (as when dark mode comes on).
- What the system's media controls show of a page is Chromium's own placeholder for incognito. On
  Android a timer locks the browser in the background, for their sake, as the time away is up. An
  app that plays nothing can be frozen there, timers and all, so what is paused is hidden from when
  the app leaves the screen.

**Tests.** lb-core: every choice, each side of its time, starting, a device that can't ask; and in
the sync engine, for each way a phrase or a device comes and goes, which devices have a notice due.
Shared layer: `DeviceUnlock` over Chromium's `MockDeviceAuthenticator`, `BrowserLock` over a clock
of the test's, and the notices' words. That the calls above need a proof is the compiler's to check.
macOS: since when nobody is there, when to look again and to ask, and which commands and keys work,
as plain functions, and a demo mode with a stand-in for the system's prompt
(`--lb-sidebar-demo=lock`, and `=lock-start` for a browser that starts locked) that looks for any
window, menu or title still naming a page, and changes the setting in Settings with the unlock and
without; the sync demos join, restore, add and make a phrase with the unlock refused first. Android:
Robolectric for the listener, the cover, what waits and what Chromium's hooks do while locked. The
system's prompts themselves are checked by hand on both.

---

## 8. Sync without readable user data

### 8.1 The problem
Chromium's sync talks to Google; our iOS app isn't Chromium anyway. We need our own sync, and no
server may be able to read what it carries. What the user sees: [ux.md](ux.md) §15.

### 8.2 Routes
A **sync group** is the set of one user's paired devices. It covers the whole browser: every
profile, its spaces, bookmarks and the other data in §8.9. Each device uploads its own changes as
encrypted files to one shared place and reads the other devices' files whenever it runs, so
**devices never need to be online at the same time**. A group uses one of two routes:

| Route | Where the files are | Setup on each device | Speed |
|---|---|---|---|
| **Little Browser's servers** | Our sync store (§8.8): ciphertext only | Nothing beyond pairing | Seconds |
| **Your own storage**: iCloud Drive, Google Drive, Dropbox, OneDrive, WebDAV (Nextcloud, a NAS), any synced folder | The user's provider | Pick the same folder, or enter the WebDAV details | As fast as the provider syncs its folder, often minutes |

- Turning sync on asks which route, with neither preselected (ux.md, Not built yet). Settings can
  switch it later: the switching device writes a snapshot to the new route and leaves a note on
  the old one that sends the other devices there (an own-storage route asks each of them for the
  folder).
- Both routes are plain outbound HTTPS (or the provider's own client), so they work wherever
  browsing works, behind NAT, VPNs and most corporate firewalls. Where our servers' domain is
  blocked, own storage is the answer, and the reverse.
- There are no direct device-to-device connections. Phones are rarely open at the same moment,
  connecting across the internet needs hole punching plus relay servers anyway, and Chromium
  vendors no P2P library.
- The core is sans-IO: it builds and reads the files and decides what to upload, fetch and
  delete (`core/lb-core/src/sync/engine.rs`); the shell moves them (Chromium's network stack and
  file APIs on desktop and Android, URLSession and the Files APIs on iOS). A route only lists,
  fetches, uploads and deletes files, each listed with a cursor that grows as files are added.

### 8.3 Records and merging
Synced data is **records**, not documents: a bookmark has a parent, a position, a title and a
URL; a setting has a value. Nobody types into the same field on two devices at once, so we need
no general CRDT library (and Chromium vendors none); lb-core has its own small merge.

- **Records.** Each has a random id, a type and fields: bookmark and bookmark folder (profile,
  parent, position, title, URL), profile (name), space (name, icon, colour, profile), tab (space,
  parent, position, pinned, link, the title at it, name, last use) and tab group (space, parent,
  position, pinned, title, colour), setting (key, value), address, history visit, device (name,
  platform, public key), archived tab, and sent tab. A field cleared to null counts as absent.
- **Tabs.** Pinned and today tabs are one kind of record, and so are their groups: `pinned` is a
  field, so pinning or unpinning a tab, or moving it to another space, changes its one record. A
  pinned tab's link is its pinned link, a today tab's the page it shows. A tab's id is saved with it
  in its space's saved tabs (`TabCustom::sync_id`), and on desktop in the session too, so a tab
  keeps it across restarts; a window gives a today tab one as it saves it (on Android a pinned tab
  too: its page preview is saved under it), sync gives a pinned tab its record's, and a tab from
  another device takes its record's id. Both parts of a space, pinned
  and today, go up together, so a tab moved between them is never missing from both. When a space's
  tabs go up, a tab whose id the records never had (made here since, one whose id was lost, every
  tab of a device meeting the group) or that has none first takes over a record of its space and
  part with its link that no tab there has (lb-core's `tabs::ids`), so two devices joining with the
  same tabs, or a tab that lost its id, give one tab, not two; one no record is left for keeps its
  own id, or gets a new one. While one part doesn't sync on a device, a tab pinned or unpinned there
  gets a new id, so the others' tab stays as it is. A tab that goes to a blank page keeps its
  record, with the link it had. A window applying the synced tabs, pinned or today, matches its tabs
  by id, then a tab that no record is by id by its link, which takes the record's id
  (`tabs::matching`), so a tab whose id sync replaced stays open, and a pinned link edited on
  another device keeps its tab and takes the new link; a today tab with an id that no record has
  closes, as does any pinned tab no record is. A copy of a tab, and one reopened after it was
  closed, is another tab with a new id. Two devices that each pin the same link while both sync,
  before either has the other's, have two pinned tabs. Each device's record says whether it knows
  tab records; until every device of the group does, the group keeps its tabs in the older kinds
  (`pinned_tab`, `pinned_group`, `today_tab`, `today_group`, a pinned tab's id coming from its space
  and link, so a tab pinned or unpinned there takes a new id of the other kind), and the first check
  after the last device says so turns each into a tab or tab group record under the same id, keeping
  edits not merged yet; once a record of the new kinds exists, a device let in later doesn't turn
  the group back. A report from before another device's move (a tab pinned, unpinned or moved to
  another space there) leaves the move alone, and a tab moved here into a space that hasn't reported
  yet keeps its record. What a pinned tab shows now, its own title for its link, whether a tab
  sleeps, the active tab and whether a group is collapsed stay on each device; a group new to a
  device comes collapsed there, unless it holds the active tab, and one collapsed there stays so as
  synced tabs join it (`SyncedGroupCollapsed`, applied by each window with the tab it shows after
  the sync's closes).
- **Profiles.** A profile's record id is the one its bookmarks and spaces name in their `profile`
  field; each device keeps its profiles' ids (on Chromium platforms in Local State,
  `lb.sync_profiles`). A device that joins a group, or starts one, first reads the group's files
  once; then each of its profiles that the records have never had takes the id of the group's
  profile with the same name, so the "Personal" every device starts with is one profile, and the
  others go up as new profiles, one the group deleted before this device joined under a new id
  (`core/lb-core/src/sync/profiles.rs`). Its spaces meet the group's the same way: each one the
  records have never had takes the id of the group's space with its name in its profile, its saved
  tabs and the windows showing it following, so the two are one space and their pinned tabs merge
  (`core/lb-core/src/sync/spaces.rs`); one the records have had keeps its id. Only then do the other
  mirrors run, so their records name the group's profiles and spaces. A joining device with data of
  its own chooses to keep it or to replace it with the group's (ux.md §15;
  `core/lb-core/src/sync/own_copy.rs`). Keeping is the meeting above: each tree's copy goes up, then
  the group's comes back. Replacing skips that once per mirror, in the profiles the group had when
  the device joined and the spaces the device had then: the mirror's first sync takes the group's
  copy as it is, which removes what only this device had (Local State `lb.sync_replacing` keeps
  which mirrors did, each once it really has the group's copy, so a mirror that starts later, or was
  cut short, replaces too). A profile the group didn't have, and a space made since, are kept whole
  and go up. Settings meet the same way either way. A profile made or renamed on one device is made
  or renamed on the others. Deleting one writes only the delete of its record: nothing that names it
  is deleted, and while its record is deleted no device's mirrors of it apply anything, so nothing
  of it is removed on a device that still has it. Each device then deletes the profile (only ever
  for its record's delete, never because the records don't have it: its passwords, cookies and
  history are only there) and, once it no longer has it, confirms the delete on the record (a
  `done:<device id>` field); a device that never had it, as one that joins later, confirms too. A
  device that can't delete it (Android always keeps its first profile; a desktop where deleting
  fails) keeps it under a new id derived from the old one, so two such devices keep one profile: in
  one step it writes the new profile's record whole, moves every bookmark, folder and space of the
  old one to it, and confirms; its settings and kinds kept by key then go up under the new id. Once
  every device of the group (not removed, not left) has confirmed, every device drops the profile's
  record and every record that names it or one of its spaces, at once. That waits for no clock: a
  device of the group that hasn't synced since keeps them in the group until it has, or is removed.
- **Settings.** Each profile's default search engine, whether sites can show ads, and the sites
  where the user allowed or blocked ads, and the same for auto-PiP (§7.10), on Chromium platforms
  Chromium's own (`TemplateURLService`, the "ads" and auto-picture-in-picture content settings); one
  the policy or an extension sets stays out, and the group's isn't set over it; once it no longer
  does, the setting meets the group's. A setting still at the browser's own default is one nobody
  chose: it never goes up, nor does "No Search", ungoogled-chromium's stand-in for no engine. A
  setting's record id comes from its profile and its key, so every device writes the same record
  (`core/lb-core/src/sync/settings.rs`). When sync is turned on, a setting the records have takes
  their value and only the others go up, so a device that joins takes the group's search engine;
  after that only a setting chosen on this device since its mirror's base goes up (Mirrors, below),
  so one unchanged here never writes over a newer value that hasn't arrived yet. The search engine,
  ads, auto-PiP and auto-archive records are never deleted; only a site's ads or auto-PiP choice is,
  when it is removed. Other settings stay on each device.
- **Stamps.** Every field carries a hybrid logical clock stamp: wall-clock milliseconds, a
  counter, and the device id as the tie-break. Merging keeps, per field, the value with the
  higher stamp. The merge is commutative, associative and idempotent, so any delivery order and
  any duplicates give the same result, and a snapshot merges exactly like a change file.
- **Same field on two devices:** the later stamp wins. Different fields of one record both
  survive (rename on the phone, move on the laptop).
- **Order** among siblings is a fractional position key, a string that sorts between its two
  neighbours, so inserting never renumbers anything. An order made on a device writes only the keys
  of what moved there: the rest stay in the order the records have, which another device may have
  changed since. Equal keys sort by record id. A key appended after the last sibling stays short,
  however many are appended.
- **Moves.** The parent is a field like any other. If concurrent moves make a cycle (A into B on
  one device, B into A on another), reading the tree breaks it the same way on every device: the
  record in the cycle with the newest parent stamp goes to its profile's top-level bookmarks (for
  tab groups, the top of its space). A tree is read over its scope's records alone (a profile's
  bookmarks, a space's tabs): a record whose parent is outside it, such as a tab moved to another
  space while another device put it in a group, is at the top level, never hidden.
- **Deletes** leave a tombstone with a stamp, and a delete beats every edit made without seeing it,
  whatever the stamps. Only a re-creation after it brings the record back: it writes a stamped
  `revived` field, and a record stays deleted only while its delete's stamp is later than that
  field's (`core/lb-core/src/sync/records.rs`). Re-adding an item kept by key (an extension, a
  site's ads choice, an archived tab) revives its record. A record that is made, comes back or moves
  to another profile goes up whole, every field with the new stamp, so a device that had dropped its
  old fields gets all of it; an edit to a record the group no longer has is dropped, never kept as a
  record with only that field. Deleting a folder deletes what is inside it, except records created
  in it or moved into it with a stamp later than the delete: those go to the nearest folder that
  still exists, so nothing newly saved disappears. A tab group that ended does the same for a tab
  put into it elsewhere. The records that say who has the group's keys (its devices, epochs and
  recovery phrase) differ: a device's delete is final, an epoch's record is never
  deleted, and such a record stays what it is, in no profile or folder, whatever a device writes
  into it.
- **Clocks.** A device's own stamps never run more than a day ahead of its wall clock, whatever
  stamps it merges and even after its wall clock is set back (`sync/clock.rs`), but for an edit to a
  field already stamped later than that, below. A device whose own newest read marker is further
  ahead than that of when this device first saw it, or, for this device, of its wall clock, is shown
  in sync settings as having a wrong clock; following another device's fast clock doesn't count. An
  edit made on a device is stamped later than the stamp the field, or the record's delete, already
  has there, whatever its clock says, so what the user just did here always wins over what the
  device last saw.
- **What mirrors.** Spaces, tabs and tab groups are shared records with a parent and a
  position, so they sit in the same place on every device: a space's pinned tabs and groups, then
  its today tabs and groups, each in the space's order, a grouped tab under its group. A tab's
  record has its link, title, name and last use, and always carries `name`, empty for none; a
  group's has its name and colour. A group's record is under the group's id, which a group keeps
  on every device and across restarts: saved tabs reopen in their group's id, and a group session
  restore brings back takes its saved id back once Chromium's saved tab groups have connected it,
  since session restore gives each group a new one. Following a link changes a today tab's
  record's link, never which tab it is, so a tab stays open on every device; the page it shows
  stays on each. Closing a tab deletes its record, and a device whose record went closes the tab
  as a close of its own would; archiving one moves it to the archive's records. A record's last
  use is the tab's on any device, rounded up to the hour (so using tabs doesn't rewrite records
  all the time, and no device sees a use as older than it was), and each device goes by the later
  of its own and the record's, so auto-archive doesn't take a tab another device uses. A window
  applies the synced tabs a group at a time: a tab leaves a group it isn't in any more, joins its
  synced group, then moves into place, each move to the left, so no move splits a group; a split
  view comes apart only when its tabs stop being neighbours.
- **Ids.** Record ids are strings compared exactly. An id for something a platform makes (a profile,
  a space, a bookmark, a tab) is a random UUID in lower case, from the platform's generator or
  lb-core's (`sync/ids.rs`), so ids made by different platforms, or by an import, have one form; a
  profile or tab id made before is kept as it is. A tab group's id is a UUID, or a token as
  Chromium's tab groups have. A kept profile's new id is a UUID too, made from a hash of the old
  one, so a platform that keys its own data by a profile's UUID (iOS's website data stores) can use
  it as it is. Ids lb-core derives from content (a setting's, from its profile and key; an archived
  tab's; a pinned tab's in the older kinds) are its own form.
- **Mirrors.** Each model a platform syncs (the profiles, the spaces, a profile's bookmarks, a
  space's tabs, a profile's settings and each kind kept by key) is a mirror, and lb-core keeps its
  **base**, saved with the sync state: the tree the model and the records last agreed on. The shell
  hands lb-core a tree whole after each change made on the device and after each time it applied the
  records, saying which; of a kind kept by key, only the items that changed. After a change, what
  differs from the base goes up: a field, parent or order changed here, a node new here, and a
  delete for each node in the base that the model no longer has, so a tab closed just before the
  browser quits, or is killed, is still closed everywhere at the next start. After applying, the
  base becomes the tree as the model really has it, with anything the shell couldn't apply (a link
  it refused, a window that was closing) as the model has it. So a change from another device never
  looks like one made here, nothing applied here goes back up, and a node whose record is deleted
  comes back only when the model has it and its base doesn't: it was made here since. A shell
  applies the records only after its own last change went up: records worked out before that are
  asked for again (`MirrorTargets`). A base is saved only once its model is surely on disk
  (`Engine::settle_bases`: the shell calls it about every 30 seconds while a base waits, and as the
  browser quits), since a browser killed before Chromium wrote the model starts with an older one,
  whose missing nodes would look deleted here; until then the saved state has the base before it,
  against which the same changes only go up again. A model with none of its base's nodes was lost or
  reset, not emptied by the user, so it meets the group again, deleting nothing; so does every
  mirror once Local State, which has their ids, was lost (`forget_bases`). History the user cleared
  stays cleared. The base stays while a kind of data is switched off, so switched on again it
  catches up as after being offline, deletes included, both ways; only turning sync on, joining a
  group or a lost model meets the group's copy as a union (below).
- **The archive** (auto-archive, ux.md §6) is one record per archived tab, kept by profile and tab
  id (`archived_tab`, `sync/keyed.rs`, as addresses are), under *Open tabs and groups*: a tab
  belongs to the profile of the space it was archived from, also once that space is deleted; one
  from a space this device doesn't have, to the profile whose records brought it. The device keeps
  the profile with the tab (`lb::ArchivedTab::profile`), not in the record, and deletes the tab with
  it (lb-core's `archive::is_of`). A profile takes no tab its records bring that is another
  profile's here: they are out of date (`archive::takes_synced`). Its record carries its link,
  title, name, space, group, its `order` among the tabs archived with it, for which a check's
  records are set all at once (`archive::with_items`), and when it was archived; lb-core drops a tab
  after 30 days, and its record with it. Restoring or removing a tab deletes its record; a restored
  tab or group comes back with a new id. The auto-archive setting is one browser-wide `setting`
  record (`auto_archive`, in the browser's scope, `""`, not a profile's), since it is one setting
  for the whole browser.
- **Send to device** (ux.md §15) is a `sent_tab` record (`sync/sent.rs`) addressed to one device
  by its id: the page's link and title, the sender's name, the space it was sent from and the
  tab's sync id. Any device of the group can write one for any other, whatever their switches.
  The device it is for takes its own at each check, oldest first, and deletes them; a record for
  a device no longer in the group is deleted by the next device that takes its own. The shared
  layer (`sent_tabs.*`) keeps the group's other devices at hand for the menus and hands each page
  to the platform's shell, which opens it in its space, unless a tab there has that sync id
  already and shows that page (`SentPageHasItsTab`), and shows the notice. The notice's Show
  brings up the tab it opened, or, once that tab took over the sender's tab on the same page as
  it synced here (§8.3, Tabs), the sender's.
- **Addresses, history and the extensions list** are one record per item (`sync/keyed.rs`: an
  address by its id, a visit by its time and link, an extension by its id), mirrored both ways while
  their switch is on. When sync is turned on, an item the records have takes their value and the
  others go up; after that an item removed on one device is removed on the others. An item from
  another device that the model hasn't taken yet (an address on its way to its database, an
  extension still installing or that couldn't be) is neither in the base nor taken for one removed
  here. Two devices' equal addresses, of which Chromium keeps one, become one record, the one with
  the smallest id. Addresses mirror only while the profile saves and fills them (off by default,
  §7.8). History keeps the last 30 days: each device drops older visits' records by itself, writing
  no delete, by the store's time when its own clock is ahead of it, and removes a visit for having
  no record only when it is well inside the 30 days, so no device's clock takes visits from the
  others. A visit is never edited: it keeps the title its page had when it went up. An extension
  from another device installs from the Chrome Web Store; one uninstalled there is uninstalled here.
- On desktop, Chromium stays the source of truth for its own models (§4.4): observers turn
  `BookmarkModel`, prefs and each space's saved tabs into records, and merged records back into
  them; a window showing a space takes its synced tabs at once, and one that keeps the space's tabs
  while showing another, or that session restore brings back, takes them when it shows it (Local
  State `lb.synced_unshown` says that sync changed a space's saved tabs while no window had it, and
  which it closed, so a restored window shows that instead of sending its older tabs up)
  (`chromium/lb/browser/sync/pinned_sync.h`). Profiles mirror from Chromium's
  `ProfileAttributesStorage`, and each shell makes and deletes them as its Settings do
  (`chromium/lb/browser/sync/profile_sync.h`). A deleted profile's mirrors stop with its sync id
  (`SyncScope`, `sync_profiles.h`), though Chromium may keep it loaded, or load it to delete it:
  nothing of it goes up again or comes back. Deleting it writes only its own record's delete
  (Profiles, above): removing its spaces and their tabs here deletes none of their records. One
  Android couldn't make, though another device has it, stays listed and is made when it is opened. A
  space whose profile isn't on this device yet waits, its records untouched, until the profile is
  made. When sync is turned on (the first time, again after it was off, or when joining a group), a
  tree's own copy goes up before the merged records come back, so what only this device had is kept
  (`chromium/lb/browser/sync/sync_start.h`); its base then starts from what it applied.

### 8.4 Files
- **Change files.** A device uploads the records it changed locally since its last upload. It
  doesn't upload again what it got from other devices, except where it changes it: turning older tab
  records into new ones, or keeping a deleted profile (§8.3).
- **Reading.** A device reads the files in the route's order. One that doesn't open is read again at
  the next two checks, and then left alone: a download may have changed on the way, or its key may
  still be to come. Meanwhile the device goes on to the files after it, but decides nothing for the
  group (who is in it, a new epoch, what to drop).
- **Read markers.** Each device keeps one small file saying, per device, up to which change file it
  has merged, without gaps, and when it wrote it. It renews it when what it merged changed (at most
  every 10 minutes) and at least daily, so the others see it is active. What a file says of how far
  a device's change files got counts only up to 2^32 past what is known of it, so none can use up
  the numbers.
- **Snapshots.** Once the change files not yet in a snapshot are at least 20 adding up to half the
  newest snapshot's size, or 500 of any size, a device that has merged them may write a snapshot of
  the merged state covering them. A snapshot is a copy of everything, so it waits for enough changes
  to be worth a copy, and for nothing else: a device that hasn't merged those change files reads the
  snapshot instead and ends with the same records, so a device that is away holds nothing up.
  Deletions go by the newest snapshot at least an hour old, counted from when the deleting device
  first read it (time for a device that listed the files to fetch them; one that finds a file gone
  moves past it, and the snapshot has its records): the change files it covers and the snapshots
  before it that it covers are deleted. So a group holds about two copies of its records and the
  changes since. Snapshots and read markers are ordered by epoch, then by what they cover, then by
  time, never by the writer's clock alone. A device reading the route merges the snapshots there and
  then the change files after them.
- **Epoch changes.** Once every active device (one that synced in the last 90 days) writes in a new
  epoch and a snapshot of it is up, the files of older epochs go: their change files once a snapshot
  covers them, and files refused for being under a replaced key (§8.5). Key files are never deleted:
  they chain the epochs together (§8.5). Files that open for nobody (no key of their epoch opens
  them, or no key file brought their epoch) stay as well, but for when the group has no room left:
  then a device that read each in three checks deletes them, so what a removed device filled the
  group with doesn't end syncing.
- **Devices away.** A device that hasn't synced for 90 days shows as away in the device list, by its
  newest read marker's time, but no later than when this device first read it. One that comes back
  within a year merges the latest snapshot and uploads its offline changes as usual. One that hasn't
  merged the group's files for more than a year has missed deletes the group has since forgotten
  (Tombstones), so it takes the group's records in place of its own, keeping only the records it
  made meanwhile (those whose every field it set since its last upload) and its edits to records the
  group still has, and forgets its mirrors' bases, so each mirror's next sync takes the group's copy
  as it is, as joining to replace does (§8.3, Profiles), once its profiles have met the group's
  again; its profiles take the group's names first, and only those the group didn't have go up.
  Until it has read the whole group, which may take several checks, its shells go on with its own
  records, what they report keeps no base and puts up only what it made, and it keeps the group's
  tokens; a group that isn't whole on the route yet, as one just made again, replaces nothing. How
  long a device has been away goes by the latest time it read the group, so a wall clock set back
  for a while doesn't make it look away, nor a group look gone.
- **Tombstones** are kept for a year, then dropped, but for a removed device's: that one stays, and
  so do the records of epochs and of the recovery phrase (§8.7). Every device drops what sync no
  longer keeps by the same rule after each merge, not only the one writing a snapshot, so every
  device's records are the same. A device away for longer takes the group's records (Devices away),
  so no delete it missed is undone. A deleted profile's records, its own tombstone included, go only
  once every device has confirmed its delete (§8.3), however long that takes, with the mirror bases
  of what it named. Dropping a folder's delete also drops what it hid (records added to the folder
  before the delete was seen, which have no tombstone of their own). Deletes of kinds kept by key,
  outside any tree (a history visit, an address, an archived tab), keep no fields, and history
  visits, archived tabs and their deletes go after 30 days, by when the visit was or the tab was
  archived; dropping one writes no delete. How old something is goes by the store's time (the `Date`
  header of its answers) when that is earlier than the device's own clock.
- File names are random, and whether a file is a change file, a snapshot or a read marker is
  inside its encryption. The route sees how many files there are, their padded sizes and when
  they change, nothing else. An epoch's key file starts with its own mark byte, so a device tells
  it apart before opening anything.
- **A group gone from the route** (the sync store answers `no_group`): a device that reached the
  group within the last year makes it again, with the store token hashes of the group's devices and
  its recovery phrase (as `tokens/keep` names them), so every device keeps its access, uploads a
  snapshot first and reads the route from the start. The made-again group is another incarnation in
  `head` (§8.8), so the other devices read it from the start too, upload a snapshot of their own and
  carry on, and the keys and what replaced them stay as each device knew them. The key files the
  route lost go back up, the oldest first, sealed to the group's devices as they are now, so one
  that was an epoch behind still gets the current key. A device let in that never read the group
  doesn't make it again, since it couldn't name the others; it waits for one that can. Nor does one
  that is turning sync off (§8.7): it is out of the group. A device that hasn't reached the group
  for more than a year (the store deletes a group no device used for a year) stops syncing, keeps
  its data, and Settings → Sync asks for sync to be set up again.

### 8.5 Encryption
- **Sync key.** The first device makes a random 256-bit sync key. It never leaves the group's
  devices except sealed to one of them (§8.6, §8.7). The key belongs to a numbered **epoch**; a
  new epoch, with a new key, starts whenever a device is removed (§8.7).
- **Key schedule.** HKDF-SHA256 derives a content key from the sync key. The group id is random
  and stays the same across epochs. On the sync store each device has a random write token of its
  own (§8.8), which no epoch changes.
- **File format.** A header (format version, epoch, a random 32-byte salt), then the body
  encrypted with ChaCha20-Poly1305 under a per-file key, HKDF(content key, salt). A key used for
  one file only can't repeat a nonce. The header is authenticated with the body. The plaintext
  is the sending device's id and sequence number and the records as JSON, compressed with
  deflate in format version 2, padded to the next size bucket (powers of two from 4 KB), so
  compression only moves a file down whole buckets. Each device's record says the newest format
  version it reads (`reads`: 2, compressed files; 3, 4 and 5, those and key files up to that
  version); a device writes a version only while every device of the group says it reads it,
  since an older one can't read it and would move past it. A device from before version 2 has no `reads` and keeps
  the group on version 1 until it is updated, and an updated device raises `reads` in its record
  with its next upload.
- **Device keys.** Each device has an X25519 key pair; the public half is in its device record.
- **Device names.** A device record's name is a field like any other: any device of the group can
  change it (Rename), and the newest write wins. Names are cleaned before they are kept: control
  characters out, spaces collapsed and trimmed, at most 40 characters (lb-core's
  `engine::clean_device_name`).
- **Key files.** Epochs from 2 on have a key file each; a group's first epoch has none: its founder
  makes the key, and other devices get it from a welcome (§8.6). A key file (format version 5) names
  in its header the device that wrote it (its public key) and the route's cursor up to which that
  device had read when it chose the recipients. It holds:
  - The epoch's sync key, sealed to each remaining device and to the recovery key if there is one,
    in the order of the list below: X25519 of an ephemeral key with the recipient's, then HKDF
    ("little-browser sync key file entry") and ChaCha20-Poly1305, the header as associated data.
    The ephemeral key derives from the sync key, the header (with its random salt) and the
    recipient, so whoever has the key can make every entry again and see whether it is right.
  - The key's id (derived from the sync key and its epoch, so the same bytes in another epoch are
    another key) and the list of every recipient's public key, both sealed so that every device of
    the epoch before can read them, and nobody else. So a device the file doesn't go to still knows
    which key the group goes by, and who has it.
  - For each recipient, a tag over the rest, under a key derived from X25519 of the writer's device
    key and the recipient's: it shows that recipient who wrote the file.
  - A MAC over everything before it: HMAC-SHA256 (HKDF with the MAC key as salt) under a key HKDF
    derives from the previous epoch's sync key ("little-browser sync key file mac"). So only a
    device holding a key of epoch N−1 can write epoch N's key file.

  Only what every device of the epoch before finds wrong alike makes a key file malformed, such as a
  list that doesn't open, or a file as large as the smallest sync file (about 4 KB), which the key
  file of the largest group (16 tokens, §8.8) stays well below. Key files stay on the route, so a
  device that was away for long still finds the chain to the current epoch.
- **Which key counts.** The MAC doesn't keep out the device being removed, which holds epoch N−1's
  key, and two devices may start an epoch at once. So the order of an epoch's key files on the route
  decides, by a rule that gives every device the same answer whatever it learned first
  (`core/lb-core/src/sync/keyring.rs`): the first counts. A later one replaces it only when the
  first names its writer and didn't give it the key (*Cheated devices*), and it goes to no one that
  the first left out. After a key from a key file of version 5, or the first key of a group that
  began with that version, only one of version 5 starts an epoch. A key file of an
  epoch that is over never counts, and an epoch started on a key that doesn't count, or that another
  had replaced before, doesn't either. A device whose own key loses writes again, under the group's,
  what it had written. A key file that isn't authentic is left alone, never taken as removal, so
  whoever can upload a file (another token, the store) can neither hand a device a key of their own
  nor make the group think it was removed. A device also never writes with a key a removed or
  departed device wrote or received, nor with one whose key file names a writer that didn't write
  it, nor, for long, with one whose writer no device record names: it starts the next epoch first.
- **Cheated devices.** A stolen device can start an epoch whose key file names a device and gives it
  something other than the key. The cheated device sees that, since the file says which key it
  carries, and waits: it isn't removed, and writes nothing meanwhile. Every device that has the key
  sees whom the file cheated, and gives them the key, the recovery phrase too, in a key file of its
  own; also when another key has replaced that one since, as they can't tell without it whether that
  one may. The cheated device takes it from any of them, as it knows the key's id. If nobody has
  given it after 10 minutes, the file cheated them all, or the rest are off: the cheated device
  writes another key file for the epoch, which replaces the first. Devices that have the first key
  check that its writer was cheated; one that was cheated as well takes the replacement, and checks
  once it gets the first key. So a stolen device can neither split the group nor stop it this way.
  What it can still do until it is removed is what any device can: remove the others, delete files
  from the route, and start one epoch after another.
- **Being left out.** A device that an epoch's key file doesn't go to was removed if the file's
  writer knew of it: it had read another device's file with its record (its own files don't count,
  since the group may refuse them). If not, the device was being let in as the epoch began. Its
  device record names the device that let it in (`let_in_by`), and that device, seeing it lacks the
  key, writes a key file of the epoch that seals the same key again, to such devices alone, once the
  device that started the epoch told of it (§8.7): the new device may just have been removed. The
  new device takes the key only from the device that let it in, which its welcome named, and only
  the key the group goes by. When an epoch has more than one key file, a new device that none of
  them names can't tell which one counts, so it goes by the word of the device that let it in: the
  welcome, and each key file that seals a key again, says how far that device had read, and that
  decides between the key files up to there. The newest word counts, so an older one put up again
  changes nothing, and it never makes an older version's key count. Until then it reads on as far as
  it can and writes nothing; it stops, saying it was removed, once the device that let it in is no
  longer in the group, or after a week by the sync store's time, so that a clock set right meanwhile
  ends nothing. One let in by a version that names nobody has nobody to wait for, so it was removed.
- **Going on alone.** Which key counts depends on the order of the key files on the route, and a
  stolen device can delete one, or put it back in another place, before another device has read it.
  The two then go by different keys, and neither can use what the other writes. So a device counts
  the files that came after its key's own key file and that it can't take, whatever epoch they are
  of, whether it lacks their key or saw it replaced. Once they have kept coming, never more than 4
  days apart, for more than a week if it hears from none of the others, or two weeks if it hears
  from some, it stops and says that it was removed, and can be let in again (`Engine::is_left_out`).
  A device that hears from at least half of the other active ones goes on: they are the group, and
  whoever puts up files that open for nobody can't end it. One that never heard from the device that
  let it in needs more than half, since those it hears may be only the ones it let in itself. One
  that is damaged, or that a removed device left behind, doesn't do that. While a stolen device is
  still in the group and keeps this up, a device that is let in just then may have to be let in
  again.
- **Older key files.** In version 4 the writer's device key seals each entry too, and there is no
  tag: only the recipient itself can tell that it was cheated, and takes the file as malformed while
  the others go by it. So a later key file replaces it when its writer was a recipient of the key in
  use and it goes to no one that key left out. A group goes over to version 5 with a new epoch, by
  itself, once every device of it reads that version and none's public key is unsure (§8.7); it
  never goes back. A device that doesn't read version 5 can't be let in from then on: the one that
  shows the code says that the other has to be updated first. One let in just as the group goes over
  gets each key in a version 4 key file from the device that let it in, until it is updated. Version
  3 has no cursor, and tells the key's recipients only whom it went to; it is written while a device
  of the group doesn't read version 4, and read always. Version 2 has no writer and no list, its
  entries sealed by an ephemeral key only; it is written while a device doesn't read version 3, and
  read only until the group's key files have gone to version 3: until then a removed device could
  still hand the others a key of its own. A new device says in its hello what it reads (§8.6), so an
  epoch that starts before its record arrives has a key file it can read
  (`core/lb-core/src/sync/keys.rs`, `engine.rs`).
- **Replaced keys.** A sync file under a key that a key file before it on the route replaced (a
  newer epoch's, or a later one of its epoch), or under a key that never counted, is refused,
  whoever wrote it: a removed device still holds the old key and could otherwise write records
  everyone merges. A device that uploaded under a key before reading the key file that replaced it
  writes a snapshot under the new key once it has, which brings what the others refused. Refused
  files go when the files of older epochs go (§8.4). A device keeps, outside the keychain, what it
  knows of each key (its key file's place on the route, writer and recipients), of those it doesn't
  have too, so a replaced key stays replaced across restarts and a route that lost its files. A
  welcome says where each of its keys was replaced, so a new device refuses the same files.
- **Primitives:** ChaCha20-Poly1305 (IETF, 96-bit nonce), HKDF-SHA256, HMAC-SHA256, X25519,
  SHA-256 and the system's random generator, and for pairing CPace (§8.6). BoringSSL has all of
  them, CryptoKit all but CPace. XChaCha20 is avoided
  because CryptoKit lacks it; per-file keys make it unnecessary.
- **Where the code is.** lb-core defines a small `Crypto` trait. Desktop and Android implement it
  with BoringSSL through the `cxx` bridge, iOS with CryptoKit, and lb-core's cargo tests with
  RustCrypto crates as dev-dependencies, which never reach the browser (§4.4). One set of test
  vectors runs against every implementation: the standards' own (`sync::crypto::known_answers`)
  and the format's (the derived keys and a sealed file, `sync::crypto::format_vectors`), each
  run on every `Crypto` implementation (`core/lb-core/tests/crypto.rs` for RustCrypto's).
- **What a route sees:** the group id, file count, padded sizes and times; our sync store also
  sees IP addresses and each device's platform and Little Browser release (§8.8). Never record
  contents, types or counts.

### 8.6 Pairing
- **Starting.** Turning sync on makes the group on that device: group id, sync key, device key.
- **Adding a device.** Pairing goes one way, the same on every platform: the device that already
  syncs shows an 8-digit code (*Add a device*), and the new device's user types it (*Join with
  another device*). The code works once, for 10 minutes. The first 3 digits pick the group's
  **pairing slot**; all 8 are the password of CPace (CPACE-X25519-SHA512, in BoringSSL on both
  ends, through `Crypto::pake`), a password-authenticated key exchange.
  1. The group's device puts its CPace message in the slot. The new device reads it and answers with
     its own and its hello (its name, platform, public key and its own write token for the sync
     store, and the newest file version it reads), sealed with a key derived from the key the two
     now share.
  2. The group's device opens the hello and asks "Add ‹device›?".
  3. On yes, it lets the new device's write token in on the sync store and writes the welcome (the
     group, its route, its own public key, what it knows of up to 8 of the group's devices (§8.7,
     *Whose key is whose*), and the group's keys, the newest 28 at most, with where on the route
     each was replaced, in which incarnation of the group, and whom the current one went to; the
     keys are also sealed to the new device's public key) into the slot. The new device reads it and
     clears the slot, and the code is used up. Until then it checks the slot every 2 seconds, and
     gives up when the code expires (`core/lb-core/src/sync/join.rs`); the group's device's side is
     `typed.rs`, with the steps after yes (the token, the welcome) in `pairing.rs`'s `LettingIn`.
     The new device's answer and the welcome are each sealed once, and a retry sends the same bytes
     again. After a write whose answer was lost, the new device reads the slot again before writing;
     the group's device, finding the slot gone when it writes a welcome again whose answer was lost,
     takes it that the new device read it and counts it in, unless that is in the code's last
     minute, when the slot may have run out unread: it takes the new device's token off again
     instead. It saves the new device before it sends the welcome, so one that quits, or whose user
     stops, before the answer comes counts it in as well (at its next check, unless the new device
     left or was removed since), and gives it the keys it lacks. Either that, or a slot lost another
     way (a standalone store that restarted), may leave a device in the list that never syncs, which
     any device can remove. A wrong code gives the two devices different keys: the hello doesn't
     open, the group's device says so in the slot and the code is spent, so each code allows one
     guess. CPace protects the code: someone who watches the slot can't get the key or test a guess
     against its messages, only take part in an exchange, which ends it; the welcome's keys are
     sealed to the new device as well (`pairing.rs`). The group's device picks other digits when
     their slot is in use. A device that already syncs refuses a code: it says it already syncs.
     iOS's CryptoKit has no CPace, so an iPhone or iPad needs one of its own to pair.
- **Where the pairing slot is.** With Little Browser's servers, on the sync store (§8.8), which
  deletes it when pairing finishes. With own storage, a file in the shared folder by default, so the
  group never touches our servers. The new device first asks for the folder. Each step then takes as
  long as the provider takes to sync, often a few minutes, and the screen says so. The user can pick
  *Pair through Little Browser's servers instead*. The screen explains exactly what that sends: two
  encrypted messages of up to 4 KB, deleted when pairing finishes (unreadable after 10 minutes if it
  doesn't). Our servers see the two devices' IP addresses and never any sync data.

### 8.7 Removing a device, recovery
- **Leaving.** *Turn off sync on this device* stops syncing and keeps everything on the device. The
  device marks itself as left, takes its token off the sync store and forgets the group (its keys
  and state; a later Turn on sync starts or joins a group afresh), and the next remaining device to
  sync starts a new epoch, since the leaving device still knows the key. On the group's last device
  it also deletes the group from the sync store. That it is leaving is saved with its state, so one
  whose browser quits meanwhile goes on with it at the next start. Before it forgets the group it
  reads the route once more: if another device's new epoch came just before what says that it left,
  it says so again under the new key. The others also keep only the group's tokens on the sync store
  (below): a stolen device could say that it left to be gone from the list, where it can be removed,
  and keep its token.
- **Removing.** Any device in the group can remove another (a lost, stolen or sold one). The device
  that does starts a new epoch: a new sync key sealed to the remaining devices, but not to the
  recovery phrase, which ends (*Recovery phrase* below), and a new snapshot under the new key; files
  of the old epoch are deleted once every active device (§8.4) has moved on (their key files stay).
  The other devices keep their tokens and read the new key from the epoch's key file. The removed
  device keeps what it already downloaded and can read nothing newer.
- **Shutting it out of the sync store.** The device that removes it takes its token off the sync
  store, and keeps only the group's tokens, as below, before it writes the new epoch's key file,
  then reads what came until then: the removed device can neither put a key file of its own just
  before that one nor delete it. That doesn't wait for the current epoch's record, nor until it
  knows every device that epoch's key went to: the removed device could have started the epoch, and
  withhold the one or make up the other. If the store can't do that, the epoch doesn't wait for it.
  Every device of the group, at its first check after reading the removal, also keeps only the
  group's tokens (after a device only left, once it has also read what came before its own last
  upload): its devices' and its recovery phrase's (`POST …/tokens/keep`, §8.8). That takes off every
  token the removed device let in for no device, and every one those let in, which no record names;
  and since every device does it, a removal made by a version that doesn't still shuts the device
  out. A device that finds another hash than its own token's in its device record writes its own
  back. A device let in by one that stays has a day for its own record to reach the route before
  keeping the group's tokens would take it off: until then the store keeps it, and devices keep the
  group's tokens again when that day is up. A device may still reach the route after its removal
  (own storage, a store without `tokens/keep`, or for that day when it was let in less than a day
  before its removal); what keeps it out then is the new epoch's key, which it can't replace with
  one of its own, and the old key, under which nothing it writes counts any more (§8.5).
- **Whose key is whose.** Every device can write every record, so a stolen one could put its own key
  into another's device record, to get the next epoch's key, or its own token's hash, to stay on the
  sync store; or make up a device with another's key. A device therefore goes by the public key and
  the token's hash that each device's record gave first, which it keeps with its state (a device has
  one of each for as long as it has its id), and one that a device has counts for no other. A new
  device gets them from the one that lets it in, whose welcome names up to 8 devices (§8.6), first
  those whose record says something else by now; it goes by the records for the rest, as a device
  restored from the recovery phrase does for all. What a device reads first may still be made up:
  one that was away can read a snapshot that a stolen device wrote meanwhile. So when a record gives
  a second key, or one with the last stamp there is, a device that didn't let that one in, or wasn't
  told of it in its welcome, seals no epoch to it, unless it has the current key already, and first
  got one, of the epochs in a row up to that, from a device still in the group or from the recovery
  phrase, which a removal ends. The device that let it in gives it the key (§8.5). Of two token
  hashes such a device keeps both on the sync store, and once more a day later, when the device has
  had the time to put its own back; when all it has is one with the last stamp, it takes no tokens
  off and leaves that to the others. A device puts right what others wrote over in its own record,
  and goes by its own word on whether it left. The devices that a removed one let in are in the list
  like any other, and stay until they are removed too.
- **Who starts the epoch.** An epoch record lists the devices its key went to, one field each, so
  two devices let in at the same time on two devices both count. A device that removed another, or
  the recovery phrase, starts the next epoch itself, at its next check, whoever the current key is
  said to have gone to. After a device left, the first remaining one to sync does. When two do it at
  once, the epoch gets two keys, of which every device goes by the same one (§8.5), and the device
  whose key it isn't writes again what the others refused. A device decides this only once it has
  read everything on the route and, unless it removed one itself, knows every device the current key
  went to. One that doesn't know them, as after restoring from the phrase, waits a week before it
  starts an epoch that its key's file doesn't name it for: the others may only be off, and it would
  shut them out. The epoch's record goes up right after its key file, and names the key, so that
  neither a device let in meanwhile nor another attempt at the same epoch passes for it. Until it
  has come the others start no epoch: it may say that a device they still list was removed. They
  wait for either 10 minutes at most, counted from when they first had the key: the device that
  started the epoch may have stopped in between, and a removed one may have named a device that
  isn't there. Then they go by whom the key file says the key went to, and start another epoch when
  it doesn't say (version 2). No epoch's key ever goes to a device that the one before didn't go to
  and its record doesn't list, and the key file then doesn't say that such a device was removed. A
  device that stopped before it told of an epoch does so with the next one it starts. The device
  that started an epoch puts a copy of everything up under its key at once. Epochs are numbered up
  to `u32::MAX`, and none comes after it.
- **Letting a device in** (§8.6) writes the new device's device record, from its hello, along
  with its place in the epoch record, so the others list it before it has synced.
- **A removed device coming back** finds the sync store refusing its token, or a key file that
  leaves it out (§8.5), so it knows it was removed. It says so, stops syncing and keeps its data.
  There is no remote erase: a thief can keep the device offline, and the operating system's own
  erase (Find My, Find My Device) wipes it reliably. Leaving and removing never delete anything on
  the devices that still sync.
- **Recovery phrase.** Optional: offered when sync is turned on, skippable, and available later in
  Settings. It is 24 words from the BIP-39 English list, encoded as BIP-39 encodes 256 bits with a
  checksum: the group's id (128 bits) and a random recovery secret (128 bits). The secret derives a
  recovery X25519 key pair and, on the sync store, a write token of its own; devices keep only the
  public half and the token's hash, and while there is a phrase, every new epoch's key is also
  sealed to the recovery key. So a stolen device can't use a phrase made elsewhere, and a new device
  finds the group, reads its key files and joins with the phrase and the route alone.

  The phrase stays valid when a device leaves, but removing one always ends it: whoever has a stolen
  device can make a phrase on it, and nothing in the phrase's record proves which device made it.
  The epoch a removal starts isn't sealed to the phrase, the group's recovery fields become null,
  its token goes with the removed device's (`tokens/keep`; one that a device that stays let in less
  than a day before goes once that day is up), and the user makes a new one. The null is stamped
  right after the phrase it ends, before anything a device could write then, so one made on another
  device meanwhile, of which the removing device hadn't heard, outlasts it: its maker starts another
  epoch, sealed to it too.

  On any device but its maker, a phrase counts only once the current key went to it: the epoch's
  record says so, which only a device with that key can write, and so does its key file, if that
  says whom the key went to. A version 5 key file from a device still in the group is enough alone:
  the record may never come, and a device that lost a race for the epoch writes its own there. One
  whose key is a device's never counts. Its token's hash is the one written together with its key,
  whatever is written over it, and its maker writes that back. So nothing that a removed device
  writes about a phrase brings it one that opens what comes after. A phrase that still lacks the key
  a day after it was made (its maker was away) ends in a group that a device was ever removed from
  or left, since its token may be off the store by then.

  The device that makes the phrase writes the key file of the epoch the phrase starts with the
  recovery key as its writer (§8.5), with the tag that proves it, which nobody without the phrase
  could: its public key alone, which every device has, isn't enough. It keeps the recovery key's
  private half with its own secrets, and starts an epoch so again, for as long as an epoch another
  device started meanwhile might not go to the phrase: until a copy of everything is up under a key
  the phrase opens and every active device writes with it. Restoring reads the group's files as a
  device holding the recovery key would, by the rules every device reads key files by (§8.5), from
  that epoch on; the phrase counts as replaced or removed when an authentic key file of a newer
  epoch isn't sealed to it. A phrase whose epoch has no such key file (made while a device of the
  group read only version 2 key files, or by an earlier version) is restored from the oldest epoch
  sealed to the recovery key, which a device that once held the group's keys could fake: making a
  new phrase gives it one. Restoring adds the new device to the group and never replaces its own
  data: what it has meets the group's as when joining (§8.3). A phrase that opens the keys of a
  group with no records to read restores nothing: it fails, saying the servers couldn't be reached,
  rather than join an empty group. A restore that fails or is cancelled takes the token it put on
  the store off again. Making a new phrase, or removing it, starts a new epoch and takes the old
  token off the store, so the old phrase opens nothing newer; removing it sets the group's recovery
  fields to null (`core/lb-core/src/sync/recovery.rs`).

  **Who made it, and telling the other devices.** Making a phrase takes the device's unlock (§7.14),
  so a stolen device isn't enough on its own. A version changed to skip that, or a device with no
  screen lock, still makes one, and can then leave the group with its phrase still good; so the
  other devices tell their user (ux.md, "Device unlock").
  - Each device keeps, with its state, the public key of the last phrase its user knows of: one made
    here, one there when it joined, restored or first ran a version that keeps this, or one
    answered in the notice. The notice is due while the group's phrase (`Engine::has_recovery`) has
    another key. So it doesn't come for a phrase that doesn't count here, which opens nothing newer.
  - Where and when come from the stamp on the record's `public_key` (§8.3), which only the phrase's
    maker writes, and the name from that device's record, also once it left. It is what the maker
    says of itself: a changed version could name another device. So the notice removes the phrase
    first, which ends that way in whoever made it, and only then points to the devices.
  - The answer never syncs, as the device that made the phrase could write it too.
  - *Remove the phrase* names the key it is about, and does nothing if the group has another by
    then. It is `remove_recovery`: a new epoch, which goes neither to the phrase nor to a device
    that left.

- **Telling the other devices of a new one.** Letting a device in takes the unlock
  too, at the yes that sends the welcome (§8.6); without it, a stolen device could let another in
  instead of making a phrase, and that one would stay after the stolen one's removal. The other
  devices tell their user of it for the same reason as of a phrase, and by the same rules:
  - Each device keeps, with its state, the ids of the devices its user knows of: those it let in,
    those in the group when it had first read it whole or first ran a version that keeps this, and
    those answered in the notice. One let in while the group is still being uploaded finds nobody
    there, or only others let in then: it waits for the device that let it in before it takes them
    as known, for a day at most. A device that left is taken off,
    so one that comes back is new. The notice is due for every other
    device in the list, made-up ones included, as they too can be given the key.
  - Who let it in is its record's `let_in_by`, and when is that field's stamp. A device restored
    from the phrase writes `recovery` there itself, which is no device's id, so nobody takes it for
    one it let in. Without the field (the group's first device, or one let in by an older version)
    the notice says neither. Both are what a device says, as with a phrase: a hint to the user, by
    which the notice decides nothing.
  - Its removal is as from the list, so it ends the phrase and takes its token off the store. But
    for a device that left or was removed meanwhile it does nothing (`remove_told_of`), so an old
    notice ends no newer phrase.
- **Joining takes the unlock too** (§7.14), and so does restoring: what the device has goes to the
  group, which could be one of whoever holds the device.
- **Losing devices.** Losing some devices loses nothing: each device holds the full data and the
  keys. Losing every device without a phrase loses the synced data; that's the price of us
  holding nothing readable, and the UI says so plainly.
- **Mobile background limits:** iOS gives apps little background time, so phones sync mainly when
  the app opens.

### 8.8 The sync store (Little Browser's servers)
- **What it is.** An open-source HTTPS service, `server/sync-store/` in this repo (Rust, not
  part of the browser build, so not limited to Chromium's crates). It keeps each group's
  encrypted files and pairing slots, and nothing else. The protocol logic sits over a storage
  trait with two front ends: a standalone binary that keeps files on disk, for anyone running
  their own store, and the AWS Lambda build Little Browser runs. Little Browser's store keeps
  its data in the EU (AWS, Ireland) and is reached through Amazon CloudFront, with AWS WAF in
  front, at `sync.littlebrowser.app`, which release builds use; every other build (local, CI,
  tests) uses the dev store, `sync-dev.littlebrowser.app` (`DefaultSyncStoreUrl`, from the
  build's `lb_release_revision`).
- **Protocol** (`/v1`, JSON; every group call carries the device's own write token in
  `X-Sync-Token`, of which the store keeps only the SHA-256; the full reference is
  `server/sync-store/README.md`):
  - `GET /v1/challenge`, then `POST /v1/groups`: a group is created by solving a proof-of-work
    puzzle the store issued (a few seconds on a phone, once per group). That makes creating
    groups in bulk expensive without the store recording anything about who asks. A device making
    a group again after the store lost it (§8.4) also names the token hashes to let in with it.
    Each creation is a new incarnation of the group, with an id of its own.
  - `GET /v1/groups/{id}/head`: the group's latest cursor and its incarnation; the cheap check
    devices repeat. A device that sees another incarnation than the one it read reads the group
    from the start, whatever the cursor.
  - `GET /v1/groups/{id}/files?after={cursor}&bodies=1`: files added since a cursor, with the
    small ones' contents (up to 64 KB each, 1 MB a page), so a device reads hundreds of change
    files and read markers in a few requests rather than one each.
  - Requests with a body carry its SHA-256 in `x-amz-content-sha256`, which Little Browser's store
    needs (CloudFront signs requests to the function with it) and every store checks when it is
    there.
  - `PUT /v1/groups/{id}/files/{file}` uploads a file of up to 4 MB in the request; a larger one
    first asks for an upload address (`POST …/files/{file}/upload`), sends it there and then
    commits it (`POST …/files/{file}/commit`). `GET …/files/{file}` answers with the file or
    redirects to where it can be fetched. `DELETE …/files/{file}`.
  - `POST /v1/groups/{id}/tokens` lets another device in with its own token (pairing, up to 16
    per group); the store keeps which token let it in, and when. `DELETE …/tokens/{hash}` shuts
    one out (removing a device, or one leaving), and the last one going deletes the group.
    `POST …/tokens/keep` takes off every token but the caller's, those it names (by hash) and
    those a token that stays let in less than a day before; a token that goes takes the ones it
    let in with it. Its answer says when keeping the same tokens would take more off, once a
    token kept for being new is a day old. `DELETE /v1/groups/{id}` deletes the group.
  - `PUT`, `GET` and `DELETE /v1/pairing/{slot}`: a pairing slot holding one message of up to
    4 KB, which either device replaces. Creating it needs a puzzle as hard as a group's, and
    each IP address can create at most 30 slots in 5 minutes, since the slots typed codes pick
    from are shared by every group; creating one never replaces a slot that exists (`slot_taken`:
    the device picks other digits), and replacing a slot's message is free but doesn't make it
    last longer. The device that reads the last message deletes it; an unfinished slot can't be read
    after 10 minutes and is erased within two days.
- **The client's side** (`core/lb-core/src/sync/store.rs`, `driver.rs`). A device refuses a
  challenge harder than 32 bits. An upload address's headers go with the upload except
  `content-length` and `host`, which the network sets. `file_exists` on an upload, an upload address
  or a commit means an earlier send of the same file landed, so it counts as sent, at the cursor the
  store gives with it (from a store that gives none: no later than what the device has read); one
  that landed after a key file that replaced its key goes up again under the new key (§8.5). A file
  the store refused in the request (`too_large`) goes through an upload address, and so does any as
  large after it. `group_full` makes the device delete what it can (§8.4) and, if that made room,
  try once more. After a device was removed (§8.7), or a recovery phrase whose record didn't give
  its own token's hash, a check ends with `tokens/keep`, once, and again when its answer says; a
  store without it (`not_found`, `method_not_allowed`) is taken as having nothing to do, and a
  failure asks again at the next check. A download is checked against the size the list gave. A
  request times out after 2 minutes without progress, or after an hour in all, so a large snapshot
  on a slow link still finishes.
- **When devices check.** On opening, on coming to the front (a window of the browser taking
  focus, desktop or phone, unless a check ended in the last 30 seconds), on opening Settings →
  Sync, right after uploading, then every 2 minutes while the browser is in use and every 30
  minutes while it is idle or in the background. A check that can't reach the store is tried
  again after 15 seconds, then a minute, then 5 minutes, then every 30 minutes; one that reaches
  it starts that count again. For a minute after letting a new device in, a device checks every
  5 seconds, so the new one shows in its list as soon as it has synced. A check is one `head`
  request; the file list is only fetched when the cursor moved.
- **Limits.** 200 MB stored per group; uploads per hour and downloaded bytes per day (1 GB) per
  group; requests per IP address, counted by the firewall in memory and never stored (a device
  sends a few every 5 minutes; creating groups and pairing slots also costs a proof of work, and
  an address can create at most 30 pairing slots in 5 minutes, counted by the store: a
  standalone store in memory; Little Browser's, whose many instances share only their table, in
  the table under a keyed hash of the address that changes every 5 minutes and is deleted
  with it); a ceiling on requests
  for the whole service. Turning sync off on a group's last device deletes
  the group, and so does a year in which no device connects (30 days on the dev store).
- **Spending cap.** Little Browser's store has a monthly cost ceiling. If it is reached, or requests
  jump far above normal, the store stops answering until we have looked and restarted it. Devices
  then say our servers can't be reached, try a few times and then every 30 minutes, and keep their
  data; nothing is lost. A group that reaches its limit (200 MB) has its uploads refused with
  `group_full`, as is a file larger than a whole group: the device deletes what can go and, when
  that made room, tries once more; otherwise it says the group's data has run out of room, keeps its
  changes and checks again every 30 minutes.
- **What it sees.** IP addresses, group ids, how many files, their padded sizes and when, when
  each device or recovery phrase was let in and by which (as token hashes), when the group changes
  its key (a key file starts with a mark of its own, §8.5), and the platform and Little Browser
  release each request comes from (`x-sync-client`, `macos/159.0.8154.112-1`; sent on every
  request to the store, never to an upload or download address elsewhere). **No
  request logging**: nothing records IP addresses, group ids or paths (CloudFront and WAF logging
  are off), only aggregate metrics (requests, bytes, groups, blocked requests, and checks per
  platform and release, which shows what releases devices run until an old one is gone; only
  a release published for that platform counts as itself, so clients can't add counts: a
  build that isn't a release counts as `dev`, anything else as `other`, and a check from
  before the header as `legacy`), and once a day
  a report over all groups: how many there are, how many devices and recovery phrases they
  have, how many were used today or yesterday, in the last week and in the last month, how many
  hold half and 90% of a group's limit, and the bytes stored.
  Deleted files and groups are really deleted (no versioning). The
  privacy policy describes exactly this.
- **Losing its data loses nothing.** Devices notice, make the group again and upload a fresh
  snapshot (§8.4), so the store needs no backups.
- **Own store.** The standalone binary is the same code as Little Browser's store. Browsers sync
  through Little Browser's store; Settings have no other store's address, and only the
  `--lb-sync-store` switch, which the demos use, points a browser at another one.

### 8.9 What syncs

Each kind has a switch in Settings → Sync, on each device (`chromium/lb/browser/sync/sync_data.h`):
every kind is on until turned off; a kind turned off stops syncing on that device only, and
turned on again it catches up from its base as after being offline, deletes included (§8.3,
Mirrors). Profiles have none, since every other kind is kept
by profile. A profile sync makes on a device was set up on another, so its first-run questions
whose answers sync brings (the search engine with Settings, the password manager with
Extensions) aren't asked there (`sync_profiles.h`, Local State `lb.sync_made_profiles`).

| Data | Default | Note |
|---|---|---|
| Bookmarks | On | |
| Spaces and pinned tabs | On | Spaces (and profiles, which always sync), pinned tabs and pinned groups; same place and order on every device; space layout only on desktop; logins don't sync |
| Open tabs and groups | On | Today tabs, today groups and the archive; same place and order on every device; the page a tab shows, the shown tab, split views and whether a group is collapsed stay on each device (a group new to one comes collapsed), and so does a tab on the desktop's welcome page |
| Settings | On | Platform-specific settings stay local |
| Autofill addresses | On | While the profile saves and fills addresses |
| History | On | The last 30 days |
| Extensions list | On, desktop only | Installs from the Chrome Web Store; Android has no extensions |
| Passwords, cards | **Never** | That's the password manager's job |

---

## 9. Servers we still need (none can read user data)

| Purpose | What it is | Sees |
|---|---|---|
| Updates and downloads (desktop) | Static files on `downloads.littlebrowser.app` (S3 + CloudFront): the releases, `releases.json`, and on macOS one Sparkle feed per architecture, `updates/macos-arm64.xml` and `updates/macos-x64.xml`, with signed update files under `updates/` (later: Windows' equivalent, and Linux's signed apt and dnf repos; Linux's Flatpak is on Flathub, built from our released files). Homebrew installs download the same files, from a cask in our tap on GitHub (§13), which GitHub serves to `brew` | IP, version and platform. Its log keeps only each request's time, method, file, status and bytes sent (no IP address or user agent), for a week, to count downloads (§13) |
| Mobile distribution | App Store, Google Play; Android's APK and our F-Droid repository (static files on `downloads.littlebrowser.app/fdroid/repo`) | — (store's own data; for people who share usage and diagnostics data with Google, Android itself reports the Play app's crashes to it, and Play Console shows them to us without saying whose they are); the downloads host's log, as above |
| Filter-list updates | Every 4 days, straight from the lists' maintainers: `easylist.to`, `ublockorigin.github.io`, `pgl.yoyo.org`; an hour later after a failed download | IP, version (the user agent); no cookies |
| Widevine DRM component (desktop) | Chromium's component updater, `update.googleapis.com`: the CDM's download, then an update check at startup and every few hours, with no pings, install id or hardware fields; no other component is fetched | IP, the CDM's version, browser version, OS, language |
| Safe Browsing | Google's update API (hash prefixes only) | Hash prefixes, IP |
| Web push (Android) | Google's push service, through Google Play services, only for sites allowed to send notifications that subscribe to it (§5) | IP, the subscription (the site's address and public key, a random id), the versions of the browser, Android and Play services, when messages come and their size; not what they say |
| Extensions (desktop) | The Chrome Web Store: its pages, the extension download, update checks to `update.googleapis.com` every few hours while extensions are installed, and `chromewebstore.googleapis.com` for the details of an extension being installed from the first-run password manager choice or an import, one another program installed, or one being repaired | IP, the update check's contents (§5): installed extensions' ids, versions, state and install dates, browser version, OS, language; the store page also sees which extensions are installed |
| Sync store, for groups that sync through Little Browser's servers (§8.8): `sync.littlebrowser.app`, data in the EU (AWS, Ireland), reached through CloudFront and AWS WAF | Each group's end-to-end-encrypted files and pairing slots; a group unused for a year is deleted; no request logs | IP, group id, number, padded size and timing of files, each device's platform and Little Browser release |

---

## 10. Build cost

- A Chromium source tree is ~15 GB plus 10–25 GB of output; a clean build took ~2.5 h on a 14-core
  M4 Pro, so CI builds on dedicated builders with a compiler cache (§13).
- A new Chromium major comes every 4 weeks, with security point releases in between: each is a
  bump that rebases our patches, then a release (§13).

---

## 11. Build status

| Area | State |
|---|---|
| macOS desktop | Builds and runs: sidebar, spaces and profiles, pinned tabs as a list, command bar, search-engine and password-manager choices, Chrome Web Store extensions (MV3), the ad blocker (network filtering), Peek, the little window, Safe Browsing (standard), branding, quit warning, the updater (Sparkle; in releases packaged with the update key), import from other browsers, tracking-parameter stripping, element hiding, auto-archive, auto-PiP for any playing video, sync and Send to device |
| Linux (x64, arm64) desktop | Builds in CI, with its unit tests, but hasn't been run as a browser yet: its platform entry (on ungoogled-chromium-portablelinux), its data folder and keyring name, the CI jobs that build both architectures on the x64 build runners (arm64's tests run on an arm64 runner), and the Linux halves of the macOS features (import, the window buttons in the title row, the hidden sidebar's edge, the little window's menu item and shortcut, the space keys, the quit warning) |
| Windows desktop | Not built: its platform recipe isn't wired up |
| `lb-core` | Data model, sync records with their merge and tree reading (§8.3), the sync file format and keys over a platform `Crypto` trait (§8.5), the sync store client and a whole check of it for the shells to send (§8.8), one device's side of a route: change files, read markers, snapshots, devices and epochs, and when to check (§8.4, §8.7, §8.8), pairing by a typed code over CPace (§8.6), the recovery phrase (§8.7), the import readers, and the rules every platform shares (spaces, the command bar, filter lists and element hiding, tracking parameters, the search engine choice, pinned close and the tab to show, tab names and pinned links, pinned groups, the password-manager list); linked into the desktop and Android builds through `cxx` bridges, and reached from Android's Java through JNI |
| Android | Chromium with our privacy patches and app ID: build scripts, a patch check and build jobs in CI for arm64 (merge requests that touch the browser) and x64 (manual; Intel and AMD Chromebooks), on the `lb-linux-build` runner. It links our C++ tree, applies the engine patches every Chromium platform shares (`chromium/`), and has the engine's features: the ad blocker with element hiding and its per-site Ads switch, tracking parameters, Safe Browsing (standard, on the desktop's local database) and the shared privacy defaults. `android-arm64` and `android-x64` build it and run its Robolectric tests, and the engine features work on a phone emulator. The shell has spaces, the bottom bar, search, the home, Peek, the little window, first run's password-manager question, a window per profile (reopened with its tabs, one entry in Recents), the tablet sidebar on vertical tabs, bookmarks file import, auto-archive, auto-PiP for any playing video, sync and Send to device; what is left of parity with macOS is in [android-ui.md](android-ui.md), in the order it is built |
| Sync store (`server/sync-store/`) | Built and tested: the protocol over a storage trait, the standalone store on disk, and the AWS storage with its Lambda functions; CI deploys it. Little Browser's dev and prod stores run on AWS |
| Sync in the browser | lb-core has all of it (records, files and keys, the engine, the sync store's client and checks, pairing by a typed code, the recovery phrase and restoring from it, mirrors); the shared Chromium layer has the session over BoringSSL, the service with its files and checks, and profiles, bookmarks, spaces and each space's pinned tabs, pinned groups, today tabs and today groups, the archive, pages sent to a device, each profile's search engine, ads and auto-PiP settings, the auto-archive setting, addresses, history and (desktop only) the extensions list mirrored, run on macOS against a local store (`--lb-sidebar-demo=sync`, and `=sync-pins`, `=sync-profiles`, `=sync-settings`, `=sync-tabs`, `=sync-send` and `=sync-kinds` with two Macs). On macOS, Settings → Sync (from Sync in Settings' menu or the command bar's "Sync"); on Android, Settings → Sync: on both, turning sync on and off, the devices, renaming and removing one, adding a device with an 8-digit code and joining a group by typing one, when this device last synced and a switch for each kind of data (`=sync-data`), the recovery phrase (made, replaced or removed, and offered after Turn on sync) and restoring a group from it (`=sync-phrase` and `=sync-restore` with two Macs), and Send to device. Not yet: own storage |
| Device unlock, the notices of a new recovery phrase or device, and the browser lock (§7.14, §8.7) | On macOS and Android: lb-core has when the browser is locked and which notices are due, the shared Chromium layer the unlock (Chromium's authenticator on Android, Local Authentication on macOS), and each shell its lock screen, notices, setting and first-run question |
| iOS | Not started |

The order of work is desktop, then Android (android-ui.md, "Order of work"), then iOS.
Android comes first because it shares the engine and the Chromium layer with desktop, so each
desktop feature costs it a shell, not a rewrite. From then on a feature is built for every
platform supported at the time (AGENTS.md).

---

## 12. Open-source release

Little Browser is open source. What that means in practice:

| Topic | Plan |
|---|---|
| Licence | Our code: **MPL-2.0**. Chromium: BSD-3 (its third-party notices are generated into `about:credits`). Each file carries the MPL header. |
| Repository | Hosted on **GitLab**, which runs CI and releases. A **read-only mirror on GitHub** (`github.com/little-browser/little-browser`) carries the protected branches (`main`) and release tags; feature, fix and `bump/*` branches stay on GitLab. GitHub pull requests are off, because the next push would overwrite a merge there; GitHub Issues are on for bug reports and ideas, each with a form that asks for the platform (`.github/ISSUE_TEMPLATE`); a GitHub Actions workflow, the only one there, labels the issue with it (`.github/workflows/label-platform.yml`), so Actions stays on there and the mirror's push credential must be allowed to change workflow files. The **Homebrew tap**, `github.com/little-browser/homebrew-tap` (MPL-2.0), holds only the cask the release pipeline writes (§13), with its issues and pull requests off: reports go to the main repository. |
| Name and IDs | **Little Browser**; site **littlebrowser.app**. App IDs use its reverse: macOS `app.littlebrowser.LittleBrowser`, Android `app.littlebrowser.browser`; iOS takes the same `app.littlebrowser.` prefix. An app ID can't change after release without breaking updates and store listings. Logo and usage rules: `branding/`. |
| Contributions | **DCO** sign-off (`git commit -s`) rather than a CLA — lighter for contributors; see `CONTRIBUTING.md`. |
| Trademark | MPL grants no rights to the name or logo. Forks must rebrand (Firefox model). |
| What stays private | Code-signing keys (Android's app signing and upload keys among them), update-feed signing keys, the F-Droid repository key, the Homebrew tap's deploy key, app-store accounts and Google Play's service account key. The certificates' SHA-256 fingerprints are public: `android/signing/`, where `signing-keys.sh` writes each as it makes the key. |
| Closed parts we use | The Widevine CDM (downloaded from Google by the desktop builds); OS media decoders. Nothing closed is in our repo. |
| Filter lists | Not bundled; downloaded at runtime from their maintainers — keeps their licences (GPL / CC BY-SA) separate from ours. |
| Codecs | H.264/AAC are a **patent** question, separate from open-source licensing. Every build turns on proprietary codecs with Chromium's Chrome branding, so it ships ffmpeg's own H.264 and AAC decoders, as other Chromium-based browsers do, and we carry that patent risk. They decode AAC and H.264 below 360p; the OS's decoders take larger and encrypted H.264, HEVC and xHE-AAC on macOS, Windows and Android. Linux has no OS decoders, so ffmpeg's decode the rest there too. |
| Security | `SECURITY.md`: private reporting through GitHub's private vulnerability reporting; we follow Chromium security releases within days. |
| Governance | The core team decides. |

## 13. Build and release pipeline

| Job | Runs on | When |
|---|---|---|
| Fast checks: Rust core, script lint, `patch-check` and `android-patch-check`, release bot | `lb-linux`: small AWS Linux spot, one job per host, so no job finds what an earlier one left there. The release bot's token goes only to its own jobs, through the `release-bot` environment | Every push and merge request; the two patch checks only on merge requests and pushes to `main` that touch the patches, the pins or the scripts that apply them |
| Sync store: checks (with DynamoDB Local and an S3-compatible server as services), the Lambda build, deploy and an end-to-end test | `lb-linux`; deploys on `lb-linux-protected` | Checks when `server/sync-store/` changes; `main` deploys the dev store, tests it, and once that passes deploys the prod store; a `sync-store-v*` tag deploys the prod store directly |
| Chromium build, macOS arm64 and x64 | Macs of our own, one per architecture, each building natively: `lb-macos-arm64` (Apple silicon) and `lb-macos-x64` (Intel), shell runners with a local compiler cache. The Apple silicon Mac signs both architectures' builds (§13, step 5), through a GitLab ID token (`LB_MACOS_SIGNING_ROLE_ARN`). Or, with `LB_MACOS_HOST` `ec2`, arm64 on an EC2 Mac host (mac2-m2pro) allocated per release by the `macos-arm64-host` job | **Release tags only**: hours per version bump; the x64 build is started by hand, as an Intel Mac's cold build takes over 15 hours |
| Chromium build, Linux x64 and arm64 / Windows | 64 vCPU AWS **spot** instances (300–400 GB disk), one job per host. Linux builds both architectures on the x64 runners, because Chromium's clang and Rust exist for x64 hosts only: arm64 is cross-compiled against Chromium's arm64 sysroot, as Google builds Chrome for arm64 Linux. Its unit tests run natively on a Graviton runner (`lb-linux-arm64-build`, the `linux-arm64-tests` job), from the build job's test binaries. `lb-linux-build` / `lb-windows-build` for merge requests, `lb-linux-release` / `lb-windows-release` for protected refs | Linux (`linux-x64`, `linux-arm64`, `linux-arm64-tests`): every merge request that touches the browser, otherwise manual; release tags join with the Linux packages. Windows: once its recipe exists |
| Chromium build, Android arm64 and x64 (`android-arm64`, `android-x64`: x64 for Intel and AMD Chromebooks) | `lb-linux-build`, through the `.linux-chromium` CI template the Linux desktop builds use as well: a fresh `ubuntu:26.04` per job, prepared by `desktop/scripts/linux-build-host.sh` (fetch tools, sccache) | `android-arm64`: every merge request that touches the browser, otherwise manual. `android-x64`: manual. On release tags, both, on `lb-linux-release` (`sccache/release/`) |
| Compiler cache | **sccache** via GN `cc_wrapper`, with Clang modules off (sccache caches no compile that uses them), and on Linux built with our patches (`chromium/sccache`, `chromium/scripts/build-sccache.sh`; stock sccache caches none of Chromium's compiles, which pass AllocToken's mode through `-Xclang`), keyed by file content, so it survives `fetch.sh` recreating the tree. S3 bucket for the spot instances, with separate `sccache/mr/` and `sccache/release/` prefixes and roles (a job's container uses its host's role), and a read-only user for builds on our own Linux machines (`android/README.md`); on our own Macs, their own disk (on the EC2 Mac only when it keeps a persistent data volume). Same checkout path on every runner so keys match | Always |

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
   `fetch.sh --patches-only` for each desktop platform, then `check_patches.py` for all of them, no compile), then the Linux and Android arm64 builds (and Windows' once it exists).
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
   Only the pipeline of the merge itself tags, so a newer push to `main` never cancels it.
   Releases of our own changes on the same Chromium version are tagged by hand with the next
   revision (`-2`, `-3`, …). A revision is 1 to 10 without leading zeros, as Android's version
   code has one digit for it (step 4): CI's release jobs run on tags of that form only, the
   scripts take no other (`release_revision` in `chromium/scripts/lib.sh`), the `release-tag`
   check fails a `v*` tag of another form, and `auto-tag` stops rather than tag past `-10`.
4. **Build.** On the tag, builders run `desktop/scripts/fetch.sh` + `build.sh` from scratch, with
   the compiler cache; signing keys are injected from protected CI/CD variables, never
   committed. `LB_RELEASE=<version>` (the tag without its `v`) gives the
   build its revision (GN `lb_release_revision`), so the About page and `chrome://version` show
   the release, `157.0.8103.78-3`, on macOS and Android alike (`lb::ReleaseVersion()`), and so
   does the macOS update prompt for the installed version; the user agent and everything else sent
   to sites keep the Chromium version alone. A build without it shows the Chromium version, and
   one with it stops on a tree that isn't on the release's Chromium version. On Android the
   revision also goes into the version code Google Play and F-Droid compare,
   `{Chromium build}{3-digit patch}{revision − 1}{ABI digit}` (`android/scripts/version_code.py`:
   Chromium's own form, whose package digit carries the revision, as we ship one package; its
   ABI digit is 4 for arm64, 9 for x64, Chromium's for its CHROME_HIGH builds, so a build without
   a release, ChromePublic's own 2 and 8, is below every release), and the build makes the App
   Bundle Google Play takes next to the APK. Android's release builds (`android-<cpu>`)
   run on the release runners, starting at once, as the macOS builds do.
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
   (`package-macos.sh --input`). Android's `android-<cpu>-package` (`package-android.sh`,
   `sign.sh`) signs the APK with our app signing key (APK signature scheme v3, which every
   Android from 9 reads) and the
   App Bundle with our upload key; Google Play re-signs what it delivers with its copy of the app
   signing key (Play App Signing with our own key), so the APK from our site, F-Droid and Play
   are one app that updates from any of them. The keys are Secrets Manager's
   `little-browser/signing/android-app-signing` and `android-upload`, read through a role only
   release-tag jobs can assume with their GitLab ID token; a signed file must carry the
   certificate `android/signing/` pins, and a release with no key stops, as Chromium's debug key
   is never shipped.
6. **Internal channel.** The signed `.dmg`, and Android's signed APK and App Bundle, are kept as
   pipeline artifacts for at least 30 days; internal testers download them from the tag's pipeline. After
   the Android package job, `android-<cpu>-internal` (`play-android.sh upload`) puts the bundle on
   Google Play's internal track, so the testers' own phones get the exact Play build within
   minutes. The bundle holds R8's map of the renamed Java classes and the native libraries' function
   names, which Play keeps to itself, so the crash stacks Play Console shows can be read
   (`bundle_crash_files.py`). The job may fail, as the first release's does until its bundle is uploaded in Play Console
   by hand (`android/README.md`), and its failure stops nothing else: no other job needs it.
   Play takes one edit at a time, so every job that talks to it shares the publish jobs'
   resource group.
7. **Publish (manual), one build at a time.** Each platform and architecture has its own chain of
   jobs (build, package, publish, then the GitLab release and, on macOS, the Homebrew cask, both
   needing only the publish), each needing only jobs of its own chain, so a build is published as
   soon as it is ready rather than when the slowest one is. After the media check
   ([media-check.md](media-check.md)) and internal testing, a person runs that build's
   `<platform>-<arch>-publish` job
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
   `<platform>-<arch>-release` job writes GitLab's release for the tag from the published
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
   publish job, or, unset, when it is on a newer Chromium version than its platform's release
   before it. Without a `.update.json` (no update key yet) the release is a download only.
   Android's `android-<cpu>-publish` (`android/scripts/publish-android.sh`) puts the signed APK
   on the downloads host and in `releases.json` the same way (stored once: it has no update
   feed), adds it to our F-Droid repository (`fdroid-repo.sh`: fdroidserver's index, signed with
   `little-browser/signing/fdroid-repo`, offering each CPU's newest two releases, with the store
   listing as its description). It needs only the package job, never Google Play, so the APK is
   out on the downloads host and in the F-Droid repository whether Play is set up or not. Then a
   person runs `android-play` (`play-android.sh promote`), the one job that waits for both CPUs'
   publish jobs: it moves the bundles the internal jobs uploaded (or uploads the package jobs',
   if Play hasn't got them) to Google Play's `LB_PLAY_TRACK`
   track (`play.py`: production when unset; the closed test track before Play grants production
   access), with the notes the publish jobs put in `releases.json` as its "What's new", for
   everyone at once, and sends the store listing again. Both builds are one Play release, so
   Google reviews them together, and Chromebooks of either kind get their own CPU's build: Intel
   and AMD ones run arm64 builds too, and Play gives each device the highest version code it
   runs, which is x64's of the two. Run again, the job leaves its own release there as it is and
   sends the listing; a halted release, or another one that Play Console rolls out in stages or
   holds as a draft, stops it rather than being dropped. Run again after a failure, the publish
   job skips what the bucket shows it already did (the APK in `releases.json`, the APK in the
   F-Droid index); a file uploaded but not yet listed is listed, when it is the same file. With
   `LB_DRY_RUN=1` neither job uploads anything.
   A release's files are never replaced or deleted; the F-Droid repository keeps copies of each
   CPU's newest two APKs only, deleting older ones once its new index is served. Later: the exact build arguments and an SBOM
   alongside. Nothing is rebuilt.
8. **Homebrew.** Once a macOS build is public, its `macos-<arch>-homebrew` job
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
For Android: a Google Play developer account (a personal account's first release to production
needs a closed test of at least 12 testers for 14 days in a row, once), Play's service account
key, the app signing, upload and F-Droid repository keys (`android/README.md`, "Signing keys"),
and the role that reads them (`LB_ANDROID_SIGNING_ROLE_ARN`).
The pipeline lives in `.gitlab-ci.yml`. It builds Chromium for macOS (`macos-arm64`, `macos-x64`),
Android (`android-arm64`, `android-x64`) and Linux (`linux-x64`, `linux-arm64`, with
`linux-arm64-tests`); the Windows jobs don't exist until its platform recipe does.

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
