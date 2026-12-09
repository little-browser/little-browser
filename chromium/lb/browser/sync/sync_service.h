// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_SERVICE_H_
#define LB_BROWSER_SYNC_SYNC_SERVICE_H_

#include <cstdint>
#include <optional>
#include <string>
#include <vector>

#include "base/functional/callback_forward.h"
#include "base/no_destructor.h"
#include "base/observer_list_types.h"
#include "base/time/time.h"
#include "lb/browser/sync/sync_data.h"

namespace lb {

// Little Browser sync (docs/design.md section 8), browser-wide: one group covers every profile.
// lb-core decides everything (core/lb-core/src/sync, through lb/core_bridge/sync.rs); this
// service keeps its state and runs its checks of the sync store. The session lives on a
// background sequence, which also writes its files; the network requests go out from the UI
// thread. UI thread only.
//
// On disk, under <user data>/Sync: `state.json`, the session's state (no secrets), and
// `secrets`, the device key, store token and epoch keys, encrypted with Chromium's OS crypt (the
// keychain's key on macOS).

// Starts sync at browser startup when it is on (chromium/patches/sync-start.patch). Safe to call
// more than once.
void StartSync();

// The sync store's address: Little Browser's, or the one in Local State `lb.sync_store_url`.
std::string SyncStoreUrl();

// This device's platform as its device record names it: "macos", "linux", "windows" or
// "android".
const char* SyncPlatformName();

class SyncObserver : public base::CheckedObserver {
 public:
  // Sync was turned on or off, a check ended, or this device was removed.
  virtual void OnSyncStateChanged() {}
  // Records came from other devices: the models update from them.
  virtual void OnSyncRecordsChanged() {}
};

enum class SyncState {
  kOff,
  kLoading,
  kOn,
  // Another device removed this one: sync stopped, and the data stays.
  kRemoved,
};

// How joining a group, or letting a new device in, ended. Android's Sync.java has the same
// numbers.
enum class SyncJoinResult {
  kJoined = 0,
  // Not a code this device can use.
  kNotACode = 1,
  // The code stopped working (10 minutes) before the other device said yes, or it said no.
  kExpired = 2,
  // The sync store couldn't be reached.
  kUnreachable = 3,
  // The sync store refused, or sync is on here already (joining) or off (adding a device).
  kRefused = 4,
  // The device this one let in is in the group.
  kAdded = 5,
  // A typed code that no device shows, or not the one it shows.
  kWrongCode = 7,
};

struct SyncDeviceInfo {
  std::string id;
  std::string name;
  std::string platform;
  bool this_device = false;
  std::optional<int64_t> last_synced_ms;
  bool inactive = false;
  bool wrong_clock = false;
};

// A page another device sent to this one (sent_tabs.h), or one to send: its sender's name (when
// received), link, title, the space it was sent from and the tab's sync id ("" for none).
struct SyncSentTab {
  std::string from;
  std::string url;
  std::string title;
  std::string space;
  std::string tab;
};

class SyncService {
 public:
  static SyncService& Get();

  SyncState state() const { return state_; }
  // Whether this device has read the group's files since it joined or started it, so the records
  // have what the group had (lb-core's Driver::has_read).
  bool has_read() const { return has_read_; }
  // Whether the mirrors run: sync is on and this device's profiles met the group's
  // (profile_sync.h), so the `profile` ids their records name are the group's.
  bool ready() const { return state_ == SyncState::kOn && profiles_matched_; }
  // Whether `data`'s mirror runs: sync is ready and this device syncs that kind.
  bool ready(SyncData data) const { return ready() && Syncs(data); }

  // Whether this device syncs `data` (Settings → Sync's switches), and turning it on or off: the
  // mirrors hear of it as of a change of state, and a check follows.
  bool Syncs(SyncData data) const;
  void SetSyncs(SyncData data, bool on);
  // When this device last synced (sync_data.h): null before its first check that reached the
  // route, and while sync is off.
  base::Time last_synced() const;
  // Profile sync says this device's profiles met the group's; observers hear of it as a state
  // change. Leaving kOn unsets it.
  void SetProfilesMatched();
  // When the last check ended without reaching the store.
  bool unreachable() const { return unreachable_; }

