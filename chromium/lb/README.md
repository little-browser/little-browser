# chromium/lb — Little Browser's own Chromium-side code

Our features live here, not inside Chromium files. `fetch.sh` links this folder into the Chromium
tree as `src/lb`, and thin patches hook it into Chromium's build and UI: those in
`chromium/patches/` on every Chromium platform, those in `desktop/patches/lb/` on the desktop and
those in `android/patches/` on Android.

Contents (the sidebar, spaces and command bar; the design is in
[docs/desktop-ui.md](../../docs/desktop-ui.md)):

```
lb/BUILD.gn                         //lb:engine, :prefs, :browser (every Chromium platform),
                                    //lb:model (the desktop's view-free logic) + lb_unittests;
                                    lb_core (core/lb-core) + core_bridge, and lb_core_unittests
lb/core_bridge/lib.rs               lb-core's C++ binding (cxx, namespace lb::core)
lb/core_bridge/sync.rs              sync's binding: BoringSSL (bssl_crypto) behind lb-core's Crypto, a
                                    sync session's requests, records and mirrors
lb/core_bridge/core_bridge_unittest.cc  the bridge carries lb-core's values across
lb/android/                         the Android shell (docs/android-ui.md): its Java in java/src,
                                    Robolectric tests in junit/src (lb_junit_tests), and the native
                                    side of each class in */*_android.cc, built into //lb:browser
  adblock/SiteAds                   the site-info Ads switch over the shared ad blocker
  lock/BrowserLock                  the browser's lock, for its cover (LockCover) and its setting
  media/AutoPip                     auto-PiP's setting and question, and whether leaving the app
                                    takes it into picture-in-picture for the shown tab's video
  tabs/TabRules                     lb-core's pinned-close and tab-to-show rules
  tabs/PeekTabFollower              a link Peek's sheet stays with its tab (lb-core's rule); with the
                                    next two in :peek_java, which Chromium's sheet depends on
  tabs/PeekReload                   the Peek sheet's Reload, and its question before a form is sent
                                    again
  tabs/PeekPage                     a Peek's page shows only while its sheet does
lb/browser/importer/                import from other browsers (docs/desktop-ui.md "Import")
  import_choices.*                  what each source offers, labels, the summary line (unit tested)
  chromium_profile_reader.*         reads a Chrome-family profile (copies of its files) through
                                    lb-core's rules (unit tested)
  cookie_decryptor.*                opens Chrome-family cookie values: macOS's keychain key, Linux's
                                    keyring key and fixed key (unit tested)
  imported_bookmarks.*              Chromium importers' bookmarks as lb-core's list (unit tested)
  chromium_import.*                 imports a Chrome-family profile into a profile and space
  browser_import.*                  imports a Chrome-family browser's profiles or Arc's spaces:
                                    profiles, spaces, tabs, then each profile's data
  imported_tabs.*                   the saved tabs an import brings: an Arc space's (its pinned
                                    folders as pinned groups) and a Chrome-family profile's open
                                    tabs, groups collapsed (unit tested)
  other_import.*                    Firefox, Safari, bookmarks files, Safari's export, through
                                    Chromium's importers with our bookmark merge
  import_sources.*                  finds the browsers on the computer, the default one first
  import_sources_platform.*         what it asks of the platform: data folders, default browser, icons
  import_sources_mac.cc             macOS: Application Support, Launch Services
  import_sources_linux.cc           Linux: each install's folder, xdg-settings, the icon theme (unit tested)
  extension_install.*               installs the ticked extensions from the store, no prompt
  import_app_icon.mm                a browser's macOS app icon, from its bundle id
  import_app_icon_linux.cc          Linux: a browser's icon from its PNG (unit tested)
  import_keychain.mm                reads a "<browser> Safe Storage" keychain item
  import_keychain_linux.cc          Linux: reads a browser's cookie key from the keyring
  import_keyring_linux.*            Linux: the Secret Service and KWallet readers, read-only (unit tested)
  import_text.*                     makes other browsers' bytes valid UTF-8 for lb-core (unit tested)
  import_demo.*                     --lb-sidebar-demo=import-* (below)
lb/browser/lifetime/quit_warning.*  Linux: the quit warning's pref and what a quit does (unit tested)
lb/browser/prefs/lb_prefs.*         our prefs every platform keeps (spaces, first run, filter lists,
                                    sync)
lb/browser/sync/sync_service.*      browser-wide sync: the session on a background sequence, its files
                                    (secrets through OS crypt), the store's requests, the check timer;
                                    started by chromium/patches/sync-start.patch
lb/browser/sync/sync_secrets.*      the secrets' plaintext form, before OS crypt (unit tested)
lb/browser/sync/sync_data.*         the kinds of data this device syncs, and when it last synced, in
                                    Local State (unit tested)
lb/browser/sync/sync_profiles.*     each profile's id in sync records, in Local State (unit tested)
lb/browser/sync/bookmark_sync.*     each profile's bookmarks mirrored into records and back
lb/browser/sync/space_sync.*        the spaces mirrored into records and back
lb/browser/sync/pinned_records.*    a space's saved pinned and today tabs as sync records and back
                                    (unit tested)
lb/browser/sync/pinned_sync.*       each space's pinned and today tabs and groups mirrored into
                                    records and back, and the shell's side (PinnedSyncShell)
lb/browser/sync/profile_sync.*      the profiles mirrored into records and back, meeting the group's
                                    first; the shell's side (ProfileSyncShell)
lb/browser/sync/settings_sync.*     each profile's search engine, ads and auto-PiP settings, and the
                                    browser's auto-archive setting, mirrored into records and back
lb/browser/sync/synced_content_settings.*  the content settings that sync (ads, auto-PiP) and
                                    their sites, as records' values and back (unit tested)
lb/browser/sync/keyed_sync.*        a profile's items of one kind (one record each) mirrored both
                                    ways while its switch is on: the base of the three below
lb/browser/sync/address_records.*   an autofill address as a record's value and back (unit tested)
lb/browser/sync/address_sync.*      each profile's addresses, while it saves and fills them
lb/browser/sync/history_sync.*      each profile's visits of the last 30 days
lb/browser/sync/archive_sync.*      each profile's archived tabs
lb/browser/sync/extension_sync.*    each profile's Chrome Web Store extensions (desktop only)
lb/browser/sync/sent_tabs.*         Send to device: the group's other devices, sending a page, and
                                    the pages sent here for the shell (SentTabsShell)
lb/browser/sync/send_to_device.*    which pages can be sent, and its words (unit tested)
lb/browser/sync/sync_rules.*        the sync service's decisions around lb-core's: its states, requests
                                    and answers, its chain of checks and how the last one ended,
                                    joining and letting a device in (unit tested)
lb/browser/sync/sync_news.*         the notices of a recovery phrase or device made elsewhere: which
                                    is due, its words and what its buttons do (unit tested)
lb/browser/sync/mirror_rules.*      what the mirrors of kinds kept by key keep around their models,
                                    and which re-added items they revive (unit tested)
lb/browser/sync/device_platform.*   a device's platform as people say it, and its row's line,
                                    "macOS · Last synced …" (unit tested)
lb/browser/sync/sync_dialog_rules.* the Sync dialog's rule for a change of sync's state, in
                                    //lb:model (unit tested)
lb/browser/sync/sync_demo.*         --lb-sidebar-demo=sync, =sync-pins, =sync-profiles,
                                    =sync-settings, =sync-tabs, =sync-send, =sync-kinds (below)
lb/browser/ui/views/sync/sync_dialog.*  Settings → Sync (the command bar's "Sync"): turn on, the
                                    devices (rename and remove one), add a device with a code to
                                    type, join by typing the code, the recovery phrase and
                                    restoring from it, when this device last synced, a switch
                                    per kind of data, turn off;
                                    --lb-sidebar-demo=sync-dialog, =sync-pairing, =sync-join,
                                    =sync-offer, =sync-type, =sync-phrase, =sync-restore,
                                    =sync-data, =sync-turn-on, =sync-remove (below)
lb/browser/ui/views/sync/sync_notice_dialog.*  the desktop's dialog for sync's notices, and
                                    --lb-sidebar-demo=sync-notice (below)
lb/browser/unlock/device_unlock.*   the device's own unlock, and the proof of it that making a phrase,
                                    letting a device in, and joining a group take (unit tested)
lb/browser/unlock/system_unlock.*   the unlock over the platform's authenticator, and the browser's
                                    lock
lb/browser/unlock/mac_unlock.*      the Mac's authenticator, over Local Authentication
lb/browser/unlock/browser_lock.*    whether the browser is locked, its setting and its question
                                    (unit tested)
lb/browser/unlock/boot_clock.*      a clock that runs on through sleep (unit tested)
lb/browser/unlock/away_time.*       since when nobody is at the computer, in //lb:model (unit tested)
lb/browser/unlock/lock_looks.*      when the lock screen looks at the user again, and when it asks by
                                    itself, in //lb:model (unit tested)
lb/browser/unlock/locked_commands.*  the commands and keys that work while locked, in //lb:model (unit
                                    tested)
lb/browser/ui/views/lock/           the desktop's lock screen over every window, its first-run
                                    question, and --lb-sidebar-demo=lock, =lock-start (below)
lb/browser/demo/demo_unlock.*       the demos' stand-in for the system's unlock dialog
lb/browser/media/auto_pip.*         auto-PiP's first-run question and its setting, every platform (unit tested)
lb/browser/media/auto_pip_rules.*   //lb:media_rules: which player pops out, Ask counting as Allow,
                                    which parking tab stays awake (unit tested)
lb/browser/media/cdm_helper.*       //lb:cdm_helper, macOS: the helper the Widevine CDM runs in,
                                    signed without library validation (unit tested)
lb/browser/media/widevine_demo.*    --lb-sidebar-demo=widevine (below)
lb/browser/prefs/pref_defaults.*    our defaults for Chromium's profile prefs, every platform (unit tested)
lb/browser/privacy/tracking_params.*  a page navigation and its redirects lose their tracking
                                    parameters (lb-core's list), through a loader throttle
lb/browser/privacy/tracking_params_demo.*  --lb-sidebar-demo=tracking-params (below)
lb/browser/privacy/api_key_unittest.cc  the release's Google API key reaches Safe Browsing only, as
                                    api-key-safe-browsing-only.patch makes it
lb/browser/privacy/enhanced_protection_tip_unittest.cc  no warning page offers enhanced protection
                                    or extended reporting, as safe-browsing-standard-only.patch
                                    makes it
lb/browser/privacy/safe_browsing_lists.*  //lb:safe_browsing_rules: which threat lists Safe
                                    Browsing downloads, every platform (unit tested)
lb/test/data/import/home/           a made-up Application Support (Chrome, Arc, Edge, a bookmarks
                                    file)
lb/browser/spaces/space_model.*     Space type, saved form, new-space defaults, which space a window opens on
lb/browser/spaces/space_keys.*      the keys that switch spaces: macOS's, and Linux's with
                                    Shift, and the space each switches to (unit tested)
lb/browser/spaces/archive_store.*   auto-archive: the setting and the archive in Local State, which
                                    tabs go (lb-core's rules), saved-only spaces archived
                                    (unit tested)
lb/browser/spaces/archive_rules.*   auto-archive's choices on Chromium's types: whose an
                                    archived tab is (lb-core's rules), so which ones a window lists,
                                    sync takes and a deleted profile takes along; which tabs are in
                                    use (unit tested)
lb/browser/spaces/swipe_tracker.*   two-finger swipe → one space switch per gesture
lb/browser/command_bar/command_matching.*  command bar scoring and "is this an address?"
lb/browser/command_bar/command_bar_bounds.*  desktop: where the command bar goes over its window,
                                    always on the screen (unit tested)
lb/browser/command_bar/new_tab_rules.*  desktop: where a Cmd+T pick opens, and when a window opens
                                    with the command bar up (unit tested)
lb/browser/tabs/pinned_close.*      what closing a tab does: close, sleep, or sleep once its page
                                    is asked (lb-core's tabs.rs, over Chromium's types; unit tested)
lb/browser/tabs/page_input.*        what tells whether a page may hold unsaved input: its beforeunload
                                    handler and the user's typing, read from Chromium, every platform
lb/browser/tabs/sleep_queue.h       desktop: the pinned tabs on their way to sleep: which page is
                                    asked next, and which tabs sleep together (unit tested)
lb/browser/tabs/tab_to_show.*       which tab to show when the shown pinned tab goes to sleep (lb-core)
lb/browser/tabs/window_buttons_row.*  Linux: where the window buttons end in the title row, and
                                    whether they hide, as frame view properties (unit tested)
lb/browser/tabs/pinned_groups.*     pinned groups: unbroken runs, a moved tab's group, rows, the group
                                    menu (lb-core's pinned_groups.rs); drags, drops and session data
                                    (unit tested)
lb/browser/tabs/restore_order.*     the order session restore adds a window's tabs in: the selected one
                                    first (lb-core)
lb/browser/tabs/toolbar_place.*     where the toolbar goes (sidebar or Chromium's row), window buttons, popups
lb/browser/tabs/sidebar_width.*     a hidden sidebar's widths: only the edge band, slid in (full height) to
                                    the user's width, resized while slid in, its resize area; pinned
                                    tabs as a list slid in, the sections' heading heights, when a
                                    split view's tabs share a row, when a pinned split view is one
                                    outlined tile (unit tested)
lb/browser/tabs/find_bar_place.*    where the find bar may be: off the sidebar and in the Peek's card,
                                    unless the page is narrower than the bar (unit tested)
lb/browser/tabs/split_focus.*       a split view's page focused: whether its tab becomes the window's
                                    active tab, not when it is another window's (unit tested)
lb/browser/tabs/tab_mirror.*        windows sharing a space: what one window changed in its tabs, the
                                    change made to another's, the tabs to close, keep and add, which
                                    tabs stand for which after a restart, when a page comes over
                                    (unit tested)
lb/browser/tabs/tab_drop_split.*    a tab dropped onto another tab's middle: the zones of a row (split,
                                    stay, reorder; over the dragged tab's own place), which tabs can split, the hold's timer, the
                                    split's order (unit tested)
lb/browser/tabs/tab_sync_ids.*      the id sync knows a tab by, as the tab changes (pinned or
                                    unpinned: the same; reopened: a new one) (unit tested)
lb/browser/tabs/load_progress.*     the load progress line's state: grows, never shrinks during a load,
                                    fills and fades when it ends (unit tested)
lb/browser/tabs/tab_names.*         tab names and pinned links: saved form, and over lb-core's tabs.rs:
                                    cleaning, when a link is taken or dropped, its title, waking at it,
                                    "left its link", the tab menu's items (unit tested)
lb/browser/password/password_manager_choice.*  first-run password managers and when to offer them
                                    (lb-core's password_manager.rs), what follows a store install
lb/browser/search/search_engine_choice.*  the first-run search engine choice on Chromium's engines,
                                    for the desktop's dialog and Android's screen: the engines
                                    offered, whether one was chosen, setting it (unit tested)
lb/browser/peek/peek_rules.*        what opens in Peek, what links in it do, which commands act on it,
                                    what Esc closes, the card's size, growth, site label and
                                    buttons, when it offers a split view, how its backdrop moves and
                                    resizes the window, and where it leaves a slid-in sidebar above it
lb/browser/peek/peek_demo.*         --lb-sidebar-demo=peek (below; also covers the little window)
lb/browser/little_window/little_window_rules.*  a new little window's bounds, "Open in <space>",
                                    what the keys that switch spaces do in one (unit tested)
lb/browser/adblock/
  filter_lists.*                    the ad blocker's filter lists, when to update, list text → ruleset
                                    (uBlock Origin's !#if, !#include, option names and badfilter)
  site_ads.*                        per-site ads: the command bar's entry, the switch's label, what to store
  site_ads_row.*                    the Ads switch in the site-info panel's "Cookies and site data"
  ad_blocker.*                      downloads the lists and hands the rules to Chromium's filter;
                                    the per-site setting
  element_hiding_host.*             element hiding's browser side: loads the lists' hiding rules
                                    (lb-core indexes them) and answers each frame
  element_hiding_demo.*             --lb-sidebar-demo=element-hiding (below)
  ad_blocker_demo.*                 --lb-sidebar-demo=ad-blocker (below)
  ad_blocking_unittest.cc           Chromium's filter is on for every site
lb/common/element_hiding.mojom      what a frame asks the browser for element hiding
lb/common/page_names.*              the class and id names a page sends for element hiding, each
                                    once, and what the browser accepts (unit tested)
lb/renderer/element_hiding_agent.*  in each frame: inserts the hiding rules as a user stylesheet
lb/browser/demo/demo_log.*          PASS/FAIL logging and deadlines for the demo modes (unit tested)
lb/browser/demo/demo_report.*       clicks, views and first-run skipping for the demo modes
lb/browser/demo/demo_mouse.*        the left mouse button through a window's widget and root view, as a
                                    real mouse's reaches the views
lb/browser/keychain/
  keychain_key.*                    macOS: our own Safe Storage item's name, and when an existing
                                    install keeps the password from Chromium's item (unit tested)
  keychain_password_unittest.mm     Chromium's KeychainPassword as keychain-name.patch changes it
lb/browser/update/
  update_reminder.*                 when a found update is offered again after "Later"; where
                                    Sparkle's update windows go (above the front browser window,
                                    and above the next one when theirs closes)
  updater_mac.*                     macOS: loads Sparkle when the app is packaged with it, applies
                                    "Later", keeps Sparkle's windows child windows of the front
                                    browser window, lets the restart into an update skip the quit
                                    question, shows the installed release as About does;
                                    --lb-sidebar-demo=update-prompt (below)
  sparkle_api.h                     the part of Sparkle's API it calls (Sparkle isn't linked)
lb/browser/version/
  release_version.*                 the release version About, chrome://version and the update
                                    prompt show, <Chromium version>-<revision> (unit tested)
lb/browser/extensions/
  web_store_unittest.cc             store addresses, update server, install API not substituted
  update_check_unittest.cc          update checks: extensions' go out bare, others stay blocked
  extensions_demo.*                 --lb-sidebar-demo=<extension modes> (below)
  extension_icons.*                 which extensions' icons to pin, once per profile (unit tested)
lb/browser/settings/
  settings_demo.*                   --lb-sidebar-demo=settings-pages, =spaces-settings, =settings-sync and
                                    =profiles (below)
lb/browser/ui/
  lb_ui_snapshot.*                  --lb-ui-snapshot=<png>: save the window's UI and quit (dev tool)
  tabs/pinned_tab_sleep.*           closing a pinned tab puts it to sleep instead
  tabs/move_to_space_menu.*         the tab menu's Move Tab to Space ▸: the other spaces, the move
  tabs/pinned_group_tracker.*       a window's pinned groups: members, commands, session data
  tabs/tab_custom_data.*            a tab's name and pinned link, kept by the tab; the tab menu's
                                    items, the row's title, session data
  views/media/auto_pip_choice_dialog.*  auto-PiP's first-run question
  views/media/parked_pip.*             a parked tab whose video popped out stays awake, with a
                                       stand-in delegate for picture-in-picture
  views/media/auto_pip_demo.*          --lb-sidebar-demo=auto-pip (below)
  views/sidebar/sidebar_controller.*   spaces (Local State), space switching, saved tabs
  views/sidebar/sidebar_header_view.*  the space name; --lb-sidebar-demo=sidebar-header (below)
  views/sidebar/sidebar_toolbar.*      the window's toolbar moved into the sidebar, its address row and
                                       click, the window buttons and popups of a hidden sidebar
  views/sidebar/sidebar_footer_view.*  space switcher (switch; right-click rename/icon/colour/delete;
                                       drag to reorder) and the "+" menu; --lb-sidebar-demo=space-order (below)
  views/sidebar/spaces_menu_model.*    the Spaces menu (the ⋮ menu's submenu; its entries are
                                       lb/browser/spaces/spaces_menu.*, unit tested)
  webui/spaces_settings_handler.*      Settings › Spaces and the profiles on Settings › Profiles: the
                                       spaces and profiles for the pages, their edits, deleting a
                                       profile with its spaces
  views/sidebar/spaces_menu_mac.*      macOS: the menu bar's Spaces menu; --lb-sidebar-demo=spaces-menu (below)
  views/sidebar/section_heading_view.* the "Pinned" and "Tabs" headings above the pinned and today's tabs
  views/sidebar/pinned_group_layout.*  pinned groups' header rows, indents and colour lines
  views/sidebar/pinned_groups_demo.*   --lb-sidebar-demo=pinned-groups(-restart, -drops) (below)
  views/sidebar/tab_search_demo.*      --lb-sidebar-demo=tab-search (below)
  views/archive/archived_tabs_dialog.* the Archived tabs list, the first-run auto-archive question;
                                       --lb-sidebar-demo=archive (below)
  views/sidebar/sidebar_shared_space.cc  windows sharing a space: their tabs kept alike, a page moving
                                       to the window that shows it (SidebarController)
  views/sidebar/sidebar_edits_demo.*   --lb-sidebar-demo=hidden-sidebar, =tab-names, =load-progress, =sidebar-toolbar, =pinned-fresh, =pinned-asks, =tab-drop-split, =tab-drop-split-mouse, =move-to-space, =shared-space(-quit, -restart), =sidebar-scroll, =sidebar-sections, =incognito-window
                                       and =other-apps (below)
  views/sidebar/new_space_dialog.*     new space: name, profile, colour, icon
  views/command_bar/command_bar.*      the command bar (Cmd+T / Cmd+L / Cmd+Option+N)
  views/importer/import_dialog.*       the import dialog, also opened by itself on first run
  views/peek/peek.*                    Peek: the card over the dimmed window, its page, the buttons beside it
  views/little_window/little_window.*  the little window: opening one, its toolbar buttons, moving
                                       its page into a tab
  views/little_window/little_window_menu.*  the File menu's New little window (macOS);
                                       --lb-sidebar-demo=little-window-menu and
                                       =space-keys (below; Linux:
                                       _linux.cc, the ⋮ menu's item)
  lb_command_ids.h                     our command ids (Cmd+Option+N, Linux's Ctrl+Alt+N, the link
                                       menu's little window)
  views/search/search_choice_dialog.*  first-run search engine choice
  views/password/password_manager_choice_dialog.*  first-run password manager choice
  views/profiles/space_avatar.*        the profile button's and profile menu's avatar: the space's emoji
  views/profiles/space_avatar_demo.*   --lb-sidebar-demo=space-avatar (below)
  views/browser_modal_dialog.*      base for our browser-modal dialogs (deletes itself when closed)
  views/frame/contents_card.h       the page as an inset rounded card next to the sidebar
  views/frame/load_progress_line.*  the load progress line along the top of the page card
  views/sidebar/sidebar_edge_watcher*  pointer moves outside the window, so a hidden sidebar
                                     slides in from just left of it (macOS; Linux under X11)
  views/sidebar/sidebar_toolbar_{mac.mm,linux.cc}  the window buttons: macOS's, and Linux's
                                     in the title row
```

