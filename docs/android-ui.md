# Android — the shell on Chromium's Android app

How the Android browser is built: what it shares with the desktop build, what is its own, and how
each feature the macOS build has comes to Android. The behaviour is in [ux.md](ux.md) (§10 for
phones; tablets use the desktop layout, §2–§6); the engine and privacy baseline are in
[design.md](design.md) §4.2 and §5.

**Built so far:** Chromium's own app (`chrome_public_apk`) with our app ID and privacy patches,
plus the shared tree: our C++ tree, the shared engine patches and the version pins in `chromium/`,
which the Android build links and applies ([android/README.md](../android/README.md)). On top of it,
engine parity: the ad blocker with element hiding and the per-site Ads switch (page info and Site
settings), filter lists read as for mobile, tracking parameters, Safe Browsing on the desktop's
local database, the privacy pref defaults shared with the desktop, the shared tab and
password-manager rules in lb-core, and lb-core reached from Java (`TabRules`), with Robolectric
tests, and the release version on Settings → About and `chrome://version`. `android-arm64` and `android-x64` (for Intel and AMD Chromebooks) build it
and run those tests, and on a
phone emulator the blocker blocks and hides ads, the Ads switch and setting work, and the media
check passes ([media-check.md](media-check.md)): H.264/AAC, VP9, AV1 and Opus decode, and Media
Source Extensions and ClearKey work; H.264/AAC video plays through Media Source Extensions and
HLS. Widevine isn't checked yet: the SDK emulator has none, so the media check's Widevine probe
needs a device.
The phone
shell, Peek, the little window, first run's search engine and password-manager questions,
multi-profile, the tablet sidebar on Chromium's vertical tabs, bookmarks file import and the
phone shell's and tablet sidebar's second passes (steps 3 to 9 below) are built as far as those
steps say, and so are auto-archive, sync (Settings → Sync, on the
shared sync service), Send to device, the device unlock and the browser lock, as their rows below
say, and the release pipeline
(step 10). Everything else on this page is
specified, not built; the order of work is at the end.

## Approach

The Android build is the same Chromium fork as desktop, so it shares everything below the UI. Our
Android UI is **Java code in our own tree, on top of Chromium's own Android models and views**,
hooked in by thin patches, the way the desktop sidebar sits on upstream's vertical tabs. We don't
fork Chromium's Android UI: we replace the toolbar and tab switcher on phones with our own views and
reuse what Chromium already has (tab model, tab groups, pinned tabs, vertical tabs, the
link-preview sheet, Custom Tabs, page info, settings). These are all in the Android app of the
Chromium version `chromium/VERSIONS` pins.

### What is shared, and where

Every platform is three layers. A rule goes in the lowest layer whose types it needs:

| Layer | What | Platforms | Where |
|---|---|---|---|
| **lb-core** (Rust) | Rules and data on plain types: spaces, tab order, pinned close, tab names and links, pinned groups, the command bar's ranking, filter lists, element hiding, tracking parameters, the search and password-manager choices, import readers, sync | All five | `core/lb-core` |
| **Chromium layer** (C++) | Features on Chromium's engine types: the ad blocker (subresource filter, list downloads), element hiding (renderer agent, Mojo host), tracking-parameter stripping (navigation), pref defaults, saved space tabs, the C++ binding of lb-core (`core_bridge`), engine patches | macOS, Windows, Linux, Android | `chromium/lb` (`src/lb`), `chromium/patches` |
| **Shell** | What the user sees and touches | Each its own | Views: `chromium/lb/browser/ui/views` (macOS, Windows, Linux); Android: `chromium/lb/android`; iOS: `ios/` (Swift) |

- **lb-core on Android** is reached through the same `cxx` bridge as on desktop
  (`chromium/lb/core_bridge`), then from Java through Chromium's JNI generator (`jni_zero`): a
  small C++ class per area with `@CalledByNative`/`@NativeMethods` glue in `chromium/lb/android`.
  No UniFFI, no JNA and no second Rust toolchain inside the Chromium build: Chromium's Rust
  toolchain already builds `lb_core` for Android. UniFFI stays for iOS, which isn't Chromium.
- **Rules move down, not sideways.** A rule that the desktop keeps in `//lb:model` and Android
  needs too moves into lb-core (plain types) before Android uses it; the desktop then calls it
  there. In lb-core: pinned close and the tab to show, tab restore order, tab names and pinned
  links (clean a name, the title to show, settle a pinned link, the name menu)
  (`core/lb-core/src/tabs.rs`); pinned groups (normalise, group after a move, restored group,
  closing a group, its rows and menu) (`pinned_groups.rs`); the load progress line's state
  (`load_progress.rs`); and the password-manager list, with
  each manager's extension id and Android package, and when first run offers it
  (`password_manager.rs`). The desktop's `tabs/` and `password/` files keep only Chromium's types
  around them. What stays in `//lb:model`: rules on desktop-only types (`sidebar_width`,
  `swipe_tracker`, `little_window_rules`, `peek_rules`, command matching over Chromium's omnibox
  types, pinned-group drag and drop).
- **Engine patches are shared.** A patch in `chromium/patches` (engine layer, untagged) applies to
  every Chromium platform. The desktop tree is Chromium plus ungoogled-chromium's patches,
  Android's is Chromium alone, so the shared series is checked on both: `check_patches.py` on the
  desktop's, `android/scripts/fetch.sh --patches-only` on Android's. Where the bases differ, the
  patch is two entries, the desktop's tagged `[desktop]` and its twin `[android]` (none is needed
  today). A hook that only the desktop needs sits
  in `#if !BUILDFLAG(IS_ANDROID)` in the shared patch (`sidebar-prefs.patch`). View patches (Views,
  Cocoa, WebUI) stay in `desktop/patches`; Android's Java hooks and Android-only privacy patches
  stay in `android/patches`, Java and native apart (`check_series.py`). A WebUI page Android shows
  too gets its own copy of the change there (`release-version.patch`: `chrome://version`).
- **One state format.** Spaces live in Local State `lb.spaces`, their tabs in `lb.space_tabs`, in
  the desktop's format, read and written by the same C++ (`chromium/lb/browser/spaces`), and sync
  (design.md §8) moves them between devices through the same mirrors.

### Repository layout

```
chromium/                  shared by every Chromium platform
  VERSIONS                 Chromium (and ungoogled-chromium) pins
  lb/                      our C++ and Java, linked as src/lb
    browser/               engine features and //lb:model (no views)
    browser/ui/views/      the desktop shell (Views)
    android/java/src/app/littlebrowser/lb/…   the Android shell
    android/junit/…        its Robolectric tests
    common/, renderer/, core_bridge/
  patches/                 engine patches every platform applies, with their series
  scripts/                 lib.sh, check_series.py, check_patches.py, check_lb_tests.py, their tests
desktop/                   desktop only: platforms/, args/, view and macOS patches, packaging
android/                   Android only: args/, Java hook and privacy patches, fetch/build
core/                      lb-core
```

