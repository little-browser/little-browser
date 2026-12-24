// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/lock_looks.h"

#include <algorithm>
#include <utility>

namespace lb {
namespace {

// How often the time away is looked at while the browser is open, and, while it is locked in front,
// whether someone came.
constexpr base::TimeDelta kLookEvery = base::Seconds(15);
constexpr base::TimeDelta kLookForUserEvery = base::Seconds(1);
constexpr base::TimeDelta kSoonest = base::Milliseconds(100);
// The system gives the front back within this of its dialog's end.
constexpr base::TimeDelta kFrontBackWithin = base::Seconds(1);

}  // namespace

std::optional<base::TimeDelta> NextLookIn(const LockLooks& looks) {
  if (looks.never) {
    return std::nullopt;
  }
  if (looks.locked) {
    return looks.in_front && looks.would_ask ? std::make_optional(kLookForUserEvery) : std::nullopt;
  }
  if (looks.only_start) {
    // Open without an unlock: the computer has no password. It locks once there is one.
    return looks.unlocked ? std::nullopt : std::make_optional(kLookEvery);
  }
  return std::clamp(looks.due_in.value_or(kLookEvery), kSoonest, kLookEvery);
}

void UnlockAsks::OnLocked() {
  asked_ = left_ = false;
}

void UnlockAsks::OnAsked() {
  asked_ = up_ = true;
  left_ = false;
}

void UnlockAsks::OnEnded(base::TimeDelta now) {
  up_ = false;
  ended_ = now;
}

void UnlockAsks::OnLeftFront() {
  if (up_) {
    left_ = true;
  } else {
    asked_ = false;
  }
}

bool UnlockAsks::OnFront(base::TimeDelta now) {
  if (std::exchange(left_, false) && !up_ && now - ended_ > kFrontBackWithin) {
    asked_ = false;
  }
  return !asked_;
}

}  // namespace lb
