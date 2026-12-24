// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SYNC_SYNC_NOTICE_DIALOG_H_
#define LB_BROWSER_UI_VIEWS_SYNC_SYNC_NOTICE_DIALOG_H_

class BrowserWindowInterface;

namespace lb {

// The notices of a recovery phrase made, or a device added, on another device (docs/ux.md "Device
// unlock"; sync_news.h has when and their words), over the window in use: "It was me", and removing
// it. They wait for a regular window, for the first-run questions and for the browser's unlock.

// `browser`'s first-run questions are over: notices may show from now on. The first call starts
// them.
void StartSyncNotices(BrowserWindowInterface* browser);
// Settings → Sync closed: a notice that waited for it may show.
void SyncDialogClosed();

// --lb-sidebar-demo=sync-notice, on a device in a group: waits up to four minutes for a notice,
// logs its title, then answers it with --lb-sync-answer: "mine", or "remove", which must open
// Settings → Sync's Devices saying what was removed.
void RunSyncNoticeDemo(BrowserWindowInterface* browser);
inline constexpr char kSyncDemoAnswerSwitch[] = "lb-sync-answer";

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SYNC_SYNC_NOTICE_DIALOG_H_
