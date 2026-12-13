# Little Browser

A private, streamlined, intuitive browser — Chromium on desktop and Android; WebKit on iOS.
Sidebar-first UI inspired by Arc, which is being discontinued: spaces, pinned tabs, tab groups,
Peek link previews and a command bar, and it imports your Arc spaces and tabs. See
[littlebrowser.app/arc-alternative](https://littlebrowser.app/arc-alternative). Open source under
[MPL-2.0](LICENSE).

> **Status:** the macOS desktop build is in beta, for Macs with Apple silicon or Intel
> ([downloads](https://littlebrowser.app/downloads)): sidebar with spaces and profiles, pinned tabs
> and groups, split view, command bar, Peek, the little window, Chrome Web Store extensions (MV3),
> the built-in ad blocker, tracking-parameter stripping, Safe Browsing in standard mode, import from
> other browsers, auto-archive and built-in updates. Android builds and has the ad blocker, spaces, Peek and the
> little window, and is catching up with macOS ([what's left](docs/android-ui.md)). Linux builds in
> CI but hasn't been run as a browser yet. iOS has its skeleton ([plan](docs/ios-ui.md)); Windows
> doesn't exist yet. Sync is built on macOS
> and Android, through Little Browser's servers, end-to-end encrypted: a device joins by typing an
> 8-digit code another device shows, and they sync profiles, bookmarks, spaces with their pinned
> and open tabs, the archive, settings, addresses, history and the extensions list, and send pages
> to each other; it isn't in a release yet.

## Documents

- [Design](docs/design.md) — architecture, privacy, sync, build and release pipeline
- [Screen layout & interaction](docs/ux.md) — the UX specification
- [Desktop UI](docs/desktop-ui.md) — how the sidebar is built on Chromium's Views
- [Android UI](docs/android-ui.md) — the Android shell, what it shares with desktop and what is left
- [iOS UI](docs/ios-ui.md) — the iOS app: what it shares, macOS → iOS, testing, the App Store
- [Widevine](docs/legal/widevine.md) and [Safe Browsing](docs/legal/safe-browsing.md) — the Google licences and access we need

## Repository layout

| Path | What |
|---|---|
| `docs/` | Design, UX and legal documents |
| `chromium/` | Shared by every Chromium platform: our source tree (`lb/`), linked into Chromium as `src/lb`, the engine patches they all apply and the Chromium version pins |
| `desktop/` | Desktop Chromium fork: build args, the desktop patch series, branding, scripts |
| `core/` | `lb-core`, the shared Rust library (data model, the rules every platform shares, import readers, sync transport trait) |
| `server/sync-store/` | The sync store: Little Browser's servers for sync, which can't read what they keep, and a standalone store you can run yourself |
| `branding/` | Logo masters and the icon export |
| `site/` | The static website |
| `android/` | Android build of the Chromium fork: GN args, patches (privacy and the hooks for our shell), fetch/build scripts |
| `ios/` | The iOS and iPadOS app on WKWebView: its skeleton, lb-core's Swift bindings, build and test scripts |

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).
