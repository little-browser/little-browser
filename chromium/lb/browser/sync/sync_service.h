// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_SERVICE_H_
#define LB_BROWSER_SYNC_SYNC_SERVICE_H_

#include <cstdint>
#include <optional>
#include <string>
#include <vector>

#include "base/functional/callback.h"
#include "base/functional/callback_helpers.h"
#include "base/no_destructor.h"
#include "base/observer_list_types.h"
#include "base/time/time.h"
#include "lb/browser/sync/sync_data.h"
#include "lb/browser/sync/sync_news.h"
#include "lb/browser/sync/sync_rules.h"
#include "lb/browser/unlock/device_unlock.h"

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

// The sync store's address: Little Browser's, or the demos' (--lb-sync-store).
std::string SyncStoreUrl();

// This device's platform as its device record names it: "macos", "linux", "windows" or
// "android".
const char* SyncPlatformName();

class SyncObserver : public base::CheckedObserver {
 public:
  // Sync was turned on or off, a check ended, or this device was removed or its group is gone.
  virtual void OnSyncStateChanged() {}
  // Records came from other devices: the models update from them.
  virtual void OnSyncRecordsChanged() {}
  // A running check got further (SyncService::status): Settings → Sync's status card updates.
  virtual void OnSyncProgress() {}
};

// Settings → Sync's status card (docs/ux.md section 15; lb-core's sync::status): its look, the
// line under the headline, and its bar. Android's Sync.java has the same numbers.
struct SyncStatusCard {
  enum class Look {
    kUpToDate = 0,  // "Up to date", with a tick
    kSyncing = 1,   // "Syncing…", with a spinner
    kProblem = 2,   // what's wrong, with a warning sign
  };
  enum class Line {
    kLastSynced = 0,    // "Last synced 5 minutes ago"
    kNotSyncedYet = 1,  // the first check is on its way
    kConnecting = 2,    // "Checking for changes"
    kReceiving = 3,     // "Getting changes from your other devices · `done` of `total`"
    kSending = 4,       // "Sending this device's changes"
    kFinishing = 5,     // "Finishing"
    kUnreachable = 6,   // the servers can't be reached
    kFull = 7,          // no room left on the servers
  };
  static constexpr int kNoBar = -1;
  static constexpr int kMovingBar = -2;

  Look look = Look::kUpToDate;
  Line line = Line::kLastSynced;
  // The bar's fill in percent, or kNoBar, or kMovingBar.
  int percent = kNoBar;
  // The first sync since joining, restoring or turning on: browsing can go on meanwhile.
  bool first = false;
  uint32_t done = 0;
  uint32_t total = 0;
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
  // How the group's last check ended: through, without reaching the store, or with no room
  // there for this device's changes, which wait here.
  SyncCheckNote last_check() const { return last_check_; }
  // What Settings → Sync's status card shows now: the running check's progress, or how the last
  // one ended. Observers hear of each step through OnSyncProgress.
  SyncStatusCard status() const;

  // Starts a new group on the sync store for this device (Settings → Sync → Turn on sync).
  void TurnOn(const std::string& device_name);
  // Checks now (opening, Settings → Sync).
  void CheckNow();
  // A window of the browser came to the front: checks now, unless one runs or ended moments ago
  // (lb-core's schedule::check_on_front).
  void CameToFront();
  // Turns sync off on this device (docs/ux.md section 15): it keeps everything, marks itself as
  // left, takes its token off the store (on the group's last device that deletes the group) and
  // forgets the group. On a removed device it only forgets the group.
  void TurnOff();
  // Removes another device: its token goes from the store, and the next check starts a new epoch
  // without it. The group's recovery phrase ends.
  void RemoveDevice(const std::string& id);
  // Removes the device a notice is about: nothing if it left meanwhile, when the phrase the group
  // has may be newer than the notice.
  void RemoveToldDevice(const std::string& id);
  // Names a device of the group, this one or another ("My work laptop"): every device shows the
  // name once it has synced. `done` gets whether it changed (not for a name that is empty once
  // cleaned, nor a device not in the group). CleanDeviceName: a name as typed, as it would be kept,
  // "" for none.
  void RenameDevice(const std::string& id,
                    const std::string& name,
                    base::OnceCallback<void(bool)> done);
  static std::string CleanDeviceName(const std::string& name);

  // Adding a device (docs/design.md section 8.6, docs/ux.md "Adding a device"), while sync is
  // on: `on_code` gets the 8 digits for the new device's user to type ("1234 5678"; a later call
  // replaces them), and `on_hello` the new device's name and platform once it typed them.
  // ApproveAddingDevice lets it in, once this device was unlocked. `done` gets how adding ended:
  // kAdded, or kWrongCode, kExpired (10 minutes), kUnreachable, kRefused, kOutdated.
  // CancelAddingDevice stops it (`done` isn't called); starting again replaces it with a new code.
  void StartAddingDevice(base::RepeatingCallback<void(std::string)> on_code,
                         base::OnceCallback<void(std::string, std::string)> on_hello,
                         base::OnceCallback<void(SyncJoinResult)> done);
  void ApproveAddingDevice(UnlockProof proof);
  void CancelAddingDevice();

