// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_BROWSER_LOCK_H_
#define LB_BROWSER_UNLOCK_BROWSER_LOCK_H_

#include <optional>
#include <string>
#include <vector>

#include "base/functional/callback.h"
#include "base/memory/raw_ref.h"
#include "base/observer_list.h"
#include "base/observer_list_types.h"
#include "base/time/time.h"
#include "lb/browser/unlock/device_unlock.h"

class PrefService;

namespace lb {

// Whether the browser is locked behind the device's own unlock (docs/ux.md "Device unlock",
// docs/design.md §7.14), by lb-core's rule (browser_lock.rs) over the setting in Local State. The
// shell says when its user went away and came back, and covers its windows while it is locked. Unit
// tested in browser_lock_unittest.cc.
class BrowserLock {
 public:
  // The setting's values, lb-core's LockAfter: the ones the shells name.
  static constexpr int kNever = 0;
  static constexpr int kOnlyStart = 6;

  class Observer : public base::CheckedObserver {
   public:
    // It locked, or was unlocked.
    virtual void OnBrowserLockChanged() {}
    // The setting changed.
    virtual void OnBrowserLockSettingChanged() {}
  };

  // `can_ask`: whether the device has an unlock to ask for. `now`: a clock that runs on through
  // sleep (boot_clock.h).
  BrowserLock(PrefService& local_state,
              base::RepeatingCallback<bool()> can_ask,
              base::RepeatingCallback<base::TimeDelta()> now);
  BrowserLock(const BrowserLock&) = delete;
  BrowserLock& operator=(const BrowserLock&) = delete;
  ~BrowserLock();

  int setting() const;
  // The choices Settings lists, in order, and the one the first-run question offers.
  static std::vector<int> Choices(bool phone);
  static int Offered();
  // A choice in words, the same on every platform.
  static std::u16string ChoiceLabel(int setting);
  // Changing it takes the unlock, whichever way. It answers the first-run question too.
  void Set(int setting, UnlockProof proof);

  // The first-run question (docs/ux.md §12): once per browser, not in a private window, and not
  // before the device has a lock to unlock with.
  bool ShouldAskQuestion(bool off_the_record) const;
  void MarkAsked();

  // Whether it is locked, as of the last look: a lock once due stays until Unlock.
  bool locked() const { return locked_; }
  // Whether the user unlocked it since it started or last locked. A browser with a lock set can be
  // open without: on a device with nothing to ask for, which may get a lock any time.
  bool unlocked() const { return unlocked_; }
  // The user went away, `since` a time on the clock (now, or before, but not before they unlocked
  // it); of several, the first counts. And they are back: it locks if they were away for long
  // enough.
  void WentAway(std::optional<base::TimeDelta> since = std::nullopt);
  void CameBack();
  // For a shell that looks at the last input instead (away_time.h): away since `since`, however
  // short that is, whatever was said before.
  void AwaySince(base::TimeDelta since);
  // Looks again whether it is locked now, as when the time away is up.
  void Update();
  // In how long the time away is up; none while they are here, and when that locks nothing.
  std::optional<base::TimeDelta> DueIn() const;

  // Opens it, if the device was asked for its unlock (UnlockProof::asked): one that has none now
  // has opened it already.
  void Unlock(const UnlockProof& proof);

  void AddObserver(Observer* observer) { observers_.AddObserver(observer); }
  void RemoveObserver(Observer* observer) { observers_.RemoveObserver(observer); }

 private:
  // `since`, as far as it can be a time away: not to come, nor before the last unlock.
  base::TimeDelta Away(base::TimeDelta since) const;

  const raw_ref<PrefService> local_state_;
  const base::RepeatingCallback<bool()> can_ask_;
  const base::RepeatingCallback<base::TimeDelta()> now_;
  // The user unlocked it since it started or last locked.
  bool unlocked_ = false;
  bool locked_ = false;
  std::optional<base::TimeDelta> away_since_;
  // When it was last unlocked: whoever did that was here, whatever the shell last saw.
  std::optional<base::TimeDelta> unlocked_at_;
  base::ObserverList<Observer> observers_;
};

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_BROWSER_LOCK_H_
