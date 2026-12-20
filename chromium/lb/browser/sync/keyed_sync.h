// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_KEYED_SYNC_H_
#define LB_BROWSER_SYNC_KEYED_SYNC_H_

#include <map>
#include <memory>
#include <string>

#include "base/functional/callback.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/scoped_observation.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/values.h"
#include "chrome/browser/profiles/profile_manager_observer.h"
#include "chrome/browser/profiles/profile_observer.h"
#include "lb/browser/sync/sync_data.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/sync/sync_start.h"

class Profile;
class ProfileManager;

namespace lb {

// One profile's data of a kind kept as one record per key (lb-core's sync/keyed.rs: autofill
// addresses, history visits, the extensions list), mirrored both ways while its switch is on
// (sync_data.h). A subclass reads and writes its model; this class decides what goes up and what
// comes here, as lb-core's keyed::plan and keyed::changed say:
//
// - Each time sync starts for the profile, the records' items come here and only the profile's
//   other items go up.
// - After that, an item changed here goes up a moment later (`export_after`), only what changed
//   since it last went up or came down; one removed here has its record deleted; one changed on
//   another device comes here, and one removed there is removed here.
//
// UI thread only.
class KeyedMirror : public SyncObserver, public ProfileObserver {
 public:
  KeyedMirror(Profile* profile,
              const char* kind,
              SyncData data,
              base::TimeDelta export_after,
              base::OnceCallback<void(Profile*)> gone);
  ~KeyedMirror() override;

 protected:
  Profile* profile() const { return profile_; }
  // While records are being applied: model changes then are the mirror's own.
  bool applying() const { return applying_; }

  // Calls for the subclass: its model loaded (or its state changed), and its items changed.
  void Sync();
  void Changed();

  // The subclass's model: whether it has loaded, its items now (key to value), and setting or
  // removing one.
  virtual bool Loaded() const = 0;
  virtual base::DictValue Local() = 0;
  virtual void Set(const std::string& key, const base::Value& value) = 0;
  virtual void Remove(const std::string& key) = 0;
  // Sets `items`, all the records change here at once, one by one with Set. For a subclass whose
  // items depend on one another.
  virtual void SetAll(const base::DictValue& items);
  // Sync's state or the switches changed, before the mirror looks at them again.
  virtual void StateChanged() {}
  // Before the subclass's model goes (its KeyedService shutdown): no more calls into it.
  void ModelGone();

 private:
  // SyncObserver:
  void OnSyncStateChanged() override;
  void OnSyncRecordsChanged() override;
  // ProfileObserver:
  void OnProfileWillBeDestroyed(Profile*) override;

  bool Ready() const;
  bool TakeNewScope();
  std::string LocalJson();
  std::string NodesOf(const std::string& items_json) const;
  void Export();
  void Apply();
  // The records under profile id `asked`.
  void OnTarget(const std::string& asked, bool meeting, std::string json);

  const raw_ptr<Profile> profile_;
  const char* const kind_;
  const SyncData data_;
  const base::TimeDelta export_after_;
  base::OnceCallback<void(Profile*)> gone_;
  SyncScope scope_;
  bool model_gone_ = false;
  SyncStart start_;
  bool meeting_ = false;
  // This first sync takes the group's items in place of this device's (SendsOwnCopy).
  bool replacing_ = false;
  bool applying_ = false;
  // The items as they last went up or came down (keyed::to_json's format).
  std::string known_ = "{}";
  base::OneShotTimer export_timer_;
  base::ScopedObservation<Profile, ProfileObserver> profile_observation_{this};
  base::WeakPtrFactory<KeyedMirror> weak_{this};
};

// One mirror for each loaded profile (not off the record), made by `make` (null: none for that
// profile). UI thread only.
class KeyedMirrors : public ProfileManagerObserver {
 public:
  using Make = base::RepeatingCallback<std::unique_ptr<KeyedMirror>(
      Profile*,
      base::OnceCallback<void(Profile*)> gone)>;
  explicit KeyedMirrors(Make make);
  ~KeyedMirrors() override;

  void Start();

 private:
  // ProfileManagerObserver:
  void OnProfileAdded(Profile* profile) override;
  void OnProfileManagerDestroying() override;

  void Add(Profile* profile);
  void Remove(Profile* profile);

  Make make_;
  bool started_ = false;
  std::map<Profile*, std::unique_ptr<KeyedMirror>> mirrors_;
  base::ScopedObservation<ProfileManager, ProfileManagerObserver> manager_observation_{this};
};

}  // namespace lb

#endif  // LB_BROWSER_SYNC_KEYED_SYNC_H_
