// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SPACES_ARCHIVE_STORE_H_
#define LB_BROWSER_SPACES_ARCHIVE_STORE_H_

#include <string>
#include <vector>

#include "base/time/time.h"
#include "base/values.h"
#include "lb/browser/spaces/space_model.h"
#include "url/gurl.h"

class PrefService;

namespace lb {

// Auto-archive (docs/ux.md §6) on every Chromium platform: the setting, the archive in Local
// State (lb.auto_archive, lb.archive), and archiving a space's saved tabs. The rules (which tabs
// go, how long the archive keeps them, the list's rows) are lb-core's (archive.rs). `local_state`
// has lb_prefs.h's Local State prefs registered. Unit tested in archive_store_unittest.cc.

// How long an unused today tab stays: lb-core's AutoArchive values, in Settings' order.
enum class AutoArchive { kDay = 0, kWeek = 1, kMonth = 2, kNever = 3 };

AutoArchive GetAutoArchive(const PrefService& local_state);
void SetAutoArchive(PrefService& local_state, AutoArchive setting);

// The question "Tidy up unused tabs?" (docs/ux.md §12), once per browser by lb-core's
// setting_question rule: not in a private window, and never tied to the first run, so the first
// window after the update that brought auto-archive asks it as a new install does.
// MarkAutoArchiveAsked records it as asked (lb.auto_archive_asked), whatever the answer.
bool ShouldAskAutoArchive(const PrefService& local_state, bool off_the_record);
void MarkAutoArchiveAsked(PrefService& local_state);
// The setting archiving goes by: kNever until the question was answered (docs/ux.md §12: asked,
// never assumed), the setting from then on. Every archive pass reads it, not GetAutoArchive.
AutoArchive AutoArchiveInEffect(const PrefService& local_state);

// A tab in the archive.
struct ArchivedTab {
  // The tab's sync id (or a new one): the archive's key for it.
  std::string id;
  GURL url;
  std::u16string title;
  std::u16string name;  // the user's name for the tab; empty for none
  std::string space;
  // The group it was archived with; empty for none.
  std::string group_id;
  std::u16string group_title;
  int group_color = 0;  // tab_groups::TabGroupColorId
  base::Time archived;
  // The directory of the profile it was archived in, or that sync brought it for: whose it is once
  // its space isn't here (IsArchivedTabOf). Empty for one an older version archived, until its
  // space is deleted (RemoveSpace). Only this device's: sync's items leave it out.
  std::string profile;

  friend bool operator==(const ArchivedTab&, const ArchivedTab&) = default;

  // The title it is listed with: its name, else the page's title, else its link.
  std::u16string DisplayTitle() const;
};

// The archive, newest first, without what is no longer kept at `now` (30 days).
std::vector<ArchivedTab> ReadArchive(const PrefService& local_state, base::Time now);
// Replaces the archive (sync's copy coming down), as ReadArchive gives it back.
void WriteArchive(PrefService& local_state, const std::vector<ArchivedTab>& archive);
// Adds `tabs` at the top, dropping what is no longer kept at `now`.
void AddToArchive(PrefService& local_state, const std::vector<ArchivedTab>& tabs, base::Time now);
// Removes the tabs with `ids` (restored or removed), and everything for ClearArchive.
void RemoveFromArchive(PrefService& local_state, const std::vector<std::string>& ids);
void ClearArchive(PrefService& local_state);

// The archive as sync's items (lb-core's archive::to_items: tab id to value), and back, newest
// first; an item lb-core can't read is left out.
base::DictValue ArchiveItems(const std::vector<ArchivedTab>& archive);
std::vector<ArchivedTab> ArchiveFromItems(const base::DictValue& items);

// The archive as the sync of the profile in directory `profile` sees it (archive_sync.h): the
// items of its tabs kept at `now` (IsArchivedTabOf), and setting the items its records bring, but
// for those it doesn't take (TakesSyncedTab). Nothing is written when nothing changes.
base::DictValue ArchiveItemsOf(const PrefService& local_state, const std::string& profile,
                               base::Time now);
void SetArchiveItems(PrefService& local_state, const std::string& profile,
                     const base::DictValue& items, base::Time now);

// A row of the Archived tabs list: a tab, or a group's tabs archived together (indexes into the
// archive given), and how many days before today (local time) it was archived.
struct ArchiveRow {
  std::vector<size_t> tabs;
  int days_ago = 0;
};
std::vector<ArchiveRow> ArchiveRows(const std::vector<ArchivedTab>& archive, base::Time now);

// A today tab as auto-archive sees it.
struct TodayTabUse {
  std::string group_id;  // empty for none
  base::Time last_used;  // null if not known yet
  bool in_use = false;   // shown, in a split view with the shown tab, or playing audio
};
// Which of a space's today tabs go to the archive at `now`: a group goes whole.
std::vector<bool> TodayTabsToArchive(const std::vector<TodayTabUse>& tabs, base::Time now,
                                     AutoArchive setting);
// Archive Now (phones): every today tab not in use goes at once, a group only whole.
std::vector<bool> TodayTabsToArchiveNow(const std::vector<TodayTabUse>& tabs);

// `tab` of space `space` as archived at `now` by the profile in directory `profile`: its sync id,
// or a new one if it has none. The window's own profile: sync may have deleted the space meanwhile.
ArchivedTab ArchivedTabOf(const SavedTab& tab, const std::string& space,
                          const std::string& profile, base::Time now);
// The saved tabs archived tabs come back as: today tabs, waking at their links, each group's in
// one group again. Each gets a new sync id and each group a new id: the archived tab's record
// was deleted when it went from the today tabs and again when it left the archive, and a deleted
// record never comes back, so reusing its id would make the restored tab vanish at the next
// sync.
std::vector<SavedTab> RestoredTabsOf(const std::vector<ArchivedTab>& tabs);
// One tab's (RestoredTabsOf of it alone).
SavedTab RestoredTabOf(const ArchivedTab& tab);

// Archives the today tabs of space `space_id`'s saved tabs that are due at `now`, for a space no
// window shows (a shown space's tabs are archived by its window), by AutoArchiveInEffect. A saved
// today tab with no last use yet gets `now`, and counts from then. Returns how many went.
size_t ArchiveSavedTabs(PrefService& local_state, const std::string& space_id, base::Time now);
// Archive Now for such a space: all its today tabs go, as none is in use. Returns how many went.
// Neither takes a blank tab.
size_t ArchiveSavedTabsNow(PrefService& local_state, const std::string& space_id, base::Time now);

}  // namespace lb

#endif  // LB_BROWSER_SPACES_ARCHIVE_STORE_H_
