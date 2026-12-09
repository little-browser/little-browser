// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_MIRROR_RULES_H_
#define LB_BROWSER_SYNC_MIRROR_RULES_H_

#include <map>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <vector>

#include "base/time/time.h"
#include "base/values.h"

namespace lb {

// What the mirrors of kinds kept by key (keyed_sync.h) keep around their models, which answer
// later than the mirror asks: Chromium's history, addresses and extensions. Plain code, unit
// tested in mirror_rules_unittest.cc.

// The keys added here since the items last went up or came down (`known_json`, an object of
// key to value, as keyed::to_json gives it): `local`'s keys `known_json` doesn't have. Each is a
// re-creation if its record was deleted before, here or on another device (an extension
// installed again after another computer removed it), so the mirror revives it before it goes
// up (SyncService::Revive); otherwise the delete would win and remove it again.
std::vector<std::string> AddedKeys(std::string_view known_json, std::string_view local_json);

// The visits the history mirror has (history_sync.cc): those last read from HistoryService, with
// the ones it set or removed since. A read that started before one of its own changes doesn't
// have it (the history database answers later), so it is read again rather than taken.
class HistoryVisits {
 public:
  HistoryVisits();
  HistoryVisits(const HistoryVisits&) = delete;
  HistoryVisits& operator=(const HistoryVisits&) = delete;
  ~HistoryVisits();

  const base::DictValue& visits() const { return visits_; }
  bool loaded() const { return loaded_; }
  // Read again from scratch (history turned on again).
  void Unload() { loaded_ = false; }

  // A read starts: what Read takes back with its answer.
  int ReadStarted() const { return edits_; }
  // A read's visits: false, and nothing taken, when the mirror set or removed a visit since it
  // started (read again).
  bool Read(int started, base::DictValue visits);

  // The mirror sets a visit from the records: true when it is new here, so a visit is added;
  // false for one here already, whose title only may have changed (adding it again would make a
  // second visit).
  bool Set(const std::string& key, base::Value value);
  void Remove(const std::string& key);

 private:
  base::DictValue visits_;
  bool loaded_ = false;
  int edits_ = 0;
};

// Items the mirror set or removed in a model that applies them later (Chromium's addresses, saved
// in a database first). Until the model has each, or for at most kHeldFor, the mirror's view of
// the model shows it as applied, so the change notice that follows isn't taken for an edit made
// here (it would go up with a newer stamp and undo edits made meanwhile on other devices).
class AppliedItems {
 public:
  static constexpr base::TimeDelta kHeldFor = base::Seconds(30);

  AppliedItems();
  AppliedItems(const AppliedItems&) = delete;
  AppliedItems& operator=(const AppliedItems&) = delete;
  ~AppliedItems();

  // `value` as the model will give it back once it has it.
  void Set(const std::string& key, base::Value value, base::Time now);
  void Removed(const std::string& key, base::Time now);
  // The model's items now (`model`) with what is on its way; what the model has, or held too
  // long, is forgotten.
  base::DictValue Overlay(base::DictValue model, base::Time now);
  bool empty() const { return items_.empty(); }

 private:
  struct Item {
    // None for a removed one.
    std::optional<base::Value> value;
    base::Time at;
  };
  std::map<std::string, Item> items_;
};

// The extensions the extension mirror (extension_sync.cc) installs from other devices: being
// installed, and those whose install failed (the store couldn't be reached, say). Both stay on
// the list as if installed, so their records aren't deleted (every other device would remove the
// extension); a failed one is tried again later.
class ExtensionInstalls {
 public:
  ExtensionInstalls();
  ExtensionInstalls(const ExtensionInstalls&) = delete;
  ExtensionInstalls& operator=(const ExtensionInstalls&) = delete;
  ~ExtensionInstalls();

  // Installing `id` starts (again, for a failed one); false while it is being installed.
  bool Start(const std::string& id, const std::string& name);
  // Its install ended: failed ones are kept for TakeFailed.
  void Ended(const std::string& id, bool installed);
  // It is installed (Chromium says so), or its record went: nothing more to do for it.
  void Forget(const std::string& id);

  bool Has(const std::string& id) const { return listed_.contains(id); }
  // The ids listed besides the installed extensions, with their names.
  const std::map<std::string, std::string>& listed() const { return listed_; }
  // The failed ones, to try again; they stay listed.
  std::map<std::string, std::string> TakeFailed();
  bool has_failed() const { return !failed_.empty(); }

 private:
  std::map<std::string, std::string> listed_;
  std::set<std::string> installing_;
  std::map<std::string, std::string> failed_;
};

}  // namespace lb

#endif  // LB_BROWSER_SYNC_MIRROR_RULES_H_
