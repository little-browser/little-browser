// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SENT_TABS_H_
#define LB_BROWSER_SYNC_SENT_TABS_H_

#include <string>
#include <vector>

#include "lb/browser/sync/sync_service.h"

namespace lb {

// Send to device (docs/ux.md section 15, docs/design.md section 8.3): a page sent to another
// device of the group is a sent_tab record addressed to it (lb-core's sync/sent.rs), whatever
// either device's switches. The device it is for opens it when it next syncs and deletes the
// record. This keeps the group's other devices at hand for the menus that offer them, and hands
// each page that arrives to the platform's shell. Every Chromium platform runs it; each shell
// adds its menus and opens the pages. UI thread only.

// A device of the group a page can be sent to.
struct SendTarget {
  std::string id;
  std::string name;
};

// What opens the pages other devices send: a platform's windows.
class SentTabsShell {
 public:
  virtual ~SentTabsShell() = default;
  // A page sent to this device: if a tab here mirrors the one it was sent from (its sync id is
  // `tab.tab`) and shows that page, only the "From ‹device›" notice shows (SentFromNotice),
  // bringing that tab up; otherwise it opens as a background today tab in its space (`tab.space`,
  // else the shown one) with the notice, which brings the new tab up.
  virtual void OpenSentTab(const SyncSentTab& tab) = 0;
};

// Sets the shell, or clears it with null; the pages that arrived while there was none open then.
void SetSentTabsShell(SentTabsShell* shell);

// The group's other devices, by name, as the last check left them: what Send to device offers.
// Empty while sync is off.
std::vector<SendTarget> SendTargets();

// Sends `page` to the device `device_id`; it goes up with a check a few seconds later.
void SendTab(const std::string& device_id, const SyncSentTab& page);

// Starts with sync (sync_service.cc). Safe to call more than once.
void StartSentTabs();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SENT_TABS_H_
