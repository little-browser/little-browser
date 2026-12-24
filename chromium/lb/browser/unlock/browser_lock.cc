// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/browser_lock.h"

#include <algorithm>
#include <utility>

#include "components/prefs/pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/core_bridge/tabs.rs.h"

namespace lb {

BrowserLock::BrowserLock(PrefService& local_state,
                         base::RepeatingCallback<bool()> can_ask,
                         base::RepeatingCallback<base::TimeDelta()> now)
    : local_state_(local_state), can_ask_(std::move(can_ask)), now_(std::move(now)) {
  Update();
}

BrowserLock::~BrowserLock() = default;

int BrowserLock::setting() const {
  return core::browser_lock_setting(local_state_->GetInteger(kBrowserLockPref));
}

// static
std::vector<int> BrowserLock::Choices(bool phone) {
  const rust::Vec<int32_t> choices = core::browser_lock_choices(phone);
  return std::vector<int>(choices.begin(), choices.end());
}

// static
int BrowserLock::Offered() {
  return core::browser_lock_offered();
}

// static
std::u16string BrowserLock::ChoiceLabel(int setting) {
  // In lb-core's order (LockAfter); a setting it doesn't know is the one it offers.
  switch (core::browser_lock_setting(setting)) {
    case 0:
      return u"Don't lock";
    case 1:
      return u"Right away";
    case 2:
      return u"After 1 minute";
    case 3:
      return u"After 5 minutes";
    case 4:
      return u"After 15 minutes";
    case 5:
      return u"After 1 hour";
    default:
      return u"Only when it starts";
  }
}

void BrowserLock::Set(int setting, UnlockProof proof) {
  local_state_->SetInteger(kBrowserLockPref, core::browser_lock_setting(setting));
  local_state_->SetBoolean(kBrowserLockAskedPref, true);
  // Not in Chromium's own time, seconds later: ended before that, the browser would start unlocked.
  local_state_->CommitPendingWrite();
  for (Observer& observer : observers_) {
    observer.OnBrowserLockSettingChanged();
  }
  Unlock(proof);
}

bool BrowserLock::ShouldAskQuestion(bool off_the_record) const {
  return core::ask_setting_question(off_the_record,
                                    local_state_->GetBoolean(kBrowserLockAskedPref)) &&
         can_ask_.Run();
}

void BrowserLock::MarkAsked() {
  local_state_->SetBoolean(kBrowserLockAskedPref, true);
  local_state_->CommitPendingWrite();
}

void BrowserLock::WentAway(std::optional<base::TimeDelta> since) {
  if (!away_since_) {
    away_since_ = Away(since.value_or(now_.Run()));
  }
  Update();
}

void BrowserLock::CameBack() {
  Update();
  away_since_.reset();
}

void BrowserLock::AwaySince(base::TimeDelta since) {
  away_since_ = Away(since);
  Update();
}

base::TimeDelta BrowserLock::Away(base::TimeDelta since) const {
  return std::min(std::max(since, unlocked_at_.value_or(since)), now_.Run());
}

void BrowserLock::Update() {
  const int setting = this->setting();
  const int64_t away_ms =
      away_since_ ? std::max<int64_t>((now_.Run() - *away_since_).InMilliseconds(), 0) : -1;
  const bool locked =
      setting != kNever && core::browser_locked(setting, can_ask_.Run(), unlocked_, away_ms);
  if (locked) {
    unlocked_ = false;
  }
  if (locked != std::exchange(locked_, locked)) {
    for (Observer& observer : observers_) {
      observer.OnBrowserLockChanged();
    }
  }
}

std::optional<base::TimeDelta> BrowserLock::DueIn() const {
  const int64_t after_ms = core::browser_lock_away_ms(setting());
  if (locked_ || !away_since_ || after_ms < 0 || !can_ask_.Run()) {
    return std::nullopt;
  }
  return std::max(*away_since_ + base::Milliseconds(after_ms) - now_.Run(), base::TimeDelta());
}

void BrowserLock::Unlock(const UnlockProof& proof) {
  if (proof.asked()) {
    unlocked_ = true;
    unlocked_at_ = now_.Run();
    away_since_.reset();
  }
  Update();
}

}  // namespace lb