  // Starts a new group on the sync store for this device (Settings → Sync → Turn on sync).
  void TurnOn(const std::string& device_name);
  // Checks now (opening, coming to the front).
  void CheckNow();
  // Turns sync off on this device (docs/ux.md section 15): it keeps everything, marks itself as
  // left, takes its token off the store (on the group's last device that deletes the group) and
  // forgets the group. On a removed device it only forgets the group.
  void TurnOff();
  // Removes another device: its token goes from the store, and the next check starts a new epoch
  // without it.
  void RemoveDevice(const std::string& id);
  // Names a device of the group, this one or another ("My work laptop"): every device shows the
  // name once it has synced. `done` gets whether it changed (not for a name that is empty once
  // cleaned, nor a device not in the group). CleanDeviceName: a name as typed, as it would be kept,
  // "" for none.
  void RenameDevice(const std::string& id,
                    const std::string& name,
                    base::OnceCallback<void(bool)> done);
  static std::string CleanDeviceName(const std::string& name);

  // Adding a device (docs/design.md section 8.6, docs/ux.md "Adding a device"), while sync is
  // on: two codes show at once, by lb-core's add_device rule. `on_qr` gets the link the QR code
  // holds, for a phone's camera; `on_digits` the 8 digits for another device's user to type
  // ("1234 5678"; a later call replaces them). The first new device to answer either is the one
  // `on_hello` names (its name, and its platform when it scanned the QR code), and the other code
  // stops. ApproveAddingDevice lets it in. `done` gets how adding ended: kAdded, or kWrongCode,
  // kExpired (10 minutes), kUnreachable, kRefused. CancelAddingDevice stops both (`done` isn't
  // called); starting again replaces them with new codes.
  void StartAddingDevice(base::OnceCallback<void(std::string)> on_qr,
                         base::RepeatingCallback<void(std::string)> on_digits,
                         base::OnceCallback<void(std::string, std::string)> on_hello,
                         base::OnceCallback<void(SyncJoinResult)> done);
  void ApproveAddingDevice();
  void CancelAddingDevice();

  // A scanned code's link (docs/design.md section 8.6), shown by a device of a group, joins this
  // device to that group as a new device named `device_name`, while sync is off here: it says
  // hello through the code's sync store and waits, for up to the code's 10 minutes, for the
  // device that showed it to say yes. Once joined, sync is on, the group's store is this device's
  // too, and everything the group has arrives with the first check. While sync is on here, a
  // scanned code is refused (kRefused): this device already syncs.
  //
  // `done` gets how it ended.
  void Join(const std::string& link,
            const std::string& device_name,
            base::OnceCallback<void(SyncJoinResult)> done);
  // Joining a group by typing the 8 digits a device of the group shows, while sync is off here,
  // through this device's sync store: `done` gets how it ended, as Join's, or kWrongCode.
  void JoinWithCode(const std::string& digits,
                    const std::string& device_name,
                    base::OnceCallback<void(SyncJoinResult)> done);
  // Restoring a group from its recovery phrase (docs/design.md section 8.7), as typed: 24 words,
  // each whole or by its first four letters. While sync is off here, as a new device named
  // `device_name`, through this device's sync store: `done` gets kJoined, kNotACode (the words
  // aren't a phrase), kRefused (the phrase opens no group there, or was replaced or removed) or
  // kUnreachable. CancelJoin stops it.
  void RestoreWithPhrase(const std::string& words,
                         const std::string& device_name,
                         base::OnceCallback<void(SyncJoinResult)> done);
  // Stops waiting: `done` isn't called. A yes that already came still counts.
  void CancelJoin();

