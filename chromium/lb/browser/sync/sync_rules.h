// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_RULES_H_
#define LB_BROWSER_SYNC_SYNC_RULES_H_

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "base/time/time.h"

namespace lb {

// The decisions SyncService (sync_service.h) makes around lb-core's: its states, the requests it
// sends and the answers it takes, its chain of checks, and the flows of joining a group and of
// letting a device in. Plain code, unit tested in sync_rules_unittest.cc.

// Android's Sync.java has the same numbers.
enum class SyncState {
  kOff = 0,
  kLoading = 1,
  kOn = 2,
  // Another device removed this one: sync stopped, and the data stays.
  kRemoved = 3,
  // Its group is gone from the sync store and this device hadn't reached it for over a year
  // (docs/design.md §8.8): sync stopped, and the data stays.
  kGroupGone = 4,
};

// Whether sync stopped on this device without it turning sync off (removed, or its group gone):
// the data stays, and sync can be turned on again, or a group joined, after it forgets the group.
bool SyncStopped(SyncState state);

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
  // The device to let in has a version that can't sync with this group's: it must be updated first.
  kOutdated = 8,
};

// What a request to the sync store does with a header lb-core gives it.
enum class RequestHeaderUse {
  kSend,
  // Content-Length and Host: the network stack sets them itself (from the body and the address),
  // and refuses a request that sets them.
  kLeave,
  // One the network stack can't send (not a valid name or value, or one it refuses): the request
  // doesn't go, and is answered as unreachable.
  kRefuse,
};
RequestHeaderUse UseOfRequestHeader(std::string_view name, std::string_view value);

// The status an answer from the sync store counts as: 0 (none) without response headers, without
// a body (one cut off, or too big) or after a network error; the response code otherwise.
uint16_t AnswerStatus(bool has_headers, int response_code, bool has_body, int net_error);

// The headers lb-core can take: those whose name and value are UTF-8 (its strings are), in order.
std::vector<std::pair<std::string, std::string>> Utf8Headers(
    std::vector<std::pair<std::string, std::string>> headers);

// How long a request to the sync store may take: it gives up after 2 minutes without a byte going
// up or coming down (a small request with no answer, a stalled link), and after an hour in all,
// so a large snapshot on a slow link still finishes.
class RequestProgress {
 public:
  static constexpr base::TimeDelta kStalledAfter = base::Minutes(2);
  static constexpr base::TimeDelta kAtMost = base::Hours(1);

  explicit RequestProgress(base::TimeTicks start) : start_(start), last_(start) {}
  // Bytes went up or came down (`sent` and `received` so far).
  void Progressed(uint64_t sent, uint64_t received, base::TimeTicks now);
  bool TimedOut(base::TimeTicks now) const;

 private:
  base::TimeTicks start_;
  base::TimeTicks last_;
  uint64_t sent_ = 0;
  uint64_t received_ = 0;
};

// Whether a saved state (state.json) can go to lb-core: UTF-8, as its strings are. Another file
// is a load error.
bool LoadableSyncState(std::string_view state);

// What sync does once its saved group loaded.
enum class LoadedStep {
  // It is on, and checks.
  kSync,
  // The browser quit while sync was being turned off: it is on, and its first check goes on with
  // that.
  kTurnOff,
  // The group was found gone: it stays stopped across restarts.
  kStop,
  // The group was found gone while sync was being turned off: nothing is left to do but forget it.
  kForget,
};
LoadedStep LoadedStepFor(bool group_gone, bool turning_off);

// The state a check that stops sync (`stopped`: removed, or its group gone) leaves: none when sync
// was being turned off meanwhile, as the group is forgotten anyway.
std::optional<SyncState> StateAfterStopping(SyncState stopped, bool turning_off);

// How the profiles mirror starts once this device's profiles met the group's: sending them up and
// then applying the group's; or, when its first sync takes the group's copy (SendsOwnCopy false:
// replacing this device's, or back after over a year), applying the group's names first and only
// then sending up what the group didn't have, so old names don't overwrite newer ones.
enum class ProfilesStart { kSendThenApply, kApplyThenSend };
ProfilesStart ProfilesStartFor(bool sends_own_copy);

