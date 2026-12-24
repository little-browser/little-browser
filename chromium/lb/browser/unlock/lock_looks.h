// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_LOCK_LOOKS_H_
#define LB_BROWSER_UNLOCK_LOCK_LOOKS_H_

#include <optional>

#include "base/time/time.h"

namespace lb {

// When the desktop's lock screen looks at the user again, and when it asks for the unlock by itself
// (docs/ux.md "Device unlock"). Unit tested in lock_looks_unittest.cc.

// What decides when to look next.
struct LockLooks {
  // BrowserLock's setting: it never locks, or only as it starts.
  bool never = false;
  bool only_start = false;
  bool locked = false;
  bool unlocked = false;
  // BrowserLock::DueIn.
  std::optional<base::TimeDelta> due_in;
  bool in_front = false;
  // It would ask by itself if someone were there (UnlockAsks::would_ask).
  bool would_ask = false;
};

// In how long to look again; none when nothing would change by itself.
std::optional<base::TimeDelta> NextLookIn(const LockLooks& looks);

// Whether the lock screen asks by itself: once each time the browser locks, or comes to the front
// locked. Times are on any one clock.
class UnlockAsks {
 public:
  void OnLocked();
  // The question opened, by itself or not; it ended; and the browser left the front.
  void OnAsked();
  void OnEnded(base::TimeDelta now);
  void OnLeftFront();
  // It came to the front: whether to ask now. The system's own dialog takes the front, and gives it
  // back as it goes: that is no coming to the front.
  bool OnFront(base::TimeDelta now);

  // It hasn't asked since: it does once someone is there.
  bool would_ask() const { return !asked_; }

 private:
  bool asked_ = false;
  bool up_ = false;
  // The browser left the front while the question was up, and when that ended.
  bool left_ = false;
  base::TimeDelta ended_;
};

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_LOCK_LOOKS_H_
