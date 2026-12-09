// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_DEMO_H_
#define LB_BROWSER_SYNC_SYNC_DEMO_H_

class BrowserWindowInterface;
class Profile;

namespace lb {

// The store the sync demos talk to, such as a standalone sync-store on this machine.
inline constexpr char kSyncDemoStoreSwitch[] = "lb-sync-store";
// The code another computer's sync-offer demo shows, for the sync-type demo to type.
inline constexpr char kSyncDemoCodeSwitch[] = "lb-sync-code";
// The sync-type demo with a bookmark of this device's own: "keep" or "replace" answers what
// happens to it on joining.
inline constexpr char kSyncDemoOwnCopySwitch[] = "lb-sync-own-copy";
// The sync-pins demo: the space both devices show, the page this one pins, and the page the other
// device pins, which must come here.
inline constexpr char kSyncDemoSpaceSwitch[] = "lb-sync-space";
inline constexpr char kSyncDemoPinSwitch[] = "lb-sync-pin";
inline constexpr char kSyncDemoExpectSwitch[] = "lb-sync-expect";
// The sync-profiles demo: the profile this device makes (--lb-sync-expect names the one the other
// device makes, which must come here).
inline constexpr char kSyncDemoProfileSwitch[] = "lb-sync-profile";
// The sync-settings demo: the page whose site this device allows ads on (--lb-sync-expect names the
// other device's, which must be allowed here too), and the keyword of the search engine this
// device makes the default (--lb-sync-search) or must find made the default by the other device
// (--lb-sync-expect-search).
inline constexpr char kSyncDemoAdsSiteSwitch[] = "lb-sync-ads-site";
inline constexpr char kSyncDemoSearchSwitch[] = "lb-sync-search";
inline constexpr char kSyncDemoExpectSearchSwitch[] = "lb-sync-expect-search";
// The sync-tabs demo: the page this device opens as a today tab in --lb-sync-space
// (--lb-sync-expect names the other device's, which must come here too), and, on one of the two
// devices, closing the other's tab here, which must close it there.
inline constexpr char kSyncDemoTabSwitch[] = "lb-sync-tab";
inline constexpr char kSyncDemoCloseSwitch[] = "lb-sync-close";
// The sync-kinds demo: the first name of the address this device adds and of the one the other
// device adds (--lb-sync-tab and --lb-sync-expect name the pages visited; --lb-sync-space the
// space the today groups are in), and the title of the today group each makes.
inline constexpr char kSyncDemoNameSwitch[] = "lb-sync-name";
inline constexpr char kSyncDemoExpectNameSwitch[] = "lb-sync-expect-name";
inline constexpr char kSyncDemoGroupSwitch[] = "lb-sync-group";
inline constexpr char kSyncDemoExpectGroupSwitch[] = "lb-sync-expect-group";

// Makes --lb-sync-store=<url>, when given, this browser's sync store.
void UseSyncDemoStore();

// --lb-sidebar-demo=sync (chromium/lb/README.md): turns sync on against --lb-sync-store=<url>
// (once sync is on in that profile, it stays on), adds a bookmark to `profile`'s bookmarks bar,
// and logs "lb demo: sync PASS" once the bookmark is in the sync records and two checks after it
// reached the store; FAIL if a check can't reach it or nothing happens within two minutes.
void RunSyncDemo(Profile* profile);

// --lb-sidebar-demo=sync-pins, on a device in a group (README.md): once space --lb-sync-space=<id>
// is here, `browser`'s window shows it and pins --lb-sync-pin=<url>; logs "lb demo: sync-pins
// PASS" with the window's pinned tabs once --lb-sync-expect=<url>, which the other device pins,
// is among them; FAIL if it doesn't come within two minutes.
void RunPinnedSyncDemo(BrowserWindowInterface* browser);

// --lb-sidebar-demo=sync-profiles (chromium/lb/README.md), on two devices of one group: once this
// device's profiles met the group's, makes a profile named --lb-sync-profile=<name> unless one
// has that name, and logs PASS with each profile's name, sync id and spaces once one named
// --lb-sync-expect=<name> (the other device's) is here too; both devices then list the same
// profiles under the same ids. FAIL after two minutes.
void RunProfileSyncDemo();

// --lb-sidebar-demo=sync-settings (chromium/lb/README.md), on two devices of one group: once sync
// is ready, allows ads on --lb-sync-ads-site=<url>'s site in `profile` and, with
// --lb-sync-search=<keyword>, makes that engine the default; logs PASS with the default engine and
// the sites where ads are allowed once ads are allowed on --lb-sync-expect=<url>'s site too and,
// with --lb-sync-expect-search=<keyword>, that engine is the default. FAIL after four minutes (a
// change from the other device comes at a check, every two minutes while the browser is in use).
void RunSettingsSyncDemo(Profile* profile);

// --lb-sidebar-demo=sync-tabs (chromium/lb/README.md), on two devices of one group: once sync is
// ready, `browser`'s window shows space --lb-sync-space=<id> and opens --lb-sync-tab=<url> as a
// today tab there. Once the other device's --lb-sync-expect=<url> is among its today tabs, the
// device with --lb-sync-close closes it and logs PASS; the other logs PASS once its own tab
// closed there is gone here. FAIL after four minutes.
void RunTabsSyncDemo(BrowserWindowInterface* browser);

// --lb-sidebar-demo=sync-send (chromium/lb/README.md), on two devices of one group: once sync is
// ready, `browser`'s window shows space --lb-sync-space=<id>, opens --lb-sync-tab=<url> and sends
// it to the other device as the tab menu's Send to ‹device› does. Once the other device's page
// (--lb-sync-expect=<url>) arrived, its "From ‹device›" notice is clicked; logs PASS once that
// brought up a tab showing it. FAIL after four minutes.
void RunSendSyncDemo(BrowserWindowInterface* browser);

// --lb-sidebar-demo=sync-kinds (chromium/lb/README.md), on two devices of one group: once sync is
// ready, turns on Addresses and History, adds an address with first name --lb-sync-name=<name>,
// visits --lb-sync-tab=<url>, and, in space --lb-sync-space=<id>, makes a today group titled
// --lb-sync-group=<title> with that page; logs PASS once the other device's address
// (--lb-sync-expect-name), visit (--lb-sync-expect) and today group (--lb-sync-expect-group) are
// here. FAIL after four minutes.
void RunKindsSyncDemo(BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_DEMO_H_