  // What a joining device does with what it already has (lb-core's sync/own_copy.rs, docs/ux.md
  // "Joining"). AsksAboutOwnData: whether it has any of its own (more profiles or spaces than a
  // new browser, bookmarks, pinned tabs, an archive), so joining asks first. SetReplaceOnJoin:
  // the answer, for the next join that succeeds: replace this device's copy with the group's
  // (true), or keep it and add it (false, as when nothing was asked).
  bool AsksAboutOwnData() const;
  void SetReplaceOnJoin(bool replace);
  // For the mirrors, after a join that replaces: whether `mirror` (its kinds and scope) of
  // profile `profile_id` ("" for a mirror of every profile) sends this device's copy up at its
  // first sync, or takes the group's in its place (once per mirror). Always true otherwise.
  bool SendsOwnCopy(const std::string& mirror, const std::string& profile_id);
  // Profile sync met the group's profiles (`target_json`, the profile mirror's target); a device
  // replacing its copy keeps its other profiles whole.
  void MetGroupProfiles(const std::string& target_json);
  // Whether the group had profile `profile_id` when this device joined to replace its copy.
  bool GroupHadProfile(const std::string& profile_id) const;

  // Whether the group has a recovery phrase, made on any of its devices.
  void HasRecoveryPhrase(base::OnceCallback<void(bool)> done);
  // Makes the group's recovery phrase, or a new one that replaces it, while sync is on: its
  // token goes on the store, then the group's next epoch is sealed to it and the old phrase's
  // token comes off. `done` gets the 24 words to show, or none when the store couldn't be reached
  // or refused (nothing changed then). Right after Turn on sync, it waits for the first check.
  void MakeRecoveryPhrase(base::OnceCallback<void(std::vector<std::string>)> done);
  // Removes the group's phrase: its token comes off the store, and the next epoch isn't sealed
  // to it.
  void RemoveRecoveryPhrase();

  // A local edit of a record's field (`value_json`: the field's JSON value).
  void Edit(const std::string& id,
            const std::string& kind,
            const std::string& field,
            const std::string& value_json);
  void DeleteRecord(const std::string& id, const std::string& kind);
  // The live records of `kind` as JSON (see core_bridge/sync.rs `records_json`).
  void RecordsJson(const std::string& kind, base::OnceCallback<void(std::string)> done);
  void Devices(base::OnceCallback<void(std::vector<SyncDeviceInfo>)> done);
  // Sends a page to the group's device `to` (Send to device, sent_tabs.h); `page.from` is
  // unused. Nothing goes when `to` isn't another device of the group.
  void SendTab(const std::string& to, const SyncSentTab& page);
  // The pages sent to this device, oldest first, taking them: their records are deleted.
  void TakeSentTabs(base::OnceCallback<void(std::vector<SyncSentTab>)> done);

  // A platform tree's adds, moves and edits (core_bridge/sync.rs `mirror_local`), and the tree
  // the records describe (`mirror_target`). `kinds` is comma-separated; the scope is the records
  // whose `scope_field` is the JSON value `scope_value_json`. A target always has what the scope's
  // MirrorLocal last sent up: one worked out before that is asked for again (MirrorTargets).
  void MirrorLocal(const std::string& kinds,
                   const std::string& scope_field,
                   const std::string& scope_value_json,
                   const std::string& nodes_json);
  void MirrorTarget(const std::string& kinds,
                    const std::string& scope_field,
                    const std::string& scope_value_json,
                    base::OnceCallback<void(std::string)> done);

  // The id each of this device's spaces (their ids, names and profiles' sync ids, in order)
  // takes on meeting the group's spaces (core_bridge/sync.rs `space_ids`).
  void SpaceIds(std::vector<std::string> ids,
                std::vector<std::string> names,
                std::vector<std::string> profiles,
                base::OnceCallback<void(std::vector<std::string>)> done);

  void AddObserver(SyncObserver* observer);
  void RemoveObserver(SyncObserver* observer);

  // Starts it (StartSync).
  void Start();

 private:
  friend class base::NoDestructor<SyncService>;
  class Impl;
  SyncService();
  ~SyncService();

  Impl& impl();

  void OnMirrorTarget(const std::string& kinds,
                      const std::string& scope_field,
                      const std::string& scope_value_json,
                      int asked,
                      base::OnceCallback<void(std::string)> done,
                      std::string json);

  SyncState state_ = SyncState::kOff;
  bool has_read_ = false;
  bool profiles_matched_ = false;
  bool unreachable_ = false;
  bool started_ = false;
  // SetReplaceOnJoin's answer, until the next join ends.
  bool replace_on_join_ = false;
};

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_SERVICE_H_