`android/scripts/fetch.sh` links `src/lb` → `chromium/lb` and `src/lb_core` → `core/lb-core`, as
the desktop `fetch.sh` does, and applies `chromium/patches/series` before `android/patches/series`.
Every Chromium platform builds `//lb:engine` (view-free engine logic), `//lb:prefs` (the prefs
every platform keeps), `//lb:browser` (browser-process code, which `chrome/browser` depends on),
`//lb:renderer`, `//lb:mojom`, `//lb:page_names`, `lb_core` and `core_bridge`. `//lb:model` and
`lb_unittests` are desktop-only (`!is_android`); the Views code is built by the desktop's view
patches. The Android shell is `//lb/android`: its Java (`:java`, which Chromium's Java depends on
through `android/patches`), whose native side `//lb:browser` adds on Android
(`chromium/lb/android/*/*_android.cc`), and `lb_junit_tests`.

## Features, macOS → Android

Every feature the macOS build has, and how Android gets it. "Reuse" names what is shared or what
Chromium already has.

| macOS feature | On Android | Reuse | Android's own |
|---|---|---|---|
| Sidebar: space header, "Pinned" and the pinned tabs, the divider, "Tabs" and today's tabs (each heading shown even when its section is empty), footer with spaces | Phones: the bar, the page panel (the bar's domain, ⌃ or a drag of the bar up: the page's address and actions, and the browser's own pages, in place of the ⋯ menu), home (the space's tabs above the bar under "Pinned" and "Tabs", both shown even when empty, which a new tab shows in place of Chromium's new tab page) and the spaces sheet (ux.md §10). Tablets (≥ 600 dp, Chromium's tablet width): the sidebar, on Chromium's Android vertical tabs (`AndroidVerticalTabs`), "Pinned" ending its header, Chromium's divider between the pinned and today's tabs always shown, then "Tabs", its footer's spaces centred as on macOS, ＋ in the corner (New space, New tab, New tab group); a tab row's hold menu has the tab's actions, as macOS's right-click (Pin or Unpin, Rename Tab…, Pinned Link ▸, Move to Space ▸, Add to New Group, Close Tab) | lb-core spaces and tab order; Chromium's `TabModel` (which holds tab groups too) and its phone toolbar, at the bottom by default (`bar-at-bottom.patch`), its address showing the domain only (`address-domain-only.patch`), its home button the space button, its menu button hidden on phones (the panel has the menu; a keyboard's menu key still opens Chromium's, trimmed as `PhoneMenu` lays it out), its new tab page without shortcuts (`no-ntp-shortcuts.patch`), and on phones covered by home, the bar keeping its address there as home's input (`home-bar-address.patch`); on tablets `VerticalTabListCoordinator` | `LbPhoneShell` (`app.littlebrowser.lb.shell`, on phones and tablets), made by the tabbed activity's UI coordinator (`phone-shell.patch`); `AllTabsView` (home, docked above the bar; its rules in `Home`), `PagePanel` (what it lists and what each item does; `page-panel.patch` routes the bar's swipe up to it and gives the shell Chromium's menu actions), `SpacesSheet`; on tablets `SidebarSpaces` in the vertical tab rail's header and footer (the footer kept above the system's navigation bar and its gesture zone, where a tap is the system's too), with `SidebarRows` (the title and address rows) above the space (`vertical-tabs-sidebar.patch`) |
| Spaces: new-space dialog, switch, tint, saved tabs per space, their order | Spaces sheet (each space's handle, ☰, drags it to reorder, as the desktop footer's icons do), and tapping a tab in another space's page of all tabs; the tint as a disc behind the space button on the bar and a wash on each space's page of all tabs | lb-core `spaces.rs` (defaults, colours, `space_tint`, which the desktop's tint uses too, and `space_drop_index`, where a dragged space lands); the shared store (`space_store.*` in `//lb:engine`: `lb.spaces`, `lb.space_tabs`) through `SpaceStore` | Switching saves the shown space's tabs and closes them, and makes the target's saved tabs, each unloaded until shown, as after a restart (a phone keeps few pages loaded); back history isn't kept across a switch. Two windows never show one space: a window that opens takes a space no other window shows (a new one if none is free), switching to a space another window shows brings that window up, a window Android recreates keeps the space it showed, and a window opened with a page keeps that page beside the space's tabs. Names and links Chromium's tab state doesn't keep are matched back to its restored tabs from the saved list (`SpaceTabs`) |
| The keys that switch spaces (Ctrl+1…9 and the arrows, in a window, a little window and a Peek) | ❌ Not built: with a keyboard attached, Ctrl+1…8 and Alt+1…8 switch tabs, as in Chromium's Android app; spaces switch from the spaces sheet and all tabs | — | — |
| Move a tab to another space (the tab menu's Move Tab to Space ▸, every other space; another profile's opens the tab from its address) | 🟡 Hold menu and the page panel: Move to Space (ux.md §5), every other space: a tab moved into another profile's space opens there from its address (a window per profile, so it can't move alive); that space then opens, showing it | The shared space store; a tab moved into a space no window shows is added to its saved tabs, as their shown tab | `LbPhoneShell.moveToSpace`, then `switchTo`; `SpaceTabs.withMoved` places it in the saved tabs |
| Send to device (the tab menu's and the command bar's Send to ‹device›; a sent page's "From ‹device›" notice) | The page panel's Send to device… and the hold menu's (home's cards, the tablet sidebar's rows), a list of the group's other devices, for a web page; a sent page opens asleep at the end of its space with the "From ‹device›" snackbar, whose Show brings it up (ux.md §15) | lb-core `sync/sent.rs`; the shared `sent_tabs.*` through `Sync.sendTab`, `Sync.sendTargets` and `Sync.SentTabsShell` | `LbPhoneShell.openSentTab`, `showTabWithSyncId`, `chooseDeviceFor`; `BackgroundTabNotice.makeSent` |
| Windows sharing a space (New Window opens on the window's space; their tabs are one list) | ❌ Android offers no second window of a profile (no New window, no Open in new window: `no-new-windows.patch`) | — | — |
| Profiles per space | Spaces sheet → space options → Profile (or New profile…), and the new-space dialog's profile, as on desktop; a window per profile | The shared space store's profile field; Chromium's C++ `ProfileManager` and its attributes storage, through `Profiles` | `ProfileSpaces` (which space a window shows, when a switch takes another window); `profile-windows.patch`; `profile-prefs-own.patch` so that a profile created after startup loads its own prefs and makes its own database provider (Android's startup holds only the initial profile's), `gcm-driver-per-profile.patch` so that it gets a push-messaging driver of its own (web push reaches only the profile the app starts with: Android's push messages come to one driver), `post-profile-init-once.patch` so that it gets only the per-profile part of Chromium's post-profile setup, and `last-used-profile-loaded.patch` so that Chromium's "last used profile" never loads one synchronously. Multi-profile on Android (below) |
| Settings › Spaces and Settings › Profiles | Settings' basics start with Profiles and Spaces: each space a row ("Profile: ‹name›" below) whose options rename it, change its icon or colour (each shown as a swatch of itself), move it up or down and delete it after asking, and New space; each profile a row with its spaces counted and named, whose options rename it and delete it with its spaces and archived tabs after asking. ❌ a profile's own page, Settings and Import: Android's Settings are the window's profile's. ❌ deleting the first profile: Chromium on Android loads it at every start. ❌ a new space on the welcome page: Android has none | The shared space store; lb-core's `can_delete_profile`; Chromium's `ChromeBaseSettingsFragment` and the shell's dialogs (`ChoicePrompt`, `TextPrompt`, `NewSpaceDialog`) | `SpacesSettings`, `ProfilesSettings`; `spaces-profiles-settings.patch`; `Profiles.delete` (Chromium's deletion helper is the desktop's only: the windows close, the spaces go, the profile leaves the list and its folder is wiped then, or at the next start while it is loaded) |
| Command bar (⌘T, ⌘L) | Search screen: the bar's ＋, home's address, or the page panel's domain for the page's address; the bar stays at the bottom and results grow upward from the input (`suggestions-grow-upward.patch`). Tabs come first, nearest the input: with nothing typed the recent tabs (this space's, then the other spaces' of the window's profile), with text the tabs it finds by name, page title or address, best first; a search for an incognito tab lists none. Not there yet: the desktop's commands (New space, New incognito window, ...) | Chromium's omnibox and its suggestions (history, bookmarks, `TemplateURLService`); lb-core `command_bar.rs` matching and open-tab boost through the shared `command_matching.*` (`Matching`) | `SearchTabs` picks the tabs, `TabSuggestions` hands them to the omnibox, which draws them as basic rows (`search-tabs.patch`) |
| The tabs scroll as a whole: the headings, pinned tabs and today's tabs together | Same: each space's page on home is one list, its pinned rows and today's tabs together (`AllTabsView`) | — | — |
| The page and the sidebar side by side, each with its own keyboard and screen reader order | Phones: home, which covers the page, has the focus while it is up, and Chromium keeps the page from the keyboard and screen readers meanwhile (ux.md §10) | `TabObscuringHandler` | `AllTabsView`, `home-covers-page.patch` |
| Pinned tabs as list rows, drag to pin and unpin | The Pinned section at the top of each space's page, rows or cards (each section has its own switch); hold a tab and drag it to reorder, and across to the Tabs section and back to unpin and pin; the hold menu and the page panel's Pin tile pin and unpin too | Chromium's Android pinned tabs (`TabModel.pinTab`, and `PinnedTabStripCoordinator` on tablets) | Rows on home (`AllTabsPage`) |
| Closing a pinned tab sleeps it, and takes it back to its link | Same: any close of tabs by the user (home's ✕, the menus, a tablet's selected tabs, a keyboard's Ctrl+W, at its first press), from another window's home too. Back never closes a pinned tab | lb-core's `decide_pinned_close`, `choose_tab_to_show` (`TabRules`), `after_pinned_sleep`, `on_tab_shown` (`TabNames`) | `PinnedClose` and `PinnedSleeper`, called from Chromium's tab remover (`phone-shell.patch`) and for Ctrl+W (`onMenuItem`); a sleeping tab is discarded and reloads when shown. A page that may hold typed input (a leave-page handler, and edits) is asked first, as on desktop, through Chromium's own question for a close (`pinned-close-asks.patch`), which Chromium leaves off on Android; Chromium shows the tab for it, so home or the incognito tabs, if that took them away, and the window whose home closed the tab are brought back once the page is left. A tab that goes to sleep or closes under the incognito tabs leaves those on screen. `pinned-tab-back.patch` leaves Back on a pinned tab to Android, where Chromium closes a tab that a link or another app opened |
| Tab names, pinned links (Rename, Edit Link, Use Current Page as Link), a sleeping pinned row showing its link's title | Hold menu (the pinned link's two items under Pinned Link ▸), and for the shown tab the page panel's tab items; Rename and Edit Link ask in a text dialog | lb-core name and link rules through the shared `tab_names.*` (`TabNames`) | Kept with the space's saved tabs (`lb.space_tabs`), written as tabs change, and matched back to Chromium's restored tabs at startup |
| Bookmarks: the address row's star; Chromium's bookmark manager; no bookmarks bar (ux.md §6) | The page panel's Bookmark tile for the shown tab, the search finding them, and Chromium's Bookmarks screen from the panel's row of icons | Chromium's `BookmarkModel` and its Android bookmarks screen; its menu actions, which add a bookmark or remove the page's | `PagePanel` asks Chromium's menu actions (shell-menu.patch carries out ours) |
| Tab groups | Collapsible sections among today's cards, a line between a group and what is beside it; hold menu: Add to New Group, Add to Group ▸, Remove from Group; a group's header held: Rename Group…, Pin or Unpin Group, Ungroup, Delete or Close Group (ux.md §6.1). Tablets: the sidebar's group menu is Chromium's, with Pin Group added; a pinned group's tabs show there as plain pinned tabs, unpinned one at a time | Chromium's tab groups (`TabModel`); a pinned group's menu is lb-core's (`PinnedGroups.menu`) | Section headers on home (`AllTabsPage`); the header's menu (`GroupMenu`); on tablets Pin Group in Chromium's menu (`sidebar-group-pin.patch`) |
| Pinned groups | A pinned group among the pinned rows | lb-core pinned-group rules through the shared `pinned_groups.*` (`PinnedGroups`); the saved tab's group fields | Group rows; saved with the space's tabs like names. A group stays one run of rows after drags and group edits (normalise, group after a move); a new pinned group starts grey, where the desktop tints it with the space's colour |
| Auto-archive: unused today tabs go to the archive; Archived tabs (command bar, footer's space menu, Spaces menu); the setting in Settings › Spaces; asked on first run | Same rules and archive. Archived tabs on home's page panel (tablets: the ⋮ menu's Spaces ▸), a full screen (rows without icons, as the phone's other lists), and, on phones, Archive Now there (the today tabs of the space on screen but those in use, at once); archived tabs in the search screen; the setting a row of Settings › Spaces; the first-run question between the search engine and password manager, which counts as asked only once answered: a window that goes first (recreated, or the app ended) leaves it to be asked again, and nothing is archived until then; the answer runs the first pass. A window looks again every 10 minutes and on each space switch, and archives the saved tabs of spaces no window shows. A tab whose page may ask "Leave site?" is in use and stays, as on macOS (the shared `lb::TodayTabInUse`). Archived tabs lists the window's profile's tabs, also those of its deleted spaces, and *Clear archive* empties only that list, as on macOS (`ArchiveStore.readForProfile`); the screen updates while it is open (the bridge watches `lb.archive` itself), and tapping a row that went meanwhile restores nothing and leaves the screen open. A restored tab is a new tab with a new id; a restored group comes back as one group. Chromium's own archive of inactive and duplicate tabs is off and out of Settings › Tabs (`no-chromium-tab-archive.patch`): auto-archive is the only one | lb-core's `archive.rs` through the shared `archive_store.*` (`ArchiveStore`); a tab's last use is Chromium's `Tab.getTimestampMillis()` | `ArchivedTabsScreen`, `AutoArchiveScreen` |
| Drag a tab onto another tab to make a split view | ❌ Android has no split view (the row below) | — | — |
| Split view | ❌ Neither phones nor tablets: Android has no split view inside a window, and a second window of the same profile isn't offered (no New window, no Open in new window: `no-new-windows.patch`), so windows stay one per profile | — | — |
| Hidden sidebar, sidebar width | Tablets: hidden, nothing of the sidebar stays on screen but a grip in the page's left margin, and it slides in over the page at its full width; slid in, the toggle shows macOS's icon for a sidebar not shown, and a tap on it keeps it shown; 312 dp wide, dragged up to 600 dp by its edge, where a faint grip shows (a drag never hides it); touch has no resize pointer, so the grip stands for macOS's. A window narrower than 780 dp has the sidebar hidden, sliding in. Phones: the bar hides while scrolling | Chromium's vertical-tab collapse, hover expansion and resize; 1 dp wide when hidden (`vertical-tabs-sidebar.patch`), sliding in also in a narrow window (`sidebar-slide-in.patch`) | `SidebarEdge`: the rail's state and what slides it in and out |
| Hidden sidebar's edge zone (pointer just left of the window slides it in) | Tablets: a swipe from the middle of the window's left edge, taken from Android's Back gesture there, or a tap on the grip there, slides it in; a tap on the page slides it out, and so does a tap on a tab, which shows its page (with no pointer to leave the sidebar, picking a page is the sign it's done with). A pointer resting on the edge doesn't: a tablet is touched, and the grip shows where to start. The first hide nudges the grip and shows "Swipe from the left edge to show the sidebar" once. For accessibility services the grip is a "Show sidebar" control. No edge while the rail can't show (vertical tabs off, fullscreen). Phones have no sidebar | Chromium's hover expansion of the rail | `SidebarEdge` (`sidebar-slide-in.patch` attaches it, and tells it of a tab picked in the rail: `tabPicked`) |
| Load progress line along the top of the page | Along the page's edge by the bar on phones (top or bottom, wherever the bar is), just above the framed page on tablets, in the shown space's colour; in place of Chromium's toolbar progress bar, which the little window (a Custom Tab) keeps under its row | lb-core's rules (`load_progress.rs`: grows, never shrinks during a load, fills and fades), which the desktop's `lb::LoadProgress` (`//lb:engine`) shares, through JNI (`LoadProgress`) | `LoadProgressLine` (fed by `LbPhoneShell`, animated; reduced motion jumps), drawn with the page by the static tab scene (`load-progress-line.patch`, `load-progress-line-native.patch`) |
| Peek (Shift+click); Esc closes it | Long-press a link → Preview page: the Peek sheet, its header naming the site; its open-in-tab button = open as tab without reloading, drag down or Back = close; it stays with its tab, hidden while another tab is shown and back as it was with it. On tablets the link menu is the phone's, and the sheet is laid out as macOS's Peek: from a margin at the top to the bottom edge, 8% narrower on each side than the page area (the window while the sidebar is hidden), centred on it | Chromium's link-preview sheet (`EphemeralTabCoordinator`) for the sheet, its page, its header and the link menu's Preview page item | Its "open in new tab" loaded the address again in a new tab; `peek-open-as-tab.patch` makes it hand its `WebContents` to the new tab instead (`createTabWithWebContents`, as Custom Tabs' reparenting does), and `peek-open-as-tab-native.patch` keeps the tab from typing the page for the performance manager a second time, and from starting autofill's keyboard suppressor on a page that already has autofill drivers (with Android's autofill service in use; the suppressor CHECKs that there are none). Chromium closed the sheet on every tab switch; `peek-follows-tab.patch` keeps it with the tab it opened over, as on macOS: showing another tab closes the sheet but keeps its page (`PeekTabFollower`, deciding by lb-core's `peek_tab_action` through `TabRules.peekTabAction`), which shows again, as it was, with that tab, and goes with it or when a new Peek opens |
| "Opened in a new tab" notice, a snackbar (light surface, dark text, **Show** in the accent colour) at the page's top right (clear of an open Peek's buttons), for a link opened behind the page (Cmd+click); a click on it brings the tab up | A link's "Open in new tab": Chromium's plain snackbar (light, dark text, Show in the accent colour, as on macOS), at the bottom where Android shows them, whose Show brings the tab up | The shell's `didAddTab` asks `BackgroundTabNotice` (its launch type), shown on Chromium's `SnackbarManager` | Chromium's own feedback is only the tab switcher button's animation |
| The toolbar at the top of the sidebar, nothing above the page | Tablets: the sidebar's title row (toggle, back, forward, reload, menu) and address row (the address and its security warning as Chromium's location bar has them); Chromium's toolbar folds away while the sidebar is there (a tab shown, room for the rail; not in a desktop window, whose toolbar holds the window's controls), letting touches through to the page, and comes up above the page only to type an address or find in the page, and for a new tab, made only once its search picks something. The ⋮ menu is macOS's, less new windows and extensions (ux.md §10, Tablets), with no icon row: back, forward and reload are in the title row, page info left of the address. Tab Search and downloads aren't in the title row: typing in the address lists the tabs (`search-tabs.patch`), and Downloads is in the ⋮ menu. Phones have no sidebar: the bar is at the bottom (ux.md §10). ❌ The margin above the page doesn't drag the window: an app's window on Android moves by the system's own caption bar, and has no margin of ours to drag | Chromium's toolbar for typing, Find, the menu and page info, and its location bar's address and security (`sidebar-toolbar.patch` folds it) | `SidebarRows`; `ToolbarFold`, when the toolbar folds |
| The page inset on the window's colour, rounded, with a shadow | Tablets, while the sidebar shows, but in fullscreen: the page inset 8 dp on every side, rounded, with a soft shadow, on the sidebar's colour, which the status and navigation bars take too (but in the tab switcher). Phones: the page fills the screen | The margins above and below are browser controls (`TopControlsStacker`, `BottomControlsStacker`), left and right the compositor's inset, for a native page's view too; the static tab scene draws the corners and shadow, again when the frame or the page's size changes (`page-frame.patch`, `page-frame-native.patch`) | `PageFrame` |
| A little window at 90% of the window it opens over | ❌ On Android the little window is a Custom Tab, which takes the whole screen on a phone; Android has no free-floating windows to size | — | — |
| The window moves and resizes from an open Peek's backdrop; a hidden sidebar slides in above the Peek | ❌ The Peek sheet covers part of the screen, not a window the user moves or resizes, and the screen keeps working beside it; the sheet covers the window's edge the hidden sidebar slides in from | — | — |
| Print in Peek (⌘P prints the Peek's page) | ❌ The Peek sheet has no menu, and Android prints from a tab's Share menu: open the Peek as a tab (no reload), then print | — | — |
| Peek's Reload button; a reload that would send a form again asks first | A Reload button in the Peek sheet's header, before open-in-tab, with the same question as in a tab | Chromium's sheet header and its words (`accessibility_btn_refresh`, `http_post_warning`) | `peek-reload-layout.patch` adds the button, hidden, to the header the payments sheets share; `peek-reload.patch` shows it for a link's Peek and asks the question, which Chromium's sheet doesn't, among the Peek's own dialogs (`PeekReload`) |
| A Peek's page shows its dialogs (alert, confirm, prompt), and asks before a page with unsaved changes is left or the Peek closes | The same over the Peek sheet for alert, confirm, prompt, and for leaving the page by a link or Reload. ❌ Closing the Peek (Close, Back, a drag down, a tap beside it) doesn't ask: closing a tab that isn't pinned doesn't on Android either | Chromium's app-modal dialogs (`AppModalDialogManager`), as on the desktop: from its second dialog on, a page can be stopped from showing more | Chromium's sheets give a page no dialog manager, and an open sheet holds back the activity's dialogs: `peek-dialogs-native.patch` gives a link's Peek the manager, `peek-dialogs.patch` a dialog queue of its own. While the sheet is out of sight (the address bar has the focus) its page is hidden and shows none (`PeekPage`). The payments and About this site sheets show none, as in Chromium |
| Find in Peek (⌘F) | ❌ Chromium's find bar on Android belongs to the toolbar and searches the tab shown, and a Peek's page is in no tab: open the Peek as a tab (no reload), then find | — | — |
| Little windows marked in the Window menu | ❌ Android has no Window menu; a little window is a Custom Tab, which Recents already shows as its own task | — | — |
| A little window's address opens the command bar to edit it | ❌ The little window is a Custom Tab, whose address isn't editable (a tap shows the site's info) and Android has no command bar; Open in ‹space› makes it a tab, whose address is | — | — |
| Little window | A web link from another app opens in a Custom Tab of its own (the browser's own links and pages still open as tabs); its toolbar, the one row above the page as on macOS, has the address, Copy URL and "Open in ‹space›", with the space's icon, which moves the page to the browser's window on the space it shows, without reloading, whichever browser is the device's default. The page is in the default profile, as a Custom Tab's is, so the space is one of that profile's, the one its window shows, and the page moves into that profile's window (a link that starts the app opens its little window before the browser has started, and the button then says "Open in Little Browser") | Chromium's Custom Tabs (`CustomTabActivity`), whose "Open in browser" already moves the tab without reloading (tab reparenting) | `LittleWindow` (which links, the two buttons); `little-window.patch` marks the link in Chromium's launcher and adds the buttons to the toolbar |
| First run: search engine | As on desktop: lb-core's engines in its order, asked once per profile the first time one of its windows opens (a new profile's too, but not one sync made from another device's while *Settings* syncs: its engine comes with it), before the password-manager question; a second window of the profile waits for the first. A full screen with no "Not now": Chromium's own default engine stands in until a choice, so the profile counts as asked only once an engine is picked, and a window that opens before then asks again | lb-core `search_choice.rs`; setting the engine with the desktop dialog's code (`lb/browser/search/search_engine_choice`), through `SearchEngines`; the shared `lb.search_choice_shown` pref | `SearchEngineScreen` |
| First run: password manager | Offers 1Password, Bitwarden, Proton Pass as the autofill service, once the window has focus after Chromium's first-run screens and the search engine question: opens the app's Play Store page if missing, then, back with it installed, Android's autofill picker; Chromium's "Autofill using another service" is set, and it is set too when one of them is already installed. The choice applies at once, as a change to the setting in Settings does, with no restart: the profile uses Android's autofill service from when the service can be used until the setting is turned off, and the shown tab, if its autofill side is the other kind, makes its page again from its own history (a hidden tab when it is shown, as when the user comes back from the autofill picker). A pick whose Play Store visit the window doesn't outlive is finished when a window next opens: the autofill picker if the app is installed by then, otherwise the question again | lb-core password-manager list (Android package per manager) and rule, through `PasswordManagers`; the shared `lb.password_manager_choice_shown` pref | `PasswordManagerScreen`; `password-manager-queries.patch` lets it see whether they are installed; `platform-autofill-live-native.patch` and `platform-autofill-live.patch` apply the choice without a restart |
| Ad blocker, element hiding, per-site Ads switch | Same engine; filter lists' `!#if` conditions read as for mobile (`env_mobile`); the switch in page info → Cookies and site data, under third-party cookies, and in Site settings → Ads, on every page with an Ads setting (web pages). As with Android's cookie switch, a change applies when page info closes, in one reload with the cookie switch's | Shared C++ (`adblock/`, renderer agent, Mojo host) and engine patches; `SiteAds` over the shared `ad_blocker.h` and `site_ads.h` | `SiteAdsSwitch` (what the switch shows and does, Robolectric-tested); Java patches adding it to page info and showing every site's Ads setting, without Chrome's intrusive-ads banner; the settings wording (`android/patches/ads-*.patch`) |
| Tracking-parameter stripping | Same | Shared engine patch and C++ | — |
| Streaming media: H.264/AAC, HEVC, HLS, and DRM (Netflix, Spotify, …) | ffmpeg's H.264 and AAC decoders, which Chromium builds in with its Chrome branding, for AAC and small H.264 (design.md §12, Codecs); Android's own decoders (MediaCodec) for larger and encrypted H.264 and for HEVC, and its Widevine (MediaDrm): no CDM to download, and no signature to add | Chromium's media stack and its MediaDrm path | `proprietary_codecs` in `android/args/android.gn` |
| Safe Browsing (standard) | As on desktop: pages are checked against the local hash-prefix database, downloaded from Google's Safe Browsing API with the release's key, in place of Chromium's checks through Google Play services, which this build has no bridge to. Android downloads the page lists only (phishing, malware, unwanted software), not the desktop's download and extension lists (`lb::DownloadsSafeBrowsingList`). The engine is standard-only on every platform (`chromium/patches/safe-browsing-standard-only.patch`), and the settings offer only that: no Enhanced protection option in Settings or Privacy Guide, and no extended-reporting switch. Warning pages offer neither | The shared engine patches (`safe-browsing-standard-only.patch`, `api-key-safe-browsing-only.patch`, `safe-browsing-public-lists.patch`, with `//lb:safe_browsing_rules`) and the desktop's `SBLocalDatabaseManager` | `safe-browsing-local-database.patch` (native: the database); `safe-browsing-standard-only-settings.patch` (Java) |
| Settings without Google services or a password manager: "Profile" (no sign-in, sync, Google services or Google Account rows) and "Autofill" (no Password Manager card or related Google services); search suggestions' switch on the Search engine page. Chromium's password manager nowhere else either: the ⋮ menu's Autofill submenu, chrome://password-manager, Delete browsing data, Safety Hub, a password field's context menu and the address bar's "Manage passwords" action | As on desktop: Settings has no "You and Google" section (no sign-in or Google services row; Profiles and Spaces lead the basics), and "Autofill" has no sign-in promo or Password Manager card (passwords are a password manager's, through Android's autofill, which "Autofill services" there picks); Delete browsing data has no "Saved passwords"; the tablet's ⋮ menu has Autofill ▸ (Payment methods, Addresses and more) in place of Passwords and autofill ▸, and the address bar no "Manage passwords" action, as on desktop. Search suggestions' switch, "Improve search suggestions", heads the Search engine page. The Google services page, which Privacy and security links to, has Touch to Search; Google's own switches there show only while they are on | The address bar's actions (`chromium/patches/no-password-manager.patch`) | `NoGoogleSettings` (the rows that go), `SearchSuggestions` (the switch); `settings-no-google.patch` on `MainSettings`, `GoogleServicesSettings`, `AutofillAndPasswordsFragment`, `ClearBrowsingDataFragment` and `SearchEngineSettings`; `PhoneMenu.forTablet` (Autofill ▸) |
| Privacy defaults (pref defaults) | Same values | `chromium/lb/browser/prefs/pref_defaults.*`, set on every platform after Chromium registers its prefs | `privacy-default-prefs.patch`: what those defaults can't set, Google sign-in (registered later, by a keyed service) and Touch to Search (Android only) |
| No reopening closed tabs | Recent tabs has no Recently closed list (without sync it lists nothing, and the page is empty), closing has no Undo bar (closing is committed at once), and Ctrl+Shift+T does nothing | — | `no-reopen-closed.patch` |
| Sync (design.md §8) | Settings → Sync, last among the basics (`sync-settings.patch`), on phones and tablets: turning sync on and off, the devices, renaming one (its row) and removing one, and Add a device: a dialog that shows at once, with "Making a code to type…" until its 8 digits come, then the digits to type on the other device, with a copy button, as on macOS. Joining: *Join with another device* takes the 8 digits another device shows; "Joining…" until the other device says yes. A phone with data of its own first asks whether to keep it and add it to the group or replace it with the group's, as on macOS. With sync on, a code is refused without that question: it says this device already syncs, and *Join another group* leaves the group first, then the page says to type the other group's code. The page is in three parts, as macOS's tabs are: sync itself on the page (how it syncs, the recovery phrase, Turn off, Join another group), and rows for *Devices* and *What syncs* that open a page each (`SyncSettings` again, with `EXTRA_SECTION`). The status card at the top of the page, as on macOS: up to date with when this device last synced, what's wrong, or *Syncing…* with a bar and what the check is doing ("Getting changes from your other devices · 12 of 40"), updated at each step of a check (`Sync.addProgressObserver`) in the card's views as drawn, so the first sync after joining shows its progress; the ways out under a *This device* heading, with icons. A switch for each kind of data (Bookmarks; Spaces and pinned tabs; Open tabs and groups; Settings; Addresses; History), as on macOS. The recovery phrase, as on macOS: offered on the page after Turn on sync, with nothing to decline, the phrase's rows to make ("Making a recovery phrase…" while it is made), replace or remove it, and *Use a recovery phrase* with sync off to restore the group from its words; a phrase made while the page wasn't showing shows when it opens again, unless it has ended since. Why adding, joining or restoring didn't work stays on the page until answered, and leaving the page clears it. A phone that was removed, one whose group is gone, and one back after over a year do as on macOS (ux.md §15). Profiles, bookmarks (the mobile bookmarks as the top level), spaces and their pinned tabs, pinned groups, today tabs and today groups, the archive, each profile's search engine and ads settings, auto-archive's setting, and with their switches on addresses and the last 30 days of history sync, as on macOS: a profile from another device is made as New profile makes one, one deleted there goes as Settings › Profiles deletes one, except the first profile (Chromium on Android loads it at every start), which this device keeps under an id derived from the old one, as design.md §8.3 says (Profiles); a tab keeps its sync id as it is pinned or unpinned, and a tab that lost it takes its record back by its address (design.md §8.3, Tabs); a space that meets the group's under its id shows under the new id (`LbPhoneShell.followSpace`); a space sync brings, renames or reorders shows at once on the space button, the tablet sidebar and home's pages (`SpaceStore.addObserver`, on Local State's spaces); the shown space takes synced pinned tabs and today tabs at once, in their order and groups (`LbPhoneShell.showSyncedPinnedTabs`, `showSyncedTodayTabs`), another space has them when shown, a window Android restores takes what sync changed while it was gone, knowing its tabs by the ids it last saved them under (Local State `lb.window_tabs`), and a restored today group keeps its id (`SpaceTabs.groupToken`). ❌ the extensions list: Android has no extensions. | All of lb-core's sync, the status card's rule (`sync/status.rs`) included, joining, the typed code and restoring from the recovery phrase included (`sync/join.rs`, `sync/typed.rs`, `sync/pairing.rs`, `sync/restore.rs`); the shared `//lb:browser` sync service, its files and checks, joining, and profiles, bookmarks, spaces, pinned tabs, today tabs and groups, the archive, settings, addresses and history mirrored (`chromium/lb/browser/sync`), started by `chromium/patches/sync-start.patch` | `SyncSettings` over `Sync` (JNI to the shared service); `Sync.PinnedTabsShell`, the shell's side of pinned tab sync, with `SpaceTabs`' rules; `Sync.ProfilesShell`, the shell's side of profile sync (`LbPhoneShell.PROFILES_SHELL`) |
| Import from other browsers | A bookmarks HTML file (home's page panel → Import bookmarks…; tablets: the ⋮ menu), picked with Android's file picker: its bookmarks merge into the window's profile as every import's do, and its keyword searches (those with a keyword) become search engines in Settings → Search engine, though typing a keyword in the address bar isn't available on Android, where Chromium's keyword search is still off; later, sync from a desktop | lb-core's bookmarks-HTML reader (`bookmarks_html.rs`, iOS reads it too) and bookmark merge; the shared `bookmark_merge.*` in `//lb:browser`, which the desktop's importers use too | `ImportBookmarks` (the picker, the summary) over `BookmarksFile` |
| Extensions (Chrome Web Store) | ❌ None on phones or tablets (design.md §3): Chromium's Android app is built without the extensions platform (`enable_extensions` is off on Android; only Chromium's separate desktop-Android target has a start of it) | — | — |
| Release version (157.0.8103.78-3) on About and `chrome://version` | Same: Settings → About and `chrome://version`, from the build's `LB_RELEASE` (CI: a release tag) | `lb::ReleaseVersion()` in `//lb:engine` | `android/patches/release-version.patch` (native: About's version and `chrome://version`) |
| Updater (Sparkle) | Google Play's updates; the APK from our website updates from our F-Droid repository, through F-Droid or another client, as all three carry our one signing key (design.md §13) | — | — |
| Check for Updates in the app menu and on the About page | ❌ The app store checks for updates and has its own Update button; an Android app has no app menu | — | — |
| Quit warning, data folder, keychain name, Dock and menu items | ❌ macOS app concepts: an Android app isn't quit, its data folder is the app's own, passwords go to the autofill service, and it has no Dock or menu bar | — | — |
| Spaces menu: the menu bar's, and the ⋮ menu's Spaces submenu (every space, New Space…, Manage Spaces…) | Tablets: the ⋮ menu's Spaces ▸, every space, New space… and Archived tabs (no Manage Spaces…: Settings › Spaces is in Settings). ❌ Phones: the space button is one tap away and opens the spaces sheet, which lists the spaces, switches to one, adds one and reaches Settings › Spaces: a submenu in the page panel would only repeat it | The shared space store | `PhoneMenu.forTablet`, `LbPhoneShell.onMenuItem`; shell-menu.patch |
| Device unlock before a recovery phrase, adding a device, or joining or restoring a group, and the notice on the other devices of either (ux.md, "Device unlock"; design.md §7.14, §8.7) | The same, with Android's prompt: fingerprint, face or the phone's PIN, pattern or password. The notices are dialogs over the browser's window. The phrase's words are in no screenshot. ❌ the unlock on Android 10 (design.md §7.14): the phrase is made, the device added and the group joined without it | lb-core's sync engine (which phrase and devices the user knows of, who made or added them); the shared `DeviceUnlock` over Chromium's `DeviceAuthenticator` | `SyncSettings`' rows, *Join*, *Restore*, and *Add* in Add a device's dialog ask first; the notices are the shell's dialogs (`SyncNotices`) |
| Lock Little Browser (Settings › Privacy and security): asks for the unlock when the browser starts and after a time away; asked on first run (ux.md, "Device unlock") | The same, with *Right away* among the choices and without *Only when it starts*, since Android ends an app in the background when it likes. Away is from when no screen of the app is showing. It covers every activity: the browser's windows, Custom Tabs, Settings, history, bookmarks, downloads and the search widget's. While the lock is on, Recents shows no picture of the app and doesn't name a Custom Tab's page, the bookmarks widget lists nothing, and on Android 11 and 12 screenshots don't work; while it is locked, the assistant and Handoff get no page, media controls name none (nor what is paused, once the app is off the screen), a Custom Tab made small names no page, and links, downloads and notifications tapped wait. One unlock is for incognito's own lock too, once. ❌ on Android 10, as above | lb-core's `browser_lock.rs` (the choices, when it is locked) and `setting_question.rs`; the shared `DeviceUnlock` and Local State prefs | `LockCover` (one listener for every activity) and `LockCoverView` over `BrowserLock` (JNI); `BrowserLockPreference`, a row over Chromium's own incognito lock that opens the choices; `SecureWindow`, which keeps who wants a window out of pictures, Chromium or the lock; `BrowserLockScreen`, a `QuestionScreen` as auto-archive's and auto-PiP's are, on first run; browser-lock.patch (what waits), browser-lock-hides.patch (what is outside the app), browser-lock-setting.patch, browser-lock-incognito.patch, secure-window.patch |
| Incognito | Chromium's incognito tabs, shown on home's mask page, on phones and tablets alike: never a window of its own (`no-new-windows.patch` keeps Chromium's incognito-as-a-window off). Opening the page selects Chromium's incognito tab model, so the bar (tab count, address, space button) is theirs; the address over it searches for a new incognito tab (`Home.typingIsForNewTab`), as the phone bar's ＋ over an incognito page does, and leaving it with none open goes back to the space's tabs (`Home.leavesIncognito`). While incognito tabs are open, Chromium's notification in the notification shade asks to close them all, on a tap or a swipe (as Firefox's does; `incognito-notification-swipe.patch`), in the website's languages (`IncognitoNotice`, `lb_close_incognito_*`), elsewhere with Chromium's words and on a tap only; the first incognito tab asks for notification permission if the app hasn't it, and the notification shows when the app is back with it allowed (`contextual-notification-permission.patch`) | Chromium | Dark tint, "Close all" |
| — (macOS asks nothing for the downloads button's progress) | Notification permission, which Android 13 and later wants for a download's progress, the incognito notification and sites' notifications: asked when the first of them needs it, one question at a time in whichever window, and by Android itself right after you allow a site to send notifications (ux.md §10, "Notification permission") | Chromium's `NotificationPermissionController`; for sites, its `AndroidPermissionRequester` | `contextual-notification-permission.patch` |
| ❌ Web push, a site's messages with no tab of it open: it would keep a connection to Google open (design.md §5) | For sites allowed to send notifications, through Google Play services (a phone without them gets none), and only in the profile the app starts with ("Profiles per space", above): a site in another is told there is no push service | Chromium's push messaging | `web-push-address.patch`: sites get the push service's public address; `push-first-profile-only.patch` |
| Auto-PiP for any playing video (ux.md §6): switching tab or space, or the window being covered or minimised, pops out the video playing with sound | Switching tab or space in the app pops the video playing with sound into Chromium's video-only PiP window (`AutoPictureInPictureAndroid`, on), on any site; leaving the app (Home, or switching app) shrinks the whole app into the PiP window instead, as Chromium does for a fullscreen video, since Android lets no app open a window once the user has left it; never in incognito; a site blocked in its site settings never pops out; the same first-run question, on its own screen | Chromium's auto-PiP and its content setting; the shared `//lb:engine` and `//lb:media_rules` rules (design.md §7.10); lb-core's `setting_question` | `AutoPipScreen` over `AutoPip` (JNI); Chromium's `FullscreenVideoPictureInPictureController` asks `AutoPip.canPopOutOnLeave` on leaving the app |
| Branding | App name, and Chromium's strings, which also say "Chrome"; the app icon and the logos in the app | `chromium/branding/BRANDING` and `chromium/scripts/rebrand_strings.py`; `branding/exports/android/` | `fetch.sh` renames "Chrome" too; `app-name.patch`; the icon and logos: `brand_assets.sh`, `app-icon.patch`, `logo-dark.patch` |

### Multi-profile

Chromium's C++ `ProfileManager` already handles many profiles, and names them in its
`ProfileAttributesStorage` on Android as on the desktop; Chromium on Android starts one regular
profile, and much of its Java asks for "the last used regular profile". We build on both:

- **A profile has its own window.** As on desktop, where a window belongs to one profile, each
  profile's tabs live in their own `ChromeTabbedActivity` instance. The browser names
  the profile's directory in the intent it opens a new window with (`Profiles.WINDOW_EXTRA`);
  another app's intent can't. A window opened any other way mostly starts as a Chromium window
  there was before, with its tabs (the app's icon: the one used last; Recents: its own), and is of
  the profile that had that window, whatever its intent names (`Profiles.startingProfile`): each
  window's profile is stored when it starts (`ProfileWindows`). A new window that no profile is
  named for is the default's. Its profile provider loads and gives that profile
  (`profile-windows.patch`), so its tab model, incognito and pages belong to it. A window opened by
  Chromium from a profile's window is of that profile (a link dragged out of it), though none of New
  window, Open in new window or Move to other window is offered (`no-new-windows.patch`); other
  screens (Settings, history, downloads, Custom Tabs) follow the last used profile.
  A window opened when every space of its profile shows in another window (Android's taskbar
  offers New window) makes no space: the pages it opened with open, shown, in a window of the
  profile, which comes to the front, and it closes.
- **The window in front is the last used profile.** When a window gains focus it records its
  profile, once loaded, as Local State's `profile.last_used`, as the desktop does for the browser window in
  front, so what Chromium's Java and C++ ask of "the last used profile" (settings, downloads,
  history, bookmarks, the new tab page) follows the window the user is in, without changing
  each caller.
- **Switching to a space in another profile** brings that profile's open window to the front on
  the space, or opens one through Chromium's multi-window launch, as desktop brings up the other
  profile's window. A window shows only its own profile's spaces; its sidebar and the spaces
  sheet list them all, so a new space in another profile shows there at once. A
  profile's window that is on its way isn't opened a second time (a double tap;
  `ProfileWindows.stillOpening`).
- **New profile** (from the new-space dialog, or a space's options → Profile → New profile…) is
  created through the C++ `ProfileManager` in its own "Profile <n>" folder and named in its
  attributes storage, and its window opens once it is made; the default profile stays Chromium's,
  called Personal. Moving a space to
  another profile (space options → Profile) shows it in that profile's window, and the window
  that showed it shows another of its own spaces.
- Incognito stays one off-the-record profile per regular profile, as on desktop.
- **A closed window comes back.** Each profile remembers its Chromium window
  (`ProfileWindows`), and opening the profile again reopens that window, so Chromium restores
  its tabs; a window that has none of its space's tabs (a new one, one whose state is gone, or an
  older one, of which the space's last save knows no tab by Chromium's id) opens the space's saved
  tabs instead of saving over them or adding its own. That save goes to the disk at once when a
  window opens a space's saved tabs, so that a crash doesn't make them an older window's.
- **A deleted profile's windows go for good.** Chromium forgets them and their tabs, those that
  were closed too, so the app's icon never opens one of them in another profile. It takes a window
  to do so: with none open, it happens when one next opens, and one of them opening itself becomes
  the default profile's, without its tabs. A window gets only its own profile's tabs in any case:
  the list Chromium would restore them from is deleted before it is read if the window is a new one
  (its id may have been another's) or was another profile's (`ProfileWindows.forgetTabs`).
- **Without several windows, one profile.** Where Android gives a browser one window (before
  Android 12), it is the default profile's, and it keeps its tabs when the phone is upgraded to one
  that gives several.
- **A window made again keeps its space, tabs and profile.** When light or dark mode, the text or
  display size, or bold text changes, or the screen goes between a phone's and a tablet's width,
  Chromium makes every open window again and gives each its own tabs back, alive. The old window
  leaves its space and what the shell keeps of its tabs (names, sync ids, last use, whether they
  sleep) for the one made in its place (`RemadeWindows`), so they are the space's tabs and not
  pages beside them; a sleeping one isn't loaded (`asleep-tabs-stay.patch`), and the tab shown
  stays the shown one while incognito tabs are on screen (`shown-tab-stays.patch`). The windows
  behind come back with the one in front, one after the other: until the last is back, no window
  that starts takes the space of one still to come, and none archives its tabs.
- **One entry in Recents.** The window in front is listed; the other profiles' windows are
  hidden there, and come back through the spaces.

## Testing

The same rule as desktop (AGENTS.md): every behaviour comes with tests that fail if it breaks.

- **Rules**: lb-core's `cargo test` and coverage gate; moving a rule there brings its tests.
- **Shared C++**: `lb_unittests` and `lb_core_unittests` run in the desktop builds and test
  `:engine` and `:prefs` too. `lb_unittests` is desktop-only for now (it also tests `:model`); it
  comes to the Android build, run on an emulator, once the CI runner has one.
- **Java**: logic in the Android shell (what a hold-menu item does, which tab the bar's swipe goes
  to) sits in plain Java classes over small state objects, the Java twin of `//lb:model`, tested
  with Robolectric JUnit on the build host (`lb_junit_tests`, Chromium's `robolectric_binary`,
  which `android/scripts/build.sh` builds and runs); no emulator needed. `check_lb_tests.py`
  requires a `<Name>Test.java` for every class in `chromium/lb/android/java/src`, listed in
  `lb_junit_tests`. A bridge class's test replaces its native methods with a fake
  (`<Name>Jni.setInstanceForTesting`) and checks what crosses the bridge; the rules behind it are
  tested in lb-core or `lb_unittests`.
- **UI**: Android has no demo modes yet: `--lb-sidebar-demo` is read only by the desktop's
  views code, so behaviour only a window shows is checked by hand on a phone emulator
  (`adb exec-out screencap -p` captures it). Instrumentation tests on an emulator follow when CI
  has one.
- **Media**: `chromium/scripts/media_check.py android` opens the media check's page in the app
  on a device or emulator and reads its outcome over the app's DevTools socket, through adb: the
  codecs, Media Source Extensions, ClearKey and Widevine, picture-in-picture and fullscreen
  ([media-check.md](media-check.md)). It is run on the release's APK before it is published.

## Order of work

Each step ends with its tests and docs, and is usable on a device.

1. **Shared tree.** In place: `chromium/` holds our C++ tree, the shared engine patches, the
   version pins and the shared scripts; the Android build links the tree, applies the shared
   series and builds `//lb`'s targets for every platform.
2. **Engine parity.** In place: the ad blocker with element hiding and the per-site Ads switch,
   filter lists read as for mobile, tracking parameters, shared pref defaults; lb-core reached from
   Java; the shared tab and password-manager rules in lb-core; Safe Browsing in standard
   protection only, on the desktop's local database.
3. **Spaces and the phone shell.** In place: spaces and saved tabs per space with their tint, the
   bar at the bottom with the space button and the domain only, the search screen growing upward
   with recent and matching tabs first, home with pinned rows, cards with page
   previews and group sections, pinned close, tab names and links, groups and pinned groups, the
   spaces sheet and the new-space dialog. Home's page panel's
   Archived tabs and Archive Now, with auto-archive. The cards' previews are ours (`TabPreviews`):
   Chromium's captures of the shown tab, saved under the tab's sync id, since Chromium's tab ids
   change with every space switch; Chromium's own thumbnail cache writes none to disk
   (`no-thumbnails-on-disk.patch`), and deleting browsing data, a site's data or pages from
   history deletes them (`tab-previews-cleared.patch`).
4. **Peek, little window, first run.** In place: the Peek sheet opening as a tab without
   reloading, the little window for links from other apps with its two toolbar actions, the
   search engine and password-manager questions, no reopening.
5. **Multi-profile.** In place: a profile per space, a window per profile, new profiles, moving
   a space to another profile, reopening a profile's window with its tabs, one Recents entry
   (Multi-profile above).
6. **Tablets.** In place: the desktop's sidebar layout on Chromium's vertical tabs, on by
   default (vertical-tabs-on.patch, vertical-tabs-sidebar.patch): the title and address rows
   (`SidebarRows`), with Chromium's toolbar folded away but to type (sidebar-toolbar.patch), the
   shown space (tap: the spaces sheet), "Pinned" and "Tabs", and every space and ＋ in the footer
   (`SidebarSpaces`); the page framed on the space's colour (`PageFrame`); the hidden sidebar
   sliding in over the page from the window's edge (`SidebarEdge`); spaces working as on phones.
7. **Import.** In place: a bookmarks HTML file through lb-core, from home's page panel.
8. **The phone shell's second pass** (ux.md §10). In place: the bar's ＋ for a new tab, made
   only once its search picks something (`NewTabSearch`, new-tab-search.patch); home with nothing
   above the tabs, no tab marked over a page and a blank address that searches for a new tab, without the page's status
   icon (`Home.addressStatusShows`) or spoken warning (url-bar-blank-no-warning.patch), its ＋ in the
   space's colour; the Pinned and **Tabs** sections, each with its rows / cards switch; holding
   and dragging a tab on home to reorder it, pin and unpin (`AllTabsPage.drop`); the page panel
   in place of the ⋯ menu, from the bar's domain, its ⌃ or a drag of the bar up (`PagePanel`,
   page-panel.patch); incognito tabs reached from
   the spaces sheet; a tap on the bottom edge bringing the hidden bar back (bar-edge.patch).
9. **The tablet sidebar's second pass** (ux.md §10, Tablets). In place: the ⋮ menu as macOS's,
   without the icon row (`PhoneMenu.forTablet`, shell-menu.patch); a tab's actions in its row's
   hold menu (sidebar-row-menu.patch); a new tab made only once its search picks something, with
   no tab row selected meanwhile (new-tab-menu-search.patch); the footer's spaces centred;
   the hidden sidebar's grip and first-hide notice, the width grip in the space's colour while
   dragged, the toggle's desktop icons (sidebar-toggle-icon.patch), and no sliding in from a
   resting pointer (`SidebarEdge`); the phone's link menu (link-menu-phone.patch), and the Peek
   sheet laid out as macOS's (`PageFrame.peekSpan`, peek-sheet-span.patch).
10. **Release.** In place (design.md §13, android/README.md "Release"): a release tag's
    version code and App Bundle, our app signing key (Play App Signing with our own key) and
    upload key, the internal track on the tag, the manual publish of the APK to
    downloads.littlebrowser.app and our F-Droid repository, which needs nothing of Play, and
    apart from it the manual publish to Play; the store listing in the website's languages
    (`android/listing`), with its phone and tablet screenshots. Still to come: the
    `android-x64` CI job on merge requests, where `android-arm64` already runs.

Chromium builds Android only on Linux x64, so every Android build, local or CI, runs on a
Linux host (android/README.md).