  // Joining a group by typing the 8 digits a device of the group shows (docs/design.md section
  // 8.6), as a new device named `device_name`, while sync is off here, through this device's sync
  // store: it answers the code and waits, for up to the code's 10 minutes, for the device that
  // showed it to say yes. Once joined, sync is on, and everything the group has arrives with the
  // first check. While sync is on here, it is refused (kRefused): this device already syncs.
  // `done` gets how it ended: kJoined, kNotACode (not 8 digits), kWrongCode, kExpired,
  // kUnreachable or kRefused. Joining and restoring take this device's unlock, as this device's
  // data goes to the group.
  void JoinWithCode(UnlockProof proof,
                    const std::string& digits,
                    const std::string& device_name,
                    base::OnceCallback<void(SyncJoinResult)> done);
  // Restoring a group from its recovery phrase (docs/design.md section 8.7), as typed: 24 words,
  // each whole or by its first four letters. While sync is off here, as a new device named
  // `device_name`, through this device's sync store: `done` gets kJoined, kNotACode (the words
  // aren't a phrase), kRefused (the phrase opens no group there: it was replaced or removed, or
  // ended with a device's removal) or kUnreachable. CancelJoin stops it.
  void RestoreWithPhrase(UnlockProof proof,
                         const std::string& words,
                         const std::string& device_name,
                         base::OnceCallback<void(SyncJoinResult)> done);
  // Stops waiting: `done` isn't called, and SetReplaceOnJoin's answer goes. A yes that already
  // came still counts: sync is on then.
  void CancelJoin();

  // What a joining device does with what it already has (lb-core's sync/own_copy.rs, docs/ux.md
  // "Joining"). AsksAboutOwnData: whether it has any of its own (more profiles or spaces than a
  // new browser, bookmarks, pinned tabs, an archive), so joining asks first. SetReplaceOnJoin:
  // the answer, taken by the next JoinWithCode that starts and holding for it only:
  // replace this device's copy with the group's (true), or keep it and add it (false, as when
  // nothing was asked). Restoring from a recovery phrase always keeps it.
  bool AsksAboutOwnData() const;
  void SetReplaceOnJoin(bool replace);
  // For the mirrors, after a join that replaces, or being away for over a year: whether `mirror`
  // (its kinds and scope) of profile `profile_id` ("" for a mirror of every profile), and of space
  // `space_id` ("" for one of no space), sends this device's copy up at its first sync, or takes
  // the group's in its place; that is until it says it did (TookGroupsCopy). Always true otherwise.
  bool SendsOwnCopy(const std::string& mirror,
                    const std::string& profile_id,
                    const std::string& space_id = std::string()) const;
  void TookGroupsCopy(const std::string& mirror);
  // Profile sync met the group's profiles (`target_json`, the profile mirror's target); a device
  // replacing its copy keeps its other profiles whole. And this device's spaces then: one made
  // later is new, and sends its tabs up.
  void MetGroupProfiles(const std::string& target_json);
  void MetGroupSpaces(const std::vector<std::string>& space_ids);
  // Whether the group had profile `profile_id` when this device began to replace its copy.
  bool GroupHadProfile(const std::string& profile_id) const;

  // The group's recovery phrase, made on any of its devices, if it has one. By the time `done`
  // runs, HasPendingRecoveryPhrase counts no words of one that is no longer the group's: a page
  // asks this before it offers them.
  void RecoveryPhrase(base::OnceCallback<void(std::optional<SyncPhraseInfo>)> done);
  // Makes the group's recovery phrase, or a new one that replaces it, while sync is on: its
  // token goes on the store, then the group's next epoch is sealed to it and the old phrase's
  // token comes off. `done` gets the 24 words to show, or none when the group has no new phrase:
  // the store couldn't be reached or refused, or the group's record of its phrase can't be
  // replaced. Right after Turn on sync, it waits for the first check.
  // The words are kept (PendingRecoveryPhrase) until a page says it showed them.
  void MakeRecoveryPhrase(UnlockProof proof,
                          base::OnceCallback<void(std::vector<std::string>)> done);
  // Whether there are words of the last phrase made that no page has shown yet (one closed while it
  // was being made), and those words, for an unlock of their own: the page offers them when it opens
  // again, since the old phrase stopped working. The group's phrase is looked at once more first:
  // `done` gets none when theirs has ended. RecoveryPhraseShown: a page showed them.
  bool HasPendingRecoveryPhrase() const;
  void PendingRecoveryPhrase(UnlockProof proof,
                             base::OnceCallback<void(std::vector<std::string>)> done);
  void RecoveryPhraseShown();
  // Removes the group's phrase: its token comes off the store, and the next epoch isn't sealed
  // to it. With a `key`, only when the group's is still that one: `done` gets whether it was.
  void RemoveRecoveryPhrase(const std::string& key = std::string(),
                            base::OnceCallback<void(bool)> done = base::DoNothing());

