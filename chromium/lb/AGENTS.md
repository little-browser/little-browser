# chromium/lb/ — our C++ code inside Chromium

Read `docs/desktop-ui.md` and `docs/ux.md` §2 and §4–§6 before changing the sidebar. The
file map, demo switches and snapshot flags are in `README.md` here. How a change gets into the
build is in `../../desktop/AGENTS.md`.

## How it fits together

- **`SidebarController`, one per browser window.** It owns the sidebar model and is reached with
  `SidebarController::FromBrowser()`. Views observe it through `Observer`. Chromium code calls in
  through the small hooks in `desktop/patches/lb/*-hooks.patch` (for example `lb::HandleCommand` for
  ⌘T, ⌘L and ⌘W).
- **Renderer code.** `renderer/` runs in each page's process (`//lb:renderer`), never with
  browser-side code: it talks to the browser over `common/*.mojom` (`//lb:mojom`), whose browser
  side is registered in the frame's interface binders. Element hiding is the example.
- **Where state lives:**

  | State | Where |
  |---|---|
  | Spaces (browser-wide; each belongs to a profile) | Local State `lb.spaces` |
  | Saved tabs of each space (with active tab, tab groups and split views) | Local State `lb.space_tabs`, keyed by space id; only the tabs' sync mirrors observe it, so saving doesn't redraw sidebars |
  | Spaces whose saved tabs sync changed while no window had them, and which tabs it closed, until a restored window takes that (browser-wide) | Local State `lb.synced_unshown` |
  | Android: the tabs each space's window last saved, Chromium's tab id to sync id (browser-wide) | Local State `lb.window_tabs` |
  | Android: the profile each Chromium window is of, and the window each profile had last (browser-wide; `ProfileWindows`) | the app's shared preferences `lb.window_profile.<window id>`, `lb.profile_window.<profile directory>` |
  | Whether the user cleared history that sync hasn't deleted from the group yet (per profile) | profile prefs `lb.sync_history_removed` |
  | Last active space (per profile) | profile prefs `lb.active_space` |
  | Whether the first-run search choice was offered (per profile) | profile prefs `lb.search_choice_shown` |
  | Whether the extensions installed before every icon showed have been pinned (per profile) | profile prefs `lb.extension_icons_pinned` |
  | Whether the first-run password manager choice was offered (per profile) | profile prefs `lb.password_manager_choice_shown` |
  | Whether the first-run auto-PiP question was asked (per profile, set once it is answered) | profile prefs `lb.auto_pip_asked` |
  | Whether playing videos pop out when the user switches away, and the sites where the user allowed or blocked that (per profile) | Chromium's "auto-picture-in-picture" content setting |
  | Whether the first-run import offer was made (browser-wide) | Local State `lb.import_offered` |
  | When the ad blocker's filter lists were last downloaded (browser-wide) | Local State `lb.filter_lists_updated` |
  | Auto-archive's setting and the archive (browser-wide; `browser/spaces/archive_store.*`, watched by the Archived tabs list, the archive's sync mirror and Android's `ArchiveStore` bridge) | Local State `lb.auto_archive`, `lb.archive` |
  | Whether first run asked how long unused tabs stay, set once it is answered (browser-wide) | Local State `lb.auto_archive_asked` |
  | When the browser locks behind the device's unlock (lb-core's `browser_lock.rs`; browser-wide, doesn't sync), and whether first run asked it, set once it is answered. Android keeps a copy of the first in the app's preferences, for activities that show before the native side runs | Local State `lb.browser_lock`, `lb.browser_lock_asked` |
  | Profiles deleted while loaded, wiped at the next start before anything loads them (browser-wide) | Local State `lb.deleted_profiles` |
  | Each profile's id in sync records, by profile directory (browser-wide) | Local State `lb.sync_profiles` |
  | While this device replaces its copy with the group's (it joined one, or was away for over a year), which mirrors did (lb-core's `own_copy.rs` `Replacing`, as JSON; browser-wide) | Local State `lb.sync_replacing` |
  | The kinds of data this device doesn't sync (every kind syncs until turned off), and when it last synced (browser-wide) | Local State `lb.sync_off`, `lb.sync_last_synced` |
  | The profiles sync made here from another device's, whose first-run questions sync answers (browser-wide) | Local State `lb.sync_made_profiles` |
  | Sync's state (browser-wide; no secrets) and its secrets (device key, store token, epoch keys), encrypted with Chromium's OS crypt | `<user data>/Sync/state.json`, `<user data>/Sync/secrets` |
  | The last "Later" on the update prompt (per app, next to Sparkle's own settings) | macOS user defaults `LBUpdateLaterVersion`, `LBUpdateLaterTime` |
  | The downloaded filter rules (browser-wide), before Chromium indexes them | `<user data>/Filter Lists/<version>/` |
  | Sites where ads are allowed or blocked (per profile) | Chromium's "ads" content setting |
  | A window's current space | session window extra data `lb_space` |
  | A pinned tab's pinned group (name, colour, collapsed) | session tab extra data `lb_pinned_group`, and the saved tabs' `group` record |
  | A tab's name, and a pinned tab's link, its title and whether it wakes at it (`lb::TabCustom`) | a map by the tab's `TabHandle` (`lb/browser/ui/tabs/tab_custom_data.h`); session tab extra data `lb_tab`, and the saved tabs' `name`, `pinned_url`, `pinned_title`, `wakes_at_link` and `sync_id` |

  Register a new pref every platform keeps in `browser/prefs/lb_prefs.*` (`RegisterProfilePrefs`,
  `RegisterLocalStatePrefs`), and a desktop-only one in the sidebar's `RegisterDesktopProfilePrefs`
  or `RegisterDesktopLocalStatePrefs`; `chromium/patches/sidebar-prefs.patch` calls them all.
- **Switching spaces in the same profile** detaches the current space's tabs, keeping them alive
  but frozen (tab groups and splits whole, via `DetachTabsAndCollectionsForInsertion`), and
  inserts the target space's tabs. Switching to a space in another profile swaps
  in that profile's window.
- **After every switch** the controller saves the window's space and calls
  `ResetFromCurrentBrowsers()`. Without that, the session file keeps detached tabs.

## Conventions

- `namespace lb`, the MPL header, include guards `LB_BROWSER_…_H_`, and Chromium C++ style with
  100 columns. Format with the `.clang-format` here:
  `../../desktop/build/src/third_party/llvm-build/Release+Asserts/bin/clang-format -i <files>`.
- UI strings are English literals; `lb` has no `.grd`. Keep them in one place per file so they
  are easy to move into one. Android's are resources, `android/java/res/values/strings.xml`, in
  English too, but for the incognito tabs' notification, which shows over other apps: its words
  are in the website's languages (`values-<language>/strings.xml`).
- Use `base::WeakPtr` for anything posted or delayed. Windows and controllers can disappear
  in between.
- **Dialogs.** Use `views::DialogDelegate` with `SetContentsView()`; `DialogDelegateView` is
  restricted to an allow-list of classes. A delegate passed to
  `constrained_window::CreateBrowserModalDialogViews` is **not** owned by the widget, so derive
  from `BrowserModalDialog` (`browser/ui/views/browser_modal_dialog.h`): its `Show()` opens the
  dialog over a browser window, and the dialog deletes itself once its widget is gone.
- **Make visual changes checkable without input.** Add a `--lb-sidebar-demo=<mode>` and call
  `MaybeScheduleUiSnapshot()`, so a state can be reached and captured from the command line.
  Demos run once per launch.

## Tests

`BUILD.gn` here has these targets. Every Chromium platform builds `:engine`, `:media_rules`,
`:safe_browsing_rules`, `:prefs`,
`:browser`, `:page_names`, `:renderer`, `:mojom`, `lb_core` and `core_bridge`; `:model` and
`lb_unittests` are desktop-only for now (`!is_android`). Only the macOS app uses `:cdm_helper`,
but `lb_unittests` builds and tests it on every desktop platform.

- **`//lb:engine`**, view-free engine logic every Chromium platform needs: the filter lists and
  per-site ads rule (`browser/adblock/filter_lists.*`, `site_ads.*`), merging imported bookmarks
  into the bookmark model (`browser/bookmarks/bookmark_merge.*`, which the desktop's importers and
  Android's bookmarks file import use), tracking parameters
  (`browser/privacy/tracking_params.*`), the text helpers element hiding uses (`browser/importer/import_text.*`),
  spaces and their saved tabs (`browser/spaces/space_model.*`, and `space_store.*`, which reads and
  writes them in Local State for the desktop's sidebar and Android's `SpaceStore` alike), tab names
  and pinned links (`browser/tabs/tab_names.*`), tabs' sync ids (`browser/tabs/tab_sync_ids.*`),
  the load progress line's state (`browser/tabs/load_progress.*`, which the desktop's line and
  Android's `LoadProgress` share), auto-archive's rules over saved tabs
  (`browser/spaces/archive_rules.*`), the sync service's decisions (`browser/sync/sync_rules.*`),
  what the mirrors of kinds kept by key keep around their models (`browser/sync/mirror_rules.*`),
  a device's platform as people say it and its row's line (`browser/sync/device_platform.*`),
  sync's notices of a new recovery phrase or device (`browser/sync/sync_news.*`), the device's
  unlock and the browser's lock on it (`browser/unlock/device_unlock.*`, `browser_lock.*`,
  `boot_clock.*`), auto-PiP's question and its setting (`browser/media/auto_pip.*`) and command
  matching (`browser/command_bar/command_matching.*`).
- **`//lb:media_rules`**, auto-PiP's rules over Chromium's media session and content setting
  (`browser/media/auto_pip_rules.*`): which of a page's players pops out, Ask counting as Allow,
  and which parking tab stays awake. Its own target, with no other dependency on `//lb`, because
  content's media session and Chromium's auto-PiP helpers call it (`chromium/patches/auto-pip.patch`).
- **`//lb:safe_browsing_rules`**, which threat lists Safe Browsing's local database downloads
  (`browser/privacy/safe_browsing_lists.*`). Its own target, with no other dependency on `//lb`,
  because Chromium's database manager calls it (`chromium/patches/safe-browsing-public-lists.patch`).
- **`//lb:cdm_helper`**, macOS: the executable of the helper the Widevine CDM runs in
  (`browser/media/cdm_helper.*`), the one `desktop/scripts/package-macos.sh` signs without
  library validation so that Google's module loads. Its own target, with no other dependency on
  `//lb`, because Chrome's content browser client calls it (`desktop/patches/lb/cdm-helper.patch`).
- **`//lb:prefs`**, the prefs every platform keeps and their registration
  (`browser/prefs/lb_prefs.*`), and our defaults for Chromium's profile prefs: third-party
  cookies, search suggestions, pings, autofill, password saving, payment-method queries
  (`browser/prefs/pref_defaults.*`).
- **`//lb:browser`**, browser-process code every platform runs, on Chromium's browser types: the
  ad blocker's list updates and per-site switch (`browser/adblock/ad_blocker.*`) and element
  hiding's browser side (`element_hiding_host.*`). `chrome/browser` depends on it
  (`chromium/patches/lb-browser.patch`); it depends on Chromium's small browser targets, never on
  `//chrome/browser` itself. On Android it also holds the native side of the shell's Java
  (`android/*/*_android.cc`).
- **`//lb/android`**, the Android shell's Java (`android/java/src/app/littlebrowser/lb/`): `:java`,
  the bridges to C++ and lb-core and the rules patched Chromium Java calls (`ToolbarFold`), which
  Chrome's Java includes and the Chromium Java our patches call depends on
  (`android/patches/lb-java.patch`, `ads-switch-page-info-deps.patch`,
  `sidebar-toolbar-deps.patch`);
  `:shell_java`, the phone shell (`shell/`: `LbPhoneShell` and its views, over Chromium's tab
  model; its rules in plain classes such as `SpaceTabs`, `AllTabsPage`, `HoldMenu` and
  `PinnedClose`), with its strings (`android/java/res`); its JNI headers, and
  **`lb_junit_tests`**, its Robolectric tests (`android/junit/`), run by
  `android/scripts/build.sh`. Each class reaches C++ or lb-core through `@NativeMethods`; the
  tests replace those with fakes (`<Name>Jni.setInstanceForTesting`), and every class needs a
  `<Name>Test.java`.
- **`//lb:model`**, a `source_set` for desktop logic that needs no views or browser window (the
  swipe tracker and the space keys in `browser/spaces/`, the rest of `browser/tabs/` (with the
  window buttons' title row), `browser/password/`, `browser/peek/`, `browser/little_window/`,
  `browser/lifetime/` (the quit warning and its `lb.warn_before_quitting` pref, in Local State),
  the Sync dialog's rules (`browser/sync/sync_dialog_rules.*`), the desktop's side of the browser
  lock (`browser/unlock/away_time.*`, `lock_looks.*`, `locked_commands.*`), the command bar's
  new-tab rules
  (`browser/command_bar/new_tab_rules.*`) and the rules and readers of
  `browser/importer/`), on top of `:engine` and `:prefs`. Rules every platform needs are lb-core's; the C++ files keep the
  saved forms and Chromium's types around them and call lb-core for the rules, as `:engine`'s
  filter lists do. The sidebar's views target depends on it through
  `desktop/patches/lb/sidebar-hooks.patch`.
- **`//lb:page_names`**, view-free logic that the renderer and the browser share
  (`common/page_names.*`: the names a page sends for element hiding). `:engine`, `:media_rules`,
  `:safe_browsing_rules`, `:cdm_helper`, `:prefs`, `:model` and `:page_names` are the tested targets.
- **`//lb:renderer`**, code that runs in each page's renderer process (`renderer/`), and
  **`//lb:mojom`**, the interfaces it talks to the browser over (`common/*.mojom`).
- **`lb_unittests`**, a gtest binary built from `*_unittest.cc` files next to the code they
  test.
- **`lb_core`**, lb-core (`core/lb-core`, linked at `//lb_core`) built with Chromium's Rust
  toolchain, and **`core_bridge`**, its C++ binding (`cxx` bridges in `namespace lb::core`:
  `core_bridge/lib.rs` for import, include `lb/core_bridge/lib.rs.h`; `core_bridge/rules.rs` for
  spaces, the command bar, filter lists and the search choice, include
  `lb/core_bridge/rules.rs.h`; `core_bridge/tabs.rs` for pinned close, the tab to show, tab names
  and pinned links, pinned groups, the load progress line and the password managers, include
  `lb/core_bridge/tabs.rs.h`).
  lb-core's own tests also run here as `lb_core_unittests`. A new
  `.rs` file in lb-core goes in `lb_core`'s sources.

```bash
cd desktop/build/src
ninja -C out/Dev lb_unittests lb_core_unittests && out/Dev/lb_unittests && out/Dev/lb_core_unittests
out/Dev/lb_unittests --gtest_filter='SwipeTrackerTest.*'                 # one suite or test
```

`build.sh` builds only `chrome`, so build both test binaries yourself and run them before
committing `lb/` changes.

- **Put new rules in the model.** That covers naming, ordering, choosing, parsing saved state,
  URL rules and gesture thresholds. Views and the controller call into it. If logic is stuck in a
  view, move it out when you change it, with a test.
- **Add a test with every change** to model code. A bug fix gets a test that fails without the
  fix (see `SwipeTrackerTest.OneSwitchPerGestureIncludingMomentum` and
  `PinnedCloseTest.BeforeUnloadHandlerWithoutTypingSleeps`). Every `.cc` in a tested target
  needs a `<name>_unittest.cc` in `lb_unittests`;
  `../scripts/check_lb_tests.py` checks it (and that `lb_core` lists every lb-core
  file, with no `#[should_panic]` test) on every push, and the release build runs both test binaries.
- **Keep decisions out of views and hooks.** When view code or a patched Chromium function decides
  something (close or keep, which tab to show), put the rule in a function over a plain state
  struct and test every case there: in lb-core when another platform needs it too
  (`core/lb-core/src/tabs.rs`, with `browser/tabs/pinned_close.h` converting Chromium's types),
  otherwise in the model (`browser/tabs/sidebar_width.h`). On Android the Java a hook calls is a
  plain class in `android/` with a Robolectric test (`android/java/src/app/littlebrowser/lb/adblock/
  SiteAdsSwitch.java`).
- **No unsafe buffer use.** Our C++ is checked for it on every platform (Android's build with
  Chromium's plugin, the desktop's with `unsafe_buffers_mappings.txt` in `BUILD.gn`'s
  `:unsafe_buffers` config): no pointer arithmetic or indexing into a plain C array; use
  `std::array`, `base::span` and `base::span_from_ref`.
- **Keep test-environment limits in mind.** The tests run without the browser's setup. For
  example, `chrome://` isn't registered as a standard scheme, so don't assert things that only
  hold inside the browser.
- **Register new files.** View-free logic goes in `//lb:engine` when Android needs it too, in
  `//lb:model` when only the desktop does; browser-process code every platform runs in
  `//lb:browser`; tests in `lb_unittests`. View code still goes in the `sidebar-hooks.patch`
  sources list.
- **Leave UI to snapshots.** View-level behaviour is still checked with demo switches and
  snapshots (`../../desktop/AGENTS.md`). Data-model rules every platform will need belong in
  `core/`.