Hooked into Chromium on every platform by `chromium/patches/lb-browser.patch` (chrome/browser
builds `//lb:browser`), `sidebar-prefs.patch` (our prefs), `ad-blocking.patch`,
`ad-blocking-settings.patch` and `ad-blocking-page-info.patch` (the ad blocker),
`tracking-params.patch` (tracking parameters) and `element-hiding.patch` (element hiding's agent
in each frame and its browser side). On the desktop also by
`desktop/patches/lb/sidebar-hooks.patch`, `section-headings.patch`, `pinned-list.patch`,
`pinned-tab-sleep.patch`, `tab-click-hook.patch`, `command-hooks.patch`, `session-spaces.patch`,
`restore-selected-first.patch`, `tab-names.patch`, `tab-names-ui.patch`, `hidden-sidebar-ui.patch`,
`load-progress-ui.patch` (the load progress line), `tab-metrics-detached-guard.patch`, `contents-card.patch`, `ad-blocking-page-info-ui.patch` (the
ad blocker's site-info row), `pinned-groups.patch` (pinned groups), `peek-hooks.patch`, `peek-find.patch`,
`peek-find-ui.patch` and `find-bar-position.patch` (Peek and its find bar),
`little-window-toolbar.patch`, `little-window-shortcut.patch`, `little-window-link-menu.patch`,
`little-window-menu.patch`, `little-window-other-apps.patch` and `little-window-other-apps-mac.patch`
(the little window) and `space-avatar.patch` (the space's emoji as the
avatar); vertical tabs are the default via `desktop/patches/lb/vertical-tabs-default.patch`.

Unit tests (`*_unittest.cc` next to the code):

```bash
cd desktop/build/src && ninja -C out/Dev lb_unittests && out/Dev/lb_unittests
```

Try it:

```bash
desktop/scripts/build.sh --dev && desktop/scripts/run.sh --dev --fresh
```

A second space, switched to automatically: add `--lb-sidebar-demo`
(`=command-bar` also opens the command bar through the Cmd+T path, `=collapsed` collapses the
strip, `=new-space` opens the new-space dialog, `=new-profile` creates a space in a new profile,
`=search-again` opens the search choice, closes it and opens it again,
`=inactive-space-load` opens a page, switches spaces so its tab is parked, and loads another page
in it (Chromium's tab helpers must cope with a tab outside every window),
`=restore-after-crash` does what the crash bubble's Restore button does, `=tab-group` groups a
tab in Work, leaves the space and comes back, `=group-colour` groups a tab without choosing a
colour (it takes the space's), `=group-close` then closes that group and logs the saved groups
before and after (none may be left), `=split` does the same as `=tab-group` with a split view,
`=reopen-window` closes a second window and reopens it through tab restore, as an extension can, `=pinned-sleep`
pins a tab, shows it and presses Cmd+W (it must stay, asleep and faded), `=pinned-remove` then
closes the sleeping tab (it must go), `=pinned-wake` then
shows it again (it must load), `=pinned-close-all` pins every tab, closes them all at once and then closes one twice in a row
(all must sleep, with a new tab shown), `=pinned-unloaded` pins a tab that hasn't loaded yet (it must look
asleep), `=pinned-restart`, run again on the profile `=pinned-close-all` left, checks that a
restart wakes none of the sleeping pinned tabs, `=pinned-groups`, on a fresh profile, makes a
pinned group with the tab menu, renames, collapses, moves tabs in and out of it, closes and removes
it, unpins it and pins it back with the group menu's Pin Group, checks it is saved and survives a
space switch, then drags with the mouse (a tab onto its header and out again, once cancelled with
Esc, its header below "Tabs" with an image of the group following the pointer and a line
where it lands, the today group's header back above with a line where it would be pinned), checks
a collapsed pinned group's tabs count as collapsed, and quits (`--lb-ui-snapshot-pinned-drag=<png>`
stops it mid-drag and captures that image); `=pinned-groups-restart`, run again on the profile
`=pinned-groups` left, checks the restored window has it back, its header filled with the group's
colour, then collapses it and checks its header, and with no today tabs left the shown tab, sit
above the divider with a gap (`--lb-ui-snapshot-pinned-folder=<png>` captures the last); `=pinned-groups-drops` drags a pinned group holding a split view between today tabs below
a collapsed today group and back, and closes it (the split must stay whole, no group may be split,
every tab must sleep); the three log `lb demo: <mode> PASS` or `FAIL`; `--lb-demo-url=<url>` makes the slept tab a new one showing <url>, such as a page playing
audio (add `--autoplay-policy=no-user-gesture-required`); all logged with
`--vmodule=sidebar_controller=1,pinned_tab_sleep=1`, with each pinned row's button;
`=archive` opens today tabs last used 8 days ago (one alone, a group of two) and one used yesterday,
and saves a space no window shows with an old today tab and a pinned one; with the setting at 7
days it archives (the old tabs and the group go, the fresh and pinned ones stay), opens Archived
tabs (three rows, the group as "Trip · 2 tabs"), clicks the group's row (it must come back whole
and the list close) and archives again (the restored tabs must stay), then checks first run's
question has only Use this and that Escape uses the choice shown; `--lb-ui-snapshot-archive=<png>`
captures the list instead;
`=tab-search` saves Tab Search as unpinned, opens a second window (it must clear that and show the
button), runs the pin toggle (it must stay pinned), checks the window menu has no toggle and
right-clicks the button (no menu may open);
`=other-apps` checks links from other apps: handed over by macOS, a web page must open in a little
window and a browser page be left to open as a tab; a second launch's command line with a link
must open it in a little window, and one that also has a page that opens as a tab (about:blank)
must be left to Chromium;
`=load-progress` checks the load progress line runs along the toolbar's bottom edge as wide as the
page card, shows as soon as a page starts loading and is gone once it has, fills 60% of its width
at a load forced to 60% (`--lb-ui-snapshot-load-progress=<png>` captures that and stops), and still
runs along the page card with the sidebar hidden and in fullscreen (along the card's top edge
there); in fullscreen the toolbar's row must start at its edge and the window buttons show with
the sidebar hidden, and out of it the row must start after the window buttons again;
`=hidden-sidebar` makes a today split view of two new tabs and two new pinned tabs, hides the sidebar (it must take only the
edge band, the page leaving that band, and not be drawn), slides it in over
the page (to the sidebar's width, the page not moving, its top row one row right of the window's
buttons, the split view's tabs side by side in one row), makes the pinned tabs a split view there (it must be drawn as the today one, each tab clipped to its own shape), drags its edge 300 px wider (it must widen in place past Chromium's 400 px, stay hidden,
save the width and keep its resize area), then lets go as the pointer
leaves (it must slide out), puts a stand-in pointer just left of the window (it must slide in,
when the window is active; otherwise the log says it wasn't checked) and takes it away (it must
slide out), tries to turn expand on hover off (it must stay on, its command disabled and the
toggle without a menu, the sidebar still hidden, not Chromium's column of icons) and puts the
sidebar back as it was (the split view side by
side again, the pinned one drawn as the today one, then their tabs closed); a width saved narrower than the sidebar's minimum must come back
at the minimum;
`=sidebar-toolbar` checks the toolbar is at the top of the sidebar with the address under its
buttons, nothing is above the page and the card is inset on top, a click on the address opens the
command bar on the page's address, the window's buttons hide with the sidebar and show when it
slides in, a press in the margin above the page drags the window while one on the page, or on an infobar laid out in that margin, doesn't, a popup anchored in the slid-in sidebar keeps it out (and doesn't once closed, or once
the sidebar is shown) while a tab's hover card doesn't, the toggle in the toolbar's row doesn't
fade as the sidebar hides, the row's inset for the window buttons stays the same while a space
switch slides the sidebar, Cmd+F's find bar opens at the page's top right, and tabs
on top bring Chromium's toolbar row back, and the sidebar the toolbar;
`=pinned-fresh` with `--lb-demo-url=<url>`, an HTTP page served with `Cache-Control: max-age`
and a title that changes with every response, loading a script served with `Cache-Control:
no-cache` that sets `window.lbScript` to a value that changes with every response, pins it, puts
it to sleep and shows it again, loading it as showing does: its title and `window.lbScript` must
be new ones (the page and its script asked the server, not the cache; a page without the script
logs its script as not checked);
`=pinned-asks` types into pinned pages that listen for being left and closes them: one that never
asks must sleep without a question; one that asks "Leave site?" must ask until it is answered, stay
as it was after *Cancel* and sleep after *Leave*, shown, behind another tab, in a split view or
closed together with others, which are asked in turn, after a today tab's page, and sleep together;
the second click of a double click must not remove it; unpinned before it sleeps, or closed by
something else than the user, it must close for good, but not before its page is left; and closing a
sleeping one must remove it;
`=sidebar-scroll` adds two pinned tabs and forty more: one scroll view around the tab strip must
overflow while neither list scrolls on its own, the wheel over a tab must scroll the whole sidebar,
and showing the last tab, then the first pinned one, must bring each into sight;
`=incognito-window` opens a private window (⌘⇧N), whose command bar must be up for a new tab, and
picks example.com there, which must open in the window's first tab, leaving one tab;
`=sidebar-sections` adds a tab: with no pinned tabs and with that tab pinned, "Pinned", the divider
and "Tabs" must each be drawn, the headings with their words, in the order Pinned, pinned tabs,
divider, Tabs, today's tabs;
`=tab-drop-split` adds tabs and drags them a step at a time, with layout between steps: one up onto
another's middle, held there (that row must light up, the light as big as the row, with no split
yet), then dropped (the two must be one split view, the tab under it on the left and the dragged
one on the right and shown, the light gone, drawn as two tabs a small gap apart); another quickly past a tab's middle (it must reorder
and split nothing); the last tab up past the one above (a press on its row must reach it, and it
must move); a tab up into the bottom of a tab group's last tab (it must join the group as its
last); one down onto a tab's middle, held and dropped (the same split order); one dropped at once
(no light, no split); and a pinned tab up onto another pinned tab's middle, held and dropped (a
pinned split view, the same order, drawn as the today one; `--lb-ui-snapshot-pinned-split=<png>`
captures its row and quits);
`=tab-drop-split-mouse` makes the same split with mouse events that reach the tab rows the way a
real mouse's do (through the window's widget and root view, `demo_mouse.h`): pressed on a tab
below its middle, moved up two points at a time onto the middle of the tab above, held there
(that tab must light up), released (the two must be one split view, the tab above on the left, the
dragged one on the right and shown);
`=move-to-space` checks the tab menu (Move Tab to Space ▸ listing the other spaces, no Move Tab to
New Window), moves a today tab to a space that is only saved (the window must switch there,
showing the same tab, alive, after the space's today tabs, with the space's own saved tabs), moves
it back to the space it left, now parked (the window must switch back, showing it after that
space's today tabs), and moves a pinned tab to the second space (shown there, still pinned, after
its pinned tabs); then, with a second window on the second space, two selected tabs (the menu must
say Move Tabs to Space) must move into that window, the same tabs, that window showing the first
and this one staying on its space; then it makes a space, Elsewhere, in a new profile (the menu
must list it, with that profile's name) and moves a tab there while that profile's window shows
it (the tab must leave this window and that window must come up showing it), then, with that
window closed, moves another (a window of that profile must open on Elsewhere showing it last,
the first moved tab still there);
`=shared-space` pins two tabs and runs New Window: the new window must show the same space with
sleeping copies of the pinned tabs and a tab of its own; a rename and a new pinned tab in the first
window must reach it, a today tab of its own must reach the first window, asleep, and the space must
be saved with its pinned tabs once and that today tab; a move and a new pinned group in it must
reach the first window; showing a pinned tab in it must bring that page over (the same page, the
first window's copy asleep); removing a pinned tab there must remove it in the first window; when
it switches to another space the pages must go back to the first window, which keeps the tabs, and
that space must keep its own pinned tab, which the first window's command bar must list and go to
in the second window; back on the shared space it must have the copies again, and the space must
be deletable; a tab group made in the first window and a split view made in the second must reach
the other; shown in the first window, that split view's views must hold both pages; shown then in
the second window, its pages must come there, both in its views, while the first window shows
another tab and its views hold neither; a late focus of one of them reported by the first window
must change nothing there, and focusing the split view's other half in the second window must make
it the active tab; unpinning in the first window must unpin in both, the page staying where it was; closing
the second window must hand its open pages back; and Move Tab to New Window on a pinned tab must
open the same space with that tab and its page, the first window keeping a copy;
`=shared-space-quit` sets up two
windows on one space with two pinned tabs and a today tab and quits, and `=shared-space-restart`,
run next on that profile, checks both windows are back on the one space with the same tabs (by
their links, in order), sharing it again (a rename in one must reach the other);
`=tab-names` renames a tab (its row must show the name), checks the tab menu's items, renames it
again through the command bar, pins it (its link must be its page), loads another page (Use
Current Page as Link must be enabled, there must be no Back to Pinned Page, and the link's title
must stay), goes back, makes another page the
link, drags the tab, the window's only one, below "Tabs" and back (the tab must move, not the
window, and its link must stay), puts it to sleep away from its link (its name and link must stay
with the new page it gets, its unnamed title must be its link's, and it must be marked to wake at
its link), checks the space's saved tabs, and shows it again (it must load its link); with
`--lb-ui-snapshot-sidebar=<png>` the first captures the slid-in sidebar after the drag (and stops
there, leaving its tabs, pinned ones too, in the profile: use a throwaway one), the second the named rows at the end;
`=settings-pages` first checks that Chromium's password manager is out of sight: the ⋮ menu's
"Autofill" submenu has nothing about passwords, chrome://password-manager is neither served nor
listed, and the address bar has no "Manage passwords" action. It then opens Settings' profile and
autofill pages and reads what they show: "Profiles" with nothing about Google or Chromium's sync,
and "Autofill" with no passwords, Password Manager or Related services; Delete browsing data and
Safety Hub, neither saying anything of passwords; a page from disk with a password field, whose
right-click menu (built, not shown) has no "Import passwords"; then the About page, whose "Check for Updates…" button must be there and shown exactly
when the updater runs (the page's `lbCanCheckForUpdates`);
`=spaces-settings` opens Settings › Spaces: a row per space, Spaces and Profiles in Settings'
menu; through the page, the first space's down button moves it, a typed name renames and a chosen
colour colours (checked in Local State); Settings › Profiles lists the one profile as this
window's, without Delete; the spaces are put back (`--lb-ui-snapshot-spaces-settings=<png>` and
`--lb-ui-snapshot-profiles-settings=<png>` capture the two pages);
`=settings-sync` opens Settings › Spaces, where the menu must have Sync; clicking it must open the
sync dialog while Settings stays on Spaces (`--lb-ui-snapshot-spaces-settings=<png>` captures the
page, `--lb-ui-snapshot-dialog=<png>` the dialog);
`=profiles` opens Settings at its top, where Profiles must show and be selected in the menu; then,
through the page, New profile ("Clients") must make a profile with a space of its own, the list must
show both (this window's marked), the new one's page must offer import, all of its settings and
Delete, a typed name must rename it, all of its settings must open Settings in a window of that
profile, and Delete must ask, then delete it: off the list with its spaces, its windows closed, the
page back on the list with one profile (`--lb-ui-snapshot-other-profile=<png>` captures its page);
`=spaces-menu` (macOS) checks the menu bar has Spaces and no Profiles; with a space added, it lists
nothing for a hidden window, and for the shown one every space (the shown one ticked, Ctrl+1 beside
the first), then New Space… and Manage Spaces…, the ⋮ menu has the same Spaces submenu, enabled,
and no Profile, and choosing the added space switches to it although it moved while the menu was
open;
`=space-order` adds two spaces and drags the shown space's footer icon with the mouse past the
last: the spaces and the row must be in the new order and the window still on its space, and a
click on an icon must still switch to it (it removes the spaces it added);
`=sidebar-header` checks the sidebar header holds the space name alone (no address field) and that
⌘L opens the command bar with the page's full address;
`=tracking-params` (needs the network) loads a page whose address has tracking parameters (it
must commit without them, other parameters and the fragment kept), a redirect to a tracked
address (it must land on the clean one) and an iframe with one (it must keep it);
`=auto-pip` checks auto-PiP's first-run question (only *Use this*, opens on the setting, Escape uses
the choice shown), then plays a video with sound that a local page records, and checks that
switching tab, switching space and minimising the window each pop it out and coming back puts it
back, that the picture-in-picture window's back-to-tab shows a parked tab's space again, that a
parked tab sleeps once its window is closed, and that a muted video stays in its tab;
`=space-avatar` checks the toolbar's profile button has the first space's emoji, the second's
after switching to it and the new one after that space's icon changes, that it stays hidden,
and that Cmd+Shift+M (the profile menu's command) opens a menu (the ⋮ menu);
`=little-window-menu` checks (on Linux, the ⋮ menu has it, with Ctrl+Alt+N, enabled, and that
choosing it opens a little window) the File menu has "New little window" after "New Incognito window"
with ⌥⌘N, that the window enables it, and that choosing it opens the command bar for a little
window, where an address opens one, marked in the Window menu (the browser window unmarked), and
that a click on its address opens the command bar over it, holding the address, where another
address loads in that same little window, after Esc in it the little window is still in front with
the keyboard (checked while the browser is the active app), and a search typed
there opens in that little window (choosing a search engine first if the choice comes up);
`=space-keys` (macOS; it makes a second profile, so give it a `--user-data-dir` of its own) checks
the keys that switch spaces across two profiles: from a little window, also one too narrow for its
buttons, the window with tabs switches behind it and its button's label follows; they work with tabs
on top; two presses for a space whose profile isn't loaded open one window, in front, in place of the one with tabs; that
profile's other space, and the one it shows, come to the front; a space of the little window's own
profile, picked in the Spaces menu, which ticks the space the button names, brings the hidden window
back behind it; and a Peek is still there, with the keyboard, when
its window comes back;
`=quit-warning` (Linux) checks the warning is on by default, Exit asks, Exit again while it asks
opens no second question and doesn't quit, and Cancel closes it with the browser still running;
`=update-prompt` (an app packaged with the updater and a feed with a newer version:
`desktop/scripts/package-macos.sh` with `LB_UPDATE_KEY_FILE` and `LB_UPDATE_FEED_URL`) checks that
the app menu has Check for Updates right after About, checks the feed at once, waits for the update window (Sparkle shows it once the browser is the active app),
raises its browser window as a click does, makes another app active and the browser again, raises
the window once more, and checks the update window stayed above it each time. Sparkle keeps its
state in the app's user defaults, not the profile: a version skipped there, or put off with
"Later" within the day, isn't shown, so give the feed a version never answered;
`=drag-pins` drags tabs with synthetic mouse events across "Tabs" both ways, into and
out of a tab group, as single jumps and with Esc, logging the tabs after each drag (with
`--vmodule=sidebar_controller=1`); it passes when every drag ran, and the one cancelled with Esc,
of a pinned tab dragged down across "Tabs", unpinned it on the way and left the tabs as they were;
`=web-store` opens an extension's Chrome Web Store page, presses "Add to …" and accepts the
prompt (it must install from the store, and the page must get an empty referrer chain),
`=extension-update`, run again on that profile, checks the store for an update to it as the
extension updater does and records the request (it must reach `update.googleapis.com`, be
offered the update and carry no pings and no hardware fields), `=update-manifest` fetches the
store's update manifest for it and parses it as `ExtensionDownloader` does, `=mv2-off` loads an
unpacked MV2 and MV3 extension (only MV3 may run), `=store-links`, on a profile with no
extensions, checks the app menu's "Visit Chrome Web Store" and follows it and the store links
on `chrome://extensions` (each must load a store page), `=password-manager`, on a fresh profile,
opens a second window while the search choice is up, answers the search choice with "Not now",
then picks Proton Pass in the password manager choice and accepts the install prompt (it must
come after the search choice, never open at the same time, and install from the store),
`=import-extensions`, on a profile without the extension, installs it as an import does, with any install prompt cancelled,
after one with no profile and one the store doesn't have (it must install from the store all the
same, as the import shows no prompt),
`=element-hiding` (needs the network) puts its own hiding rules in place of the downloaded ones,
which it sets aside before example.com loads so the page waits for its rules, loads example.com
and adds elements as a script would after the load: the site's rule and generic
rules (with no class or id, by class, by id) must hide theirs, an exception must keep one, the
page's paragraph and an element no rule names must show, and an example.org iframe must get
example.org's rule, not example.com's; after allowing ads on the site and adding them again,
nothing may be hidden;
`=widevine` (needs the network) asks example.com for Widevine as a player does and for its
MediaKeys, kept as a player keeps them, which starts the CDM's process and loads the module there,
asking again every few seconds while a fresh profile is still downloading it: it must get them
within the minute, and on macOS the CDM's process must run the helper signed without library
validation (`desktop/patches/lb/cdm-helper.patch`), since in a build without the hardened runtime
any helper loads the module; `chromium/scripts/media_check.py` asks a signed package, and the
Android app, the same, with the codecs, Media Source Extensions and ClearKey
(`docs/media-check.md`);
`=sync`, on a fresh profile, with `--lb-sync-store=<url>` pointing at a sync store (a standalone
`server/sync-store` on this machine: `sync-store --data <dir> --listen 127.0.0.1:8099`, with
`SYNC_STORE_GROUP_POW_BITS=8` so the group's proof of work is quick), turns sync on, adds a
bookmark to the bookmarks bar and must find it in the sync records with this device the only one,
after two checks that reached the store (the store's folder then holds the group and its
encrypted files); `=sync-pins`, on two devices of one group with `--lb-sync-space=<id>` (a space
both have), `--lb-sync-pin=<url>` and `--lb-sync-expect=<url>` (each the other's pin), shows that
space, pins its page and logs PASS with the window's pinned tabs once the other device's page is
among them; `=sync-profiles`, on two devices of one group with `--lb-sync-profile=<name>` and
`--lb-sync-expect=<name>` (each the other's), makes that profile once this device's profiles met
the group's and logs PASS with every profile's name, sync id and spaces once the other device's
profile is here too, and that sync answers the other device's profile's first-run questions while
this device's own is asked; `=sync-settings`, on two devices of one group with `--lb-sync-ads-site=<url>`
and `--lb-sync-expect=<url>` (each the other's), allows ads on that site, and with
`--lb-sync-search=<keyword>` on one device and `--lb-sync-expect-search=<keyword>` on the other
makes that engine the default (adding it if the profile has none with that keyword) and sets
auto-archive to 30 days, then logs PASS with the default engine, the sites where ads are allowed
and auto-archive once the other device's site, engine and setting are here too (four minutes, since a change from the other device comes at a check);
`=sync-tabs`, on two devices of one group with `--lb-sync-space=<id>`, `--lb-sync-tab=<url>` and
`--lb-sync-expect=<url>` (each the other's), opens that page as a today tab in the space and
waits for the other device's to come; then the device given `--lb-sync-close` closes the other's
tab and logs PASS with its today tabs, and the other logs PASS once its own tab has closed by
sync (four minutes; each asks for a check every few seconds);
`=sync-send`, on two devices of one group with `--lb-sync-space=<id>`, `--lb-sync-tab=<url>` and
`--lb-sync-expect=<url>` (each the other's), opens that page in the space and sends it to the
other device as the tab menu's Send to ‹device› does and parks the space (shows another space of
the profile, a new one if there is none), then clicks the "From ‹device›" notice of the other
device's page, which brings the space back, and logs PASS once it brought up a tab showing it,
saying whether the page came while the space was parked or before (four minutes);
`=sync-kinds`, on two devices of one group with `--lb-sync-space=<id>`, `--lb-sync-name=<name>`,
`--lb-sync-tab=<url>` and `--lb-sync-group=<title>`, and the other device's as
`--lb-sync-expect-name`, `--lb-sync-expect` and `--lb-sync-expect-group`, turns on Addresses and
History (and the profile's address autofill), adds an address with that first name, visits that
page, makes a today group with that title in that space and archives a tab titled "Archived by
<name>", then logs PASS with the addresses, the visit, the today groups and the archive once the
other device's four are here (four minutes);
`=sync-dialog` opens Settings → Sync and `=sync-pairing` also presses "Add a device", so its code
to type shows (run `=sync` in the profile first): with `--lb-ui-snapshot-dialog=<png>` the dialog is
captured; `=sync-join`, in a user data directory with sync off, presses "Join with another device";
a profile with data of its own (a new dev profile's spaces and pinned tabs count) must first ask
what happens to it, with Keep, Replace and Cancel and no code yet, and the demo clicks Keep; then
it logs whether it asks for the code a device that syncs shows, with a field, Join and Cancel
("lb demo sync-join: PASS …"); `=sync-offer`, in a profile where sync is on (run `=sync`
first), opens Add a device and logs its code to type ("lb demo
sync-offer: code 1234 5678"), clicks its copy button and logs whether the clipboard then holds it
("copy PASS"), says yes to the computer that types it and logs PASS once it is added, then whether its own
device list has the new one within 20 seconds ("lists the new device PASS"); `=sync-type` with
`--lb-sync-code=<the code>`, in another user data directory with sync off, types it and logs
whether this device then synced in a group of two, and whether "Joining…" says to choose Add on
the other device (both with the same `--lb-sync-store`); it logs FAIL as soon as joining ends
without joining; with `--lb-sync-own-copy=keep` or
`=replace` it first adds a bookmark of its own, logs whether joining asks what happens to it
("asks what to keep PASS"), answers, and once in the group logs whether the bookmark stayed or
went ("own bookmark kept PASS", "own bookmark replaced PASS");
`=sync-phrase` turns sync on if it is off, makes a recovery phrase once the group is on the store
and logs its words ("lb demo sync-phrase: PASS: words …"), whether making it showed no Done
("making has no done PASS") and whether the words, once shown, are no longer kept for the page's
next opening ("shown words not kept PASS"); `=sync-restore` with
`--lb-sync-code="<the words>"`, in another user data directory with sync off, restores the group
from them and logs whether this device then synced in a group of two, or FAIL as soon as
restoring ends without joining; `=sync-data` turns sync on
if it is off, clicks the Open tabs and groups switch once the dialog shows it and logs whether it
turned off and the other kinds stayed on ("lb demo sync-data: PASS: …"); `=sync-turn-on`, in a
user data directory with sync off, presses Turn on sync and logs whether the Sync page then
shows, with the recovery phrase offered at its top, no "Not now", the status card having shown
a step of the first check ("Sending this device's changes") and then *Up to date*, this device
named after the Mac's Computer Name and its row saying its platform ("macOS · …") ("lb demo
sync-turn-on: PASS …"), then names
this device through Rename from the What syncs tab and logs whether the list and the page
have the name, the tab stays chosen, Rename's question had no Done under its Save and Cancel and Save was the
prominent one, right of Cancel on one row, as Join another group's Leave and join is
("rename PASS"); then shows why adding didn't work (the code ran out) and logs whether it stays,
with Show a new code, after a check ends ("result stays PASS"); then presses Leave and join and
logs whether "Leaving…" had no Done and, once this device left its group, joining asks for the
other group's code or what happens to this device's data ("leave and join PASS"): the demo leaves
the group; `=sync-remove`, in a user data directory whose group has another device (run
`=sync-offer` and `=sync-type` first), asks to remove that device, makes a recovery phrase while
the question shows, so that no page shows its words, and logs them, then clicks Remove and logs
whether the question says that the phrase ends, the words were still kept until then and are shown
by no page after it, the page says there is no phrase, and the device is off the list ("lb demo
sync-remove: PASS …"): `=sync-restore` with those words then has to be refused;
`=sync-notice` with `--lb-sync-answer=mine` or `=remove`, in a user data directory whose group's
other device has just made a recovery phrase or let a third one in, waits up to 4 minutes for the
notice, logs its words, presses that button and logs whether it did what it says ("lb demo
sync-notice: PASS …"); `=lock`, on a fresh profile, locks the browser and logs whether the lock
screen fills every window with *Unlock* in sight and nothing still names a page, whether commands
and a link wait, and whether one unlock, by a stand-in for the system's dialog, brings everything
back, with the keyboard where it was in a dialog and a Peek, and whether locking closes an open menu
and ends a question the app waits for, then whether the
row in Settings → Privacy and security changes the lock with the unlock and not without ("lb demo
lock: PASS …"); `=lock-start` does the same in a user data directory whose Local State has
`lb.browser_lock` set (3: after 5 minutes), where the browser has to be locked as it starts: run
both with `--disable-backgrounding-occluded-windows` when its window isn't in sight, and leave the
demo in front, one at a time: they check what has the keyboard;
`=ad-blocker`, on a fresh profile (it counts the first-run questions as answered), waits for the
filter lists, then on example.com an ad script must be blocked and a CDN script load, no per-site
record may be kept and the console must show none of Chrome's abusive-ads messages; with a
third-party frame trying to set a cookie the address bar must show no eye icon; in the site-info
panel's "Cookies and site data", clicking the cookie switch and then the Ads switch must allow ads,
let the ad script load and leave no "reload this page" prompt; the command bar's "Block ads on
this site" must block it again, also with Settings set to "Sites can show ads"; and the site's
Settings page and the Ads page must use our wording (with
`--lb-ui-snapshot-dialog=<png> --lb-ui-snapshot-delay=0` it captures the site-info panel),
`=peek`, on a fresh profile, writes four local pages and sends real mouse and key events to them:
Cmd+click on a target=_blank link must open it in a tab behind with the "Opened in a new tab"
notice, which must stay past its time while the pointer is on it; Shift+click must open a link in Peek with no new tab, growing to a card as tall as the window and a
little narrower than the page, with its site shown above it and the ad blocker on its page; Reload
must act on the Peek's page, from the command and from the button beside the card, and ask before a
form is sent again (Cancel leaves the page, Continue reloads it; hidden and shown again with the
Peek, the question keeps the keyboard), View Source do nothing and Print open its print preview over
the Peek, with no find bar over it; Find must open over the card, count and step through the matches
in the Peek's page, move off a match it covers, be named for the page and leave the page under it
alone, Esc then closing the find bar and not the Peek and giving the page the keyboard, and two
quick Escs both; a find bar opened while the page loads must stay, one must follow the moved and
resized window, hide and come back with its Peek, and close when the page is replaced (which gives
the new page the keyboard), becomes a tab (whose own find bar must give the page the keyboard, and
move off the match it covers but not over the sidebar) or goes with its Peek or window; Esc (though
the page takes Esc for itself), the Close button, Cmd+W pressed in the page, the Close Tab command
and a click on the backdrop must each close it and no tab; a drag on the backdrop must move the
window and one from its right edge resize it, the Peek following, a click in the edge band must
close it, and a hidden sidebar slid in (a stand-in pointer on its band, through the strip's own
checks) must show above the Peek, which covers the window again once it slides out;
Shift+click inside the Peek must replace its page; its page must not open a window without a
click, its alert() must show and its requestFullscreen() be refused; Cmd+click in it must open a
tab behind it with the notice, the Peek keeping the keyboard, and so must Cmd+click on a
target=_blank link in it, the notice then announcing the new tab above the Peek, and a tab its page opens in front must keep that
page as a tab (window.opener alive); "Open as tab" must make its page a tab next to the first one
without reloading it, and record it in history; a Shift+clicked `target=_blank` link must open in
Peek too and "Open in split view" must pair its page with the first one, after which no second
split is offered; showing another tab must hide the Peek, and showing its tab again bring it back; a
page asking "Leave site?" must ask and close on "Leave"; a Peek in a little window must offer no
split view and "Open as tab" must move its page into the window with tabs; Cmd+click in a little window must open a tab behind in
the space's window with the little window's notice, whose click brings that tab up, and the
notice must go when its window closes; Cmd+Option+N's command bar must open a little window (90% of
its parent window, centred on it, "Open in <space>" following the space's name, Copy URL), Cmd+L and
Cmd+Option+N in it must open the command bar over it, the keys that switch spaces must switch the
window with tabs from its page (the button following, the new-tab notice of a tab put away going)
and from a Peek's (closing it, or doing nothing while its page becomes a tab), and its button must
move it into a tab, and a link's "Open Link in Little Window" must open one too; it then closes what it opened
and deletes its pages (with `--lb-ui-snapshot-peek=<png>`,
`--lb-ui-snapshot-peek-find=<png>`, `--lb-ui-snapshot-little-window=<png>` or
`--lb-ui-snapshot-notice=<png>` it stops at the first Peek, its find bar, little window or "Opened in a new tab" notice and captures it); the
extension is uBlock Origin Lite unless
`--lb-demo-extension=<id>`, and each logs
`lb demo: <mode> PASS` or `FAIL` once, without `--vmodule`;
`--lb-ui-snapshot-dialog=<png>` captures a dialog; `--lb-command-bar-text=<q>`
prefills it; `--lb-ui-snapshot-command-bar=<png>` captures it; `--lb-ui-snapshot-delay=<seconds>`
sets the wait before any capture, 4 by default). Add `--use-mock-keychain` to any
manual launch, or macOS asks for keychain access after every rebuild (`run.sh` does this).

Import (a fresh `--user-data-dir`, `--use-mock-keychain`, and
`--lb-import-home=chromium/lb/test/data/import/home`, a made-up Application Support, with links where
Linux keeps Chrome and Edge (`.config`), whose cookies are read with a made-up keychain's password;
without that flag the real keychain is asked; Arc, and `import-arc-unreadable`, are macOS's only):
`--lb-sidebar-demo=import-fixture` imports its Chrome profile and checks bookmarks, history, the
search shortcut, the address, open tabs (pinned, grouped), the cookie and the offered extension,
then that a second import adds nothing; `import-arc` checks Arc's spaces, tabs, profiles and
bookmarks; `import-edge` that one picked profile of a two-profile Edge whose bookmarks and session
files are saved with encrypted copies becomes a space and a profile with both, its tabs pinned and
grouped as in Edge, the group collapsed;
`import-files` a bookmarks file, a Safari export, then two bookmarks files in one import; `import-dialog` steps through the dialog: the
browsers, Back, and each browser's profiles or spaces, then imports Edge's two profiles and checks
the extensions list is grouped by profile, with one turned off in Edge unticked, and, at fifteen rows, scrolls in a dialog of bounded height (`--lb-ui-snapshot-dialog=<png>` captures that list). `import-choices` opens the choices step on Chrome and holds it (`--lb-ui-snapshot-dialog=<png>` captures the item rows, each with its icon). `import-progress` imports Edge through the dialog and checks the progress step reports each item (its spinner becoming a check). `import-first-run`, run without `--no-first-run`, checks that first run opens the dialog itself on
its first step, with the introduction and "Not now", that the next question and a second Import
wait for it, and go on once it closes (`--lb-ui-snapshot-dialog=<png>` captures it).
`import-first-run-close`, also without `--no-first-run`, closes the window under the first-run
dialog while a second window waits for it: nothing more may open over the closing window, and the
second window asks the next question; it then quits with that question open, and passes only if
the process exits with 0.
`import-arc-unreadable` breaks a copy's Arc sidebar file: Arc must be listed with its profiles
instead, with the problem named. `--lb-sidebar-demo=import --lb-import-source=<profile folder>` imports a
real Chrome-family profile and logs only how many of each item came along. Each logs
`lb demo: <mode> PASS` or `FAIL`.

Snapshot of the UI without touching the screen:

```bash
"desktop/build/src/out/Dev/Little Browser.app/Contents/MacOS/Little Browser" --user-data-dir=/tmp/lb-snap --no-first-run --lb-ui-snapshot=/tmp/lb-ui.png https://example.com
```