  // The notice this device's user is due (sync_news.h), about the phrase or a device that came from
  // another device: kNone for none, and until this run's first check has read what the group has
  // now. The shell asks after each check, and shows it; while one shows, it asks instead whether
  // that is still due (IsStillNews), and closes it once it isn't. Then: "It was me", which is for
  // good; or closed without an answer, until the browser starts again.
  void NextNotice(base::OnceCallback<void(SyncNotice)> done);
  void IsNoticeDue(const SyncNotice& notice, base::OnceCallback<void(bool)> done);
  void NoticeAnswered(const SyncNotice& notice);
  void NoticePutOff(const SyncNotice& notice);

  // A local edit of a record's field (`value_json`: the field's JSON value).
  void Edit(const std::string& id,
            const std::string& kind,
            const std::string& field,
            const std::string& value_json);
  void DeleteRecord(const std::string& id, const std::string& kind);
  void DeleteRecords(std::vector<std::string> ids, const std::string& kind);
  // Records of a kind kept by key made again here after they were deleted (on any device): they
  // come back. Nothing for one that isn't deleted. Called before the items go up.
  void Revive(std::vector<std::string> ids, const std::string& kind);
  // The live records of `kind` as JSON (see core_bridge/sync.rs `records_json`).
  void RecordsJson(const std::string& kind, base::OnceCallback<void(std::string)> done);
  void Devices(base::OnceCallback<void(std::vector<SyncDeviceInfo>)> done);
  // Sends a page to the group's device `to` (Send to device, sent_tabs.h); `page.from` is
  // unused. Nothing goes when `to` isn't another device of the group.
  void SendTab(const std::string& to, const SyncSentTab& page);
  // The pages sent to this device, oldest first, taking them: their records are deleted.
  void TakeSentTabs(base::OnceCallback<void(std::vector<SyncSentTab>)> done);

  // A platform tree's report (core_bridge/sync.rs `mirror_local`), and the tree the records
  // describe (`mirror_target`). `kinds` is comma-separated; the scope is the records whose
  // `scope_field` is the JSON value `scope_value_json`. A report is the whole tree after a change
  // here, or, `applied`, after the shell applied a target (docs/design.md §8.3, Mirrors). A target
  // always has what the scope's last change report sent up: one worked out before that is asked
  // for again (MirrorTargets).
  void MirrorLocal(const std::string& kinds,
                   const std::string& scope_field,
                   const std::string& scope_value_json,
                   const std::string& nodes_json,
                   bool applied = false);
  // The mirror's base (`mirror_base`): its nodes, or "null" before its first report.
  void MirrorBase(const std::string& kinds,
                  const std::string& scope_field,
                  const std::string& scope_value_json,
                  base::OnceCallback<void(std::string)> done);
  // Drops the mirror's base: the model isn't the one it is of (the file it is in was lost or
  // reset), so it meets the group again, deleting nothing there.
  void ForgetBase(const std::string& kinds,
                  const std::string& scope_field,
                  const std::string& scope_value_json);
  // A space's tabs reported (`mirror_tabs`), both parts at once, with their saved sync ids;
  // `others` the sync ids of the device's other tabs: a part that doesn't sync, and other spaces'.
  // `done` gets them with their ids. And the tabs the records describe (`tabs_target`), asked
  // again when worked out before the tabs' last report went up.
  void MirrorTabs(const std::string& space,
                  SyncSpaceTabs tabs,
                  std::vector<std::string> others,
                  bool applied,
                  base::OnceCallback<void(SyncSpaceTabs)> done);
  void TabsTarget(const std::string& space, base::OnceCallback<void(SyncSpaceTabs)> done);
  // Deleted profiles (docs/design.md §8.3, Profiles): those this device hasn't confirmed yet, its
  // confirmation that it no longer has one, and keeping one under its derived new id (`done`
  // gets it; "" for none).
  void UnconfirmedProfiles(base::OnceCallback<void(std::vector<std::string>)> done);
  void ConfirmProfileGone(const std::string& id);
  void RenewProfile(const std::string& id, base::OnceCallback<void(std::string)> done);
  // The id each of this device's profiles (ids and names, in order) takes on meeting the group's
  // (`meet_profiles`), to save with the profile at once.
  void MeetProfiles(std::vector<std::string> ids,
                    std::vector<std::string> names,
                    base::OnceCallback<void(std::vector<std::string>)> done);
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
                      int asked_group,
                      base::OnceCallback<void(std::string)> done,
                      std::string json);

  void OnTabsTarget(const std::string& space,
                    int asked,
                    int asked_group,
                    base::OnceCallback<void(SyncSpaceTabs)> done,
                    SyncSpaceTabs tabs);

  SyncState state_ = SyncState::kOff;
  bool has_read_ = false;
  bool profiles_matched_ = false;
  SyncCheckNote last_check_ = SyncCheckNote::kNone;
  // How far the running check has got (lb-core's driver::Progress); idle between checks.
  uint8_t stage_ = 0;
  uint32_t stage_done_ = 0;
  uint32_t stage_total_ = 0;
  bool started_ = false;
  // SetReplaceOnJoin's answer, until the next join starts.
  JoinReplace replace_on_join_;
};

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_SERVICE_H_
