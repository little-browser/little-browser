// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_ARCHIVE_ARCHIVED_TABS_DIALOG_H_
#define LB_BROWSER_UI_VIEWS_ARCHIVE_ARCHIVED_TABS_DIALOG_H_

#include <cstddef>
#include <string>

#include "base/functional/callback_forward.h"

class BrowserWindowInterface;

namespace lb {

// The Archived tabs list (docs/ux.md §6, Auto-archive), over `browser`'s window: the archive by
// day, newest first, a row for each tab or group archived together. Clicking a row restores it
// into its space in this window and closes the list; its ✕ removes it; Clear archive empties it.
// It follows the archive as it changes (sync, another window).
void ShowArchivedTabs(BrowserWindowInterface* browser);

// --lb-sidebar-demo=archive: the open list's row titles, top to bottom ("" when closed), and
// clicking row `row` (false if there is none).
std::u16string ArchivedTabsRowsForDemo();
bool ClickArchivedRowForDemo(size_t row);

// --lb-sidebar-demo=archive: with the setting at 7 days, today tabs last used 8 days ago (one
// alone, a group of two) and a saved-only space's go to the archive while one used yesterday
// stays; the list shows them, the group as one row; clicking that row brings the group back
// whole, and the next pass leaves it. Logs PASS or FAIL.
void RunArchiveDemo(BrowserWindowInterface* browser);

// First run's auto-archive question (docs/ux.md §12), once per browser, between the search engine
// and password manager questions: how long unused tabs stay, the default chosen. `done` runs once it is answered or
// skipped, or at once when it was asked before or can't be asked now.
void MaybeShowAutoArchiveChoice(BrowserWindowInterface* browser, base::OnceClosure done);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_ARCHIVE_ARCHIVED_TABS_DIALOG_H_