// What turning sync on does from `state`: a removed device, or one whose group is gone, forgets its
// old group first, so nothing of it (what it replaced, when it last synced) carries into the new
// one.
enum class TurnOnStep { kRefuse, kStart, kForgetFirst };
TurnOnStep TurnOnFrom(SyncState state);

// How a check of the group ended, for the status card on each platform's Sync page
// (SyncService::status).
enum class SyncCheckNote {
  // It went through.
  kNone = 0,
  // It didn't reach the sync store.
  kUnreachable = 1,
  // It reached the store, which had no room for this device's changes: they wait here.
  kFull = 2,
};

// From lb-core's answer at the end of a check (the bridge's SyncStep).
SyncCheckNote CheckNoteOf(bool unreachable, bool full);

// The chain of checks: one at a time, another after it when asked for meanwhile, and turning sync
// off, which waits for a check that takes the device's leaving up before its token goes. Each
// check has an id; a check that ends after the group was forgotten (Reset) is dropped.
class SyncChecks {
 public:
  // A check is wanted now: the id of the one that starts, or none while one runs (another
  // follows it).
  std::optional<int> Start();

  // A local change: true while a check runs, which another then follows.
  bool AgainIfRunning();

  // Sync is being turned off: the device's leaving goes up with a check, then its token goes.
  void TurnOff();

  // Whether `check` is the one running: its steps go on.
  bool Current(int check) const;

  // What follows check `check`, which ended as `how` says.
  enum class Next {
    // Not the running check: nothing.
    kDropped,
    // The next check at its time.
    kWait,
    // Another check now.
    kCheckAgain,
    // Sync is being turned off and the leaving went up: the token goes, then the group.
    kLeave,
  };
  Next Ended(int check, SyncCheckNote how);

  // The group is forgotten or gone, or this device was removed: a running check is dropped and
  // nothing follows it, and nothing is known of how its checks went. Answers whether sync was being
  // turned off.
  bool Reset();

  // How the group's last check ended (kNone before its first).
  SyncCheckNote last() const { return last_; }

  bool checking() const { return checking_; }
  bool turning_off() const { return turning_off_; }

 private:
  int check_ = 0;
  bool checking_ = false;
  bool again_ = false;
  bool turning_off_ = false;
  // Turning off: one more check was made after one that didn't take the leaving up.
  bool leave_retried_ = false;
  SyncCheckNote last_ = SyncCheckNote::kNone;
};

// One flow at a time of a kind (joining a group, showing a typed code): each start has an id, and
// the answers and steps of one that was cancelled or replaced are dropped.
class SyncFlow {
 public:
  int Start();
  void End();
  bool Current(int flow) const { return running_ && flow == flow_; }
  bool running() const { return running_; }
  // The last started flow's id.
  int id() const { return flow_; }

 private:
  int flow_ = 0;
  bool running_ = false;
};

// What a joining device does with what it has (SetReplaceOnJoin): the answer the user gave is
// taken by the next join that starts, and holds only for it. Restoring from a recovery phrase
// never replaces (it doesn't ask).
class JoinReplace {
 public:
  void Set(bool replace) { replace_ = replace; }
  bool TakeForJoin();
  bool TakeForRestore();
  // Joining was cancelled: the answer goes with it.
  void Cancel() { replace_ = false; }

 private:
  bool replace_ = false;
};

// The words of a recovery phrase just made, kept until a page shows them, since the old phrase
// stopped working: when the page that made it closed meanwhile, the next one offers them, for the
// device's unlock.
class PendingPhrase {
 public:
  PendingPhrase();
  ~PendingPhrase();

  void Made(std::vector<std::string> words) { words_ = std::move(words); }
  const std::vector<std::string>& words() const { return words_; }
  // The phrase of `words` isn't the group's any more (a device was removed since it was made), so
  // no page has them written down. Words made since stay.
  void Ended(const std::vector<std::string>& words);
  // A page showed them, the phrase was removed, or sync went off.
  void Clear() { words_.clear(); }

 private:
  std::vector<std::string> words_;
};

// Whether a mirror's target, asked for while the service had forgotten its group `asked_group`
// times, is still the group's when it comes back: sync is on, and the group wasn't forgotten
// meanwhile (a target worked out then is empty, and would remove everything).
bool KeepsMirrorTarget(SyncState state, int asked_group, int group);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_RULES_H_
