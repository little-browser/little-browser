// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/system_unlock.h"

#include <utility>

#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "chrome/browser/browser_process.h"
#include "components/device_reauth/device_authenticator.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/unlock/boot_clock.h"
#include "lb/browser/version/release_version.h"

#if BUILDFLAG(IS_ANDROID)
#include "base/android/android_info.h"
#include "chrome/browser/device_reauth/chrome_device_authenticator_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "components/device_reauth/device_auth_availability_checker.h"
#elif BUILDFLAG(IS_MAC)
#include "lb/browser/unlock/mac_unlock.h"
#endif

namespace lb {
namespace {

using device_reauth::DeviceAuthenticator;

#if BUILDFLAG(IS_ANDROID)
// Chromium's authenticator keeps when each profile last unlocked, which a validity of zero never
// goes by: any regular one does. The last used one may not be loaded: a start loads only the first.
Profile* AnyRegularProfile() {
  for (Profile* profile : g_browser_process->profile_manager()->GetLoadedProfiles()) {
    if (profile->IsRegularProfile()) {
      return profile;
    }
  }
  return nullptr;
}
#endif

class PlatformUnlock : public UnlockSystem {
 public:
#if BUILDFLAG(IS_ANDROID)
  // The activity to ask over: held only while it is being asked.
  void set_activity(const base::android::JavaRef<jobject>& activity) { activity_.Reset(activity); }
  void drop_activity() { activity_.Reset(); }
#endif

  bool CanAsk() override {
#if BUILDFLAG(IS_ANDROID)
    if (base::android::android_info::sdk_int() < base::android::android_info::SDK_VERSION_R) {
      return false;
    }
    return ChromeDeviceAuthenticatorFactory::CreateAvailabilityChecker()
        ->CanAuthenticateWithBiometricOrScreenLock();
#elif BUILDFLAG(IS_MAC)
    return MacHasPassword();
#else
    return false;
#endif
  }

  std::unique_ptr<DeviceAuthenticator> NewAuthenticator() override {
#if BUILDFLAG(IS_ANDROID)
    Profile* profile = AnyRegularProfile();
    if (!profile || !activity_) {
      return nullptr;
    }
    return ChromeDeviceAuthenticatorFactory::GetForProfile(
        profile, activity_,
        device_reauth::DeviceAuthParams(base::TimeDelta(),
                                        device_reauth::DeviceAuthSource::kDeviceLockPage));
#elif BUILDFLAG(IS_MAC)
    return NewMacAuthenticator();
#else
    return nullptr;
#endif
  }

 private:
#if BUILDFLAG(IS_ANDROID)
  base::android::ScopedJavaGlobalRef<jobject> activity_;
#endif
};

// The system in use: the platform's, or a demo's stand-in for it.
class CurrentUnlock : public UnlockSystem {
 public:
  bool CanAsk() override { return current().CanAsk(); }
  std::unique_ptr<DeviceAuthenticator> NewAuthenticator() override {
    return current().NewAuthenticator();
  }

  PlatformUnlock& platform() { return platform_; }
  void set_stand_in(std::unique_ptr<UnlockSystem> system) { stand_in_ = std::move(system); }

 private:
  UnlockSystem& current() {
    return stand_in_ ? *stand_in_ : static_cast<UnlockSystem&>(platform_);
  }

  PlatformUnlock platform_;
  std::unique_ptr<UnlockSystem> stand_in_;
};

CurrentUnlock& System() {
  static base::NoDestructor<CurrentUnlock> system;
  return *system;
}

DeviceUnlock& Unlock() {
  static base::NoDestructor<DeviceUnlock> unlock(System());
  return *unlock;
}

#if BUILDFLAG(IS_ANDROID)
// The activity of the last question, which it doesn't keep alive.
jni_zero::ScopedJavaGlobalWeakRef& AskedOver() {
  static base::NoDestructor<jni_zero::ScopedJavaGlobalWeakRef> activity;
  return *activity;
}
#endif

void OnAsked(DeviceUnlock::Done done, std::optional<UnlockProof> proof) {
  if (proof) {
    GetBrowserLock().Unlock(*proof);
  }
  std::move(done).Run(std::move(proof));
}

}  // namespace

bool CanAskForUnlock() {
  return System().CanAsk();
}

#if BUILDFLAG(IS_ANDROID)
void AskForUnlock(const base::android::JavaRef<jobject>& activity,
                  UnlockReason reason,
                  DeviceUnlock::Done done) {
  System().platform().set_activity(activity);
  Unlock().Ask(reason, base::BindOnce(&OnAsked, std::move(done)));
  System().platform().drop_activity();
  AskedOver() = jni_zero::ScopedJavaGlobalWeakRef(jni_zero::AttachCurrentThread(), activity);
}

bool AskingForUnlockOver(const base::android::JavaRef<jobject>& activity) {
  JNIEnv* env = jni_zero::AttachCurrentThread();
  return AskingForUnlock() && env->IsSameObject(AskedOver().get(env).obj(), activity.obj());
}
#else
void AskForUnlock(UnlockReason reason, DeviceUnlock::Done done) {
  Unlock().Ask(reason, base::BindOnce(&OnAsked, std::move(done)));
}
#endif

bool AskingForUnlock() {
  return Unlock().asking();
}

void CancelUnlockQuestion() {
  Unlock().Cancel();
}

BrowserLock& GetBrowserLock() {
  static base::NoDestructor<BrowserLock> lock(*g_browser_process->local_state(),
                                              base::BindRepeating(&CanAskForUnlock),
                                              base::BindRepeating(&SinceBoot));
  return *lock;
}

void SetUnlockSystemForDemo(std::unique_ptr<UnlockSystem> system) {
  if (ReleaseRevision() == 0) {
    System().set_stand_in(std::move(system));
  }
}

}  // namespace lb
