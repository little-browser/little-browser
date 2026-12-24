// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The native side of app.littlebrowser.lb.lock.BrowserLock: the browser's lock on Android over the
// shared rule and unlock (lb/browser/unlock/). An unlock's proof never leaves this side.

#include <jni.h>

#include <optional>
#include <string>
#include <utility>

#include "base/android/callback_android.h"
#include "base/android/jni_array.h"
#include "base/android/jni_string.h"
#include "base/android/scoped_java_ref.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/no_destructor.h"
#include "base/time/time.h"
#include "lb/browser/unlock/browser_lock.h"
#include "lb/browser/unlock/system_unlock.h"

// Must come after all headers that specialize FromJniType() / ToJniType().
#include "lb/android/jni_headers/BrowserLock_jni.h"

namespace lb {

using base::android::JavaRef;
using base::android::ScopedJavaGlobalRef;
using base::android::ScopedJavaLocalRef;

namespace {

class JavaLockObserver : public BrowserLock::Observer {
 public:
  JavaLockObserver() { GetBrowserLock().AddObserver(this); }

  void OnBrowserLockChanged() override {
    Java_BrowserLock_onChanged(jni_zero::AttachCurrentThread());
  }
  void OnBrowserLockSettingChanged() override {
    Java_BrowserLock_onChanged(jni_zero::AttachCurrentThread());
  }
};

}  // namespace

static_assert(BrowserLock::kNever == 0, "BrowserLock.java's NEVER");

static void JNI_BrowserLock_Observe(JNIEnv* env) {
  static base::NoDestructor<JavaLockObserver> observer;
}

static jboolean JNI_BrowserLock_CanAsk(JNIEnv* env) {
  return CanAskForUnlock();
}

static jboolean JNI_BrowserLock_AskingOver(JNIEnv* env, const JavaRef<jobject>& activity) {
  return AskingForUnlockOver(activity);
}

static void JNI_BrowserLock_CancelQuestion(JNIEnv* env) {
  CancelUnlockQuestion();
}

static jint JNI_BrowserLock_Setting(JNIEnv* env) {
  return GetBrowserLock().setting();
}

static ScopedJavaLocalRef<jintArray> JNI_BrowserLock_Choices(JNIEnv* env) {
  return base::android::ToJavaIntArray(env, BrowserLock::Choices(/*phone=*/true));
}

static jint JNI_BrowserLock_Offered(JNIEnv* env) {
  return BrowserLock::Offered();
}

static std::u16string JNI_BrowserLock_Label(JNIEnv* env, jint setting) {
  return BrowserLock::ChoiceLabel(setting);
}

static void JNI_BrowserLock_Set(JNIEnv* env,
                                const JavaRef<jobject>& activity,
                                jint setting,
                                const JavaRef<jobject>& done) {
  AskForUnlock(activity, UnlockReason::kChangeLock,
               base::BindOnce(
                   [](int setting, const ScopedJavaGlobalRef<jobject>& done,
                      std::optional<UnlockProof> proof) {
                     const bool unlocked = proof.has_value();
                     if (proof) {
                       GetBrowserLock().Set(setting, *std::move(proof));
                     }
                     base::android::RunBooleanCallbackAndroid(done, unlocked);
                   },
                   setting, ScopedJavaGlobalRef<jobject>(done)));
}

static jboolean JNI_BrowserLock_ShouldAsk(JNIEnv* env) {
  // The shell asks its questions in regular windows only.
  return GetBrowserLock().ShouldAskQuestion(/*off_the_record=*/false);
}

static void JNI_BrowserLock_MarkAsked(JNIEnv* env) {
  GetBrowserLock().MarkAsked();
}

static jboolean JNI_BrowserLock_Locked(JNIEnv* env) {
  return GetBrowserLock().locked();
}

static void JNI_BrowserLock_Unlock(JNIEnv* env,
                                   const JavaRef<jobject>& activity,
                                   const JavaRef<jobject>& ended) {
  // The proof opens the browser (AskForUnlock); without one it stays locked.
  AskForUnlock(activity, UnlockReason::kOpenBrowser,
               base::BindOnce(
                   [](const ScopedJavaGlobalRef<jobject>& ended, std::optional<UnlockProof> proof) {
                     base::android::RunBooleanCallbackAndroid(ended, proof.has_value());
                   },
                   ScopedJavaGlobalRef<jobject>(ended)));
}

static void JNI_BrowserLock_LookAgain(JNIEnv* env) {
  GetBrowserLock().Update();
}

static void JNI_BrowserLock_WentAway(JNIEnv* env, jlong since) {
  // elapsedRealtime is the clock the lock goes by (boot_clock.h).
  GetBrowserLock().WentAway(base::Milliseconds(since));
}

static jlong JNI_BrowserLock_DueIn(JNIEnv* env) {
  const std::optional<base::TimeDelta> due = GetBrowserLock().DueIn();
  return due ? due->InMillisecondsRoundedUp() : -1;
}

static void JNI_BrowserLock_CameBack(JNIEnv* env) {
  GetBrowserLock().CameBack();
}

}  // namespace lb

DEFINE_JNI(BrowserLock)
