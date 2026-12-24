// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_DEVICE_UNLOCK_H_
#define LB_BROWSER_UNLOCK_DEVICE_UNLOCK_H_

#include <memory>
#include <optional>
#include <string>

#include "base/functional/callback.h"
#include "base/memory/raw_ref.h"
#include "base/memory/weak_ptr.h"

namespace device_reauth {
class DeviceAuthenticator;
}  // namespace device_reauth

namespace lb {

// The device's own unlock (docs/design.md §7.14, docs/ux.md "Device unlock"): its fingerprint or
// face, or the PIN or password that stands in for them, asked in the system's dialog before what
// only the device's owner may do. Unit tested in device_unlock_unittest.cc.

// That whoever holds the device just unlocked it, or that it has nothing to unlock it with. Only
// DeviceUnlock makes one, so what takes one can't be reached without asking. It can't be copied:
// it moves into what it allows.
class UnlockProof {
 public:
  UnlockProof(UnlockProof&&) = default;
  UnlockProof& operator=(UnlockProof&&) = default;
  UnlockProof(const UnlockProof&) = delete;
  UnlockProof& operator=(const UnlockProof&) = delete;
  ~UnlockProof() = default;

  // Whether someone passed the device's unlock, rather than the device having none.
  bool asked() const { return asked_; }

 private:
  friend class DeviceUnlock;
  explicit UnlockProof(bool asked) : asked_(asked) {}

  bool asked_;
};

// What the unlock is asked for.
enum class UnlockReason {
  kMakePhrase,
  kShowPhrase,
  kAddDevice,
  kJoinGroup,
  kOpenBrowser,
  kChangeLock,
};

// The end of "Little Browser is trying to …" in the Mac's dialog. Android's has no such line.
std::u16string UnlockMessage(UnlockReason reason);

// The platform's unlock: Chromium's device authenticator, or a stand-in.
class UnlockSystem {
 public:
  virtual ~UnlockSystem() = default;
  // Whether the device has something to ask for: a password, a screen lock.
  virtual bool CanAsk() = 0;
  // One for a single question; null when there is none now.
  virtual std::unique_ptr<device_reauth::DeviceAuthenticator> NewAuthenticator() = 0;
};

// Asks for the unlock, one question at a time.
class DeviceUnlock {
 public:
  using Done = base::OnceCallback<void(std::optional<UnlockProof>)>;

  explicit DeviceUnlock(UnlockSystem& system);
  DeviceUnlock(const DeviceUnlock&) = delete;
  DeviceUnlock& operator=(const DeviceUnlock&) = delete;
  ~DeviceUnlock();

  bool CanAsk() const { return system_->CanAsk(); }

  // Asks, and gives `done` the proof, or none when the user closed the question or failed it. A
  // device that can't ask gives the proof without. `done` always runs later, never from in here. A
  // question already up ends without a proof: the window it was for may be gone.
  void Ask(UnlockReason reason, Done done);
  // Ends the question that is up, without a proof.
  void Cancel();
  bool asking() const { return !done_.is_null(); }

 private:
  void Allow(int question);
  void OnAnswer(int question, bool unlocked);
  void Finish(std::optional<UnlockProof> proof);

  const raw_ref<UnlockSystem> system_;
  std::unique_ptr<device_reauth::DeviceAuthenticator> authenticator_;
  Done done_;
  // The id of the last question asked: the answer to an earlier one is dropped.
  int question_ = 0;
  base::WeakPtrFactory<DeviceUnlock> weak_{this};
};

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_DEVICE_UNLOCK_H_
