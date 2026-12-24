// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The native side of app.littlebrowser.lb.sync.Sync: Settings → Sync on Android over the shared
// sync service (lb/browser/sync/sync_service.h), which every platform runs.

#include <jni.h>

#include <cstdint>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/android/callback_android.h"
#include "base/android/jni_array.h"
#include "base/android/jni_string.h"
#include "base/android/scoped_java_ref.h"
#include "base/functional/bind.h"
#include "base/functional/callback.h"
#include "base/no_destructor.h"
#include "chrome/browser/browser_process.h"
#include "chrome/common/chrome_constants.h"
#include "third_party/jni_zero/jni_zero.h"
#include "lb/android/jni_headers/Sync_jni.h"
#include "lb/browser/sync/device_platform.h"
#include "lb/browser/sync/pinned_records.h"
#include "lb/browser/sync/pinned_sync.h"
#include "lb/browser/sync/profile_sync.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/send_to_device.h"
#include "lb/browser/sync/sent_tabs.h"
#include "lb/browser/sync/sync_data.h"
#include "lb/browser/sync/sync_news.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/unlock/system_unlock.h"
#include "url/gurl.h"

namespace lb {

using base::android::JavaRef;
using base::android::ScopedJavaGlobalRef;
using base::android::ScopedJavaLocalRef;

namespace {

// Tells Java whenever sync's state or its records change.
class JavaSyncObserver : public SyncObserver {
 public:
  JavaSyncObserver() { SyncService::Get().AddObserver(this); }

  void OnSyncStateChanged() override { Java_Sync_onChanged(jni_zero::AttachCurrentThread()); }
  void OnSyncRecordsChanged() override { Java_Sync_onChanged(jni_zero::AttachCurrentThread()); }
  void OnSyncProgress() override { Java_Sync_onProgress(jni_zero::AttachCurrentThread()); }
};

// Pinned tab sync's shell: the Java shell's windows.
class JavaPinnedSyncShell : public PinnedSyncShell {
 public:
  void SaveShownSpaces() override { Java_Sync_saveShownSpaces(jni_zero::AttachCurrentThread()); }
  bool ShowSyncedTabs(const std::string& space_id) override {
    Java_Sync_showSyncedTabs(jni_zero::AttachCurrentThread(), space_id);
    return true;  // a window that comes back tells by what it last saved (SpaceStore.windowTabs)
  }
  void FollowSpace(const std::string& space_id, const std::string& new_id) override {
    Java_Sync_followSpace(jni_zero::AttachCurrentThread(), space_id, new_id);
  }
};

// Profile sync's shell: the Java shell's profiles, made and deleted as Settings does.
class JavaProfileSyncShell : public ProfileSyncShell {
 public:
  std::string CreateProfile(const std::u16string& name) override {
    return Java_Sync_createProfile(jni_zero::AttachCurrentThread(), name);
  }
  bool DeleteProfile(const std::string& dir) override {
    return Java_Sync_deleteProfile(jni_zero::AttachCurrentThread(), dir);
  }
};

// Send to device's shell: the Java shell's windows open the pages other devices send.
class JavaSentTabsShell : public SentTabsShell {
 public:
  void OpenSentTab(const SyncSentTab& tab) override {
    Java_Sync_openSentTab(jni_zero::AttachCurrentThread(), tab.from, tab.url, tab.title, tab.space,
                          tab.tab);
  }
};

// The notice up now, or last up: Java has its text, and answers it here.
SyncNotice& ShownNotice() {
  static base::NoDestructor<SyncNotice> notice;
  return *notice;
}

// Gives a Callback<Boolean> the answer.
base::OnceCallback<void(bool)> GiveAnswer(const JavaRef<jobject>& done) {
  return base::BindOnce(
      [](const ScopedJavaGlobalRef<jobject>& done, bool answer) {
        base::android::RunBooleanCallbackAndroid(done, answer);
      },
      ScopedJavaGlobalRef<jobject>(done));
}

// Asks for the unlock over `activity` before this device joins a group, then tells `unlocked`
// whether it came, and goes on with `join`.
void JoinOnceUnlocked(const JavaRef<jobject>& activity,
                      const JavaRef<jobject>& unlocked,
                      base::OnceCallback<void(UnlockProof)> join) {
  AskForUnlock(activity, UnlockReason::kJoinGroup,
               base::BindOnce(
                   [](const ScopedJavaGlobalRef<jobject>& unlocked,
                      base::OnceCallback<void(UnlockProof)> join,
                      std::optional<UnlockProof> proof) {
                     base::android::RunBooleanCallbackAndroid(unlocked, proof.has_value());
                     if (proof) {
                       std::move(join).Run(*std::move(proof));
                     }
                   },
                   ScopedJavaGlobalRef<jobject>(unlocked), std::move(join)));
}

// Gives a Callback<Integer> how joining ended.
base::OnceCallback<void(SyncJoinResult)> GiveResult(const JavaRef<jobject>& done) {
  return base::BindOnce(
      [](const ScopedJavaGlobalRef<jobject>& done, SyncJoinResult result) {
        base::android::RunIntCallbackAndroid(done, static_cast<int>(result));
      },
      ScopedJavaGlobalRef<jobject>(done));
}

// Gives a Callback<String[]> the phrase's words; null when the unlock was refused.
void GiveWords(const JavaRef<jobject>& done, const std::optional<std::vector<std::string>>& words) {
  JNIEnv* env = jni_zero::AttachCurrentThread();
  base::android::RunObjectCallbackAndroid(
      done, words ? ScopedJavaLocalRef<jobject>(base::android::ToJavaArrayOfStrings(env, *words))
                  : ScopedJavaLocalRef<jobject>());
}

}  // namespace

static void JNI_Sync_ConnectSentTabs(JNIEnv* env, jboolean connected) {
  static base::NoDestructor<JavaSentTabsShell> shell;
  SetSentTabsShell(connected ? shell.get() : nullptr);
}

static std::vector<std::string> JNI_Sync_SendTargets(JNIEnv* env) {
  std::vector<std::string> flat;
  for (const SendTarget& target : SendTargets()) {
    flat.push_back(target.id);
    flat.push_back(target.name);
  }
  return flat;
}

static std::string JNI_Sync_SentTabSpace(JNIEnv* env,
                                         const std::string& sent_space,
                                         const std::string& shown_space) {
  return SentTabSpace(ReadSpaces(*g_browser_process->local_state(), chrome::kInitialProfile),
                      sent_space, shown_space, chrome::kInitialProfile);
}

static std::vector<std::string> JNI_Sync_SentNoticeTabs(JNIEnv* env,
                                                         const std::string& opened_in,
                                                         const std::string& sender,
                                                         const std::string& sender_mirror,
                                                         const std::string& url) {
  return SentNoticeTabs(opened_in, sender,
                        sender_mirror.empty() ? std::nullopt : std::optional<GURL>(sender_mirror),
                        GURL(url));
}

static void JNI_Sync_SendTab(JNIEnv* env,
                             const std::string& device_id,
                             const std::string& url,
                             const std::string& title,
                             const std::string& space_id,
                             const std::string& tab_sync_id) {
  SendTab(device_id, {std::string(), url, title, space_id, tab_sync_id});
}

static void JNI_Sync_ConnectPinnedTabs(JNIEnv* env) {
  static base::NoDestructor<JavaPinnedSyncShell> shell;
  SetPinnedSyncShell(shell.get());
}

static void JNI_Sync_ConnectProfiles(JNIEnv* env) {
  static base::NoDestructor<JavaProfileSyncShell> shell;
  SetProfileSyncShell(shell.get());
}

static ScopedJavaLocalRef<jintArray> JNI_Sync_MatchSyncedTabs(
    JNIEnv* env,
    const std::vector<std::string>& live_ids,
    const std::vector<std::string>& live_links,
    const std::vector<std::string>& wanted_ids,
    const std::vector<std::string>& wanted_links) {
  return base::android::ToJavaIntArray(
      env, MatchSyncedTabs(live_ids, std::vector<GURL>(live_links.begin(), live_links.end()),
                          wanted_ids,
                          std::vector<GURL>(wanted_links.begin(), wanted_links.end())));
}

static jboolean JNI_Sync_SyncedGroupCollapsed(JNIEnv* env,
                                               jboolean known_here,
                                               jboolean collapsed_here,
                                               jboolean holds_shown_tab) {
  return SyncedGroupCollapsed(known_here ? std::optional<bool>(collapsed_here) : std::nullopt,
                              holds_shown_tab);
}

static void JNI_Sync_Observe(JNIEnv* env) {
  static base::NoDestructor<JavaSyncObserver> observer;
}

// Sync.java's OFF, LOADING, ON, REMOVED and GROUP_GONE.
static_assert(static_cast<int>(SyncState::kOff) == 0 &&
                  static_cast<int>(SyncState::kLoading) == 1 &&
                  static_cast<int>(SyncState::kOn) == 2 &&
                  static_cast<int>(SyncState::kRemoved) == 3 &&
                  static_cast<int>(SyncState::kGroupGone) == 4,
              "Sync.java's state numbers");
static jint JNI_Sync_State(JNIEnv* env) {
  return static_cast<jint>(SyncService::Get().state());
}

static jboolean JNI_Sync_Syncs(JNIEnv* env, jint data) {
  const std::optional<SyncData> kind = SyncDataFromValue(data);
  return kind && SyncService::Get().Syncs(*kind);
}

static void JNI_Sync_SetSyncs(JNIEnv* env, jint data, jboolean on) {
  if (const std::optional<SyncData> kind = SyncDataFromValue(data)) {
    SyncService::Get().SetSyncs(*kind, on);
  }
}

// Settings → Sync's status card, as Sync.java reads it: look, line, the bar's percent (or
// Sync.BAR_NONE, Sync.BAR_MOVING), first, done, total.
static_assert(static_cast<int>(SyncStatusCard::Look::kProblem) == 2 &&
                  static_cast<int>(SyncStatusCard::Line::kFull) == 7 &&
                  SyncStatusCard::kNoBar == -1 && SyncStatusCard::kMovingBar == -2,
              "Sync.java's LOOK_, LINE_ and BAR_ numbers");
static ScopedJavaLocalRef<jintArray> JNI_Sync_Status(JNIEnv* env) {
  const SyncStatusCard card = SyncService::Get().status();
  const std::vector<int> status = {static_cast<int>(card.look),
                                   static_cast<int>(card.line),
                                   card.percent,
                                   card.first ? 1 : 0,
                                   static_cast<int>(card.done),
                                   static_cast<int>(card.total)};
  return base::android::ToJavaIntArray(env, status);
}

static jlong JNI_Sync_LastSynced(JNIEnv* env) {
  const base::Time last = SyncService::Get().last_synced();
  return last.is_null() ? -1 : last.InMillisecondsSinceUnixEpoch();
}

static void JNI_Sync_TurnOn(JNIEnv* env, const std::string& device_name) {
  SyncService::Get().TurnOn(device_name);
}

static void JNI_Sync_TurnOff(JNIEnv* env) {
  SyncService::Get().TurnOff();
}

static void JNI_Sync_RemoveDevice(JNIEnv* env, const std::string& id) {
  SyncService::Get().RemoveDevice(id);
}

static void JNI_Sync_RenameDevice(JNIEnv* env,
                                  const std::string& id,
                                  const std::string& name,
                                  const JavaRef<jobject>& done) {
  SyncService::Get().RenameDevice(id, name, GiveAnswer(done));
}

static void JNI_Sync_Devices(JNIEnv* env, const JavaRef<jobject>& callback) {
  SyncService::Get().Devices(base::BindOnce(
      [](const ScopedJavaGlobalRef<jobject>& callback, std::vector<SyncDeviceInfo> devices) {
        JNIEnv* env = jni_zero::AttachCurrentThread();
        std::vector<std::string> ids, names, platforms;
        std::vector<int64_t> last_synced;
        std::vector<int> flags;
        std::vector<std::u16string> added;
        for (const SyncDeviceInfo& d : devices) {
          ids.push_back(d.id);
          names.push_back(d.name);
          platforms.push_back(d.platform);
          last_synced.push_back(d.last_synced_ms.value_or(-1));
          flags.push_back((d.this_device ? 1 : 0) | (d.inactive ? 2 : 0) |
                          (d.wrong_clock ? 4 : 0));
          added.push_back(DeviceAddedLine(d.added));
        }
        Java_Sync_onDevices(env, callback, base::android::ToJavaArrayOfStrings(env, ids),
                            base::android::ToJavaArrayOfStrings(env, names),
                            base::android::ToJavaArrayOfStrings(env, platforms),
                            base::android::ToJavaLongArray(env, last_synced),
                            base::android::ToJavaIntArray(env, flags),
                            base::android::ToJavaArrayOfStrings(env, added));
      },
      ScopedJavaGlobalRef<jobject>(callback)));
}

static void JNI_Sync_StartAddingDevice(JNIEnv* env,
                                       const JavaRef<jobject>& on_digits,
                                       const JavaRef<jobject>& on_hello,
                                       const JavaRef<jobject>& done) {
  SyncService::Get().StartAddingDevice(
      base::BindRepeating(
          [](const ScopedJavaGlobalRef<jobject>& on_digits, std::string digits) {
            base::android::RunStringCallbackAndroid(on_digits, digits);
          },
          ScopedJavaGlobalRef<jobject>(on_digits)),
      base::BindOnce(
          [](const ScopedJavaGlobalRef<jobject>& on_hello, std::string name,
             std::string platform) {
            JNIEnv* env = jni_zero::AttachCurrentThread();
            base::android::RunObjectCallbackAndroid(
                on_hello, base::android::ToJavaArrayOfStrings(
                              env, std::vector<std::string>{name, platform}));
          },
          ScopedJavaGlobalRef<jobject>(on_hello)),
      base::BindOnce(
          [](const ScopedJavaGlobalRef<jobject>& done, SyncJoinResult result) {
            base::android::RunIntCallbackAndroid(done, static_cast<int>(result));
          },
          ScopedJavaGlobalRef<jobject>(done)));
}

static void JNI_Sync_ApproveAddingDevice(JNIEnv* env,
                                         const JavaRef<jobject>& activity,
                                         const JavaRef<jobject>& done) {
  AskForUnlock(activity, UnlockReason::kAddDevice,
               base::BindOnce(
                   [](const ScopedJavaGlobalRef<jobject>& done, std::optional<UnlockProof> proof) {
                     const bool unlocked = proof.has_value();
                     if (proof) {
                       SyncService::Get().ApproveAddingDevice(*std::move(proof));
                     }
                     base::android::RunBooleanCallbackAndroid(done, unlocked);
                   },
                   ScopedJavaGlobalRef<jobject>(done)));
}

static void JNI_Sync_CancelAddingDevice(JNIEnv* env) {
  SyncService::Get().CancelAddingDevice();
}

static void JNI_Sync_JoinWithCode(JNIEnv* env,
                                  const JavaRef<jobject>& activity,
                                  const std::string& digits,
                                  const std::string& device_name,
                                  const JavaRef<jobject>& unlocked,
                                  const JavaRef<jobject>& done) {
  JoinOnceUnlocked(activity, unlocked,
                   base::BindOnce(
                       [](const std::string& digits, const std::string& device_name,
                          base::OnceCallback<void(SyncJoinResult)> done, UnlockProof proof) {
                         SyncService::Get().JoinWithCode(std::move(proof), digits, device_name,
                                                         std::move(done));
                       },
                       digits, device_name, GiveResult(done)));
}

static void JNI_Sync_CheckNow(JNIEnv* env) {
  SyncService::Get().CheckNow();
}

static void JNI_Sync_CameToFront(JNIEnv* env) {
  SyncService::Get().CameToFront();
}

static jboolean JNI_Sync_AsksAboutOwnData(JNIEnv* env) {
  return SyncService::Get().AsksAboutOwnData();
}

static void JNI_Sync_SetReplaceOnJoin(JNIEnv* env, jboolean replace) {
  SyncService::Get().SetReplaceOnJoin(replace);
}

static void JNI_Sync_CancelJoin(JNIEnv* env) {
  SyncService::Get().CancelJoin();
}

static void JNI_Sync_Restore(JNIEnv* env,
                             const JavaRef<jobject>& activity,
                             const std::string& words,
                             const std::string& device_name,
                             const JavaRef<jobject>& unlocked,
                             const JavaRef<jobject>& done) {
  JoinOnceUnlocked(activity, unlocked,
                   base::BindOnce(
                       [](const std::string& words, const std::string& device_name,
                          base::OnceCallback<void(SyncJoinResult)> done, UnlockProof proof) {
                         SyncService::Get().RestoreWithPhrase(std::move(proof), words,
                                                              device_name, std::move(done));
                       },
                       words, device_name, GiveResult(done)));
}

// Gives a Callback<String> the line under the phrase's card, "" when its record says nothing of
// where it came from, or null for no phrase.
static void JNI_Sync_RecoveryPhrase(JNIEnv* env, const JavaRef<jobject>& done) {
  SyncService::Get().RecoveryPhrase(base::BindOnce(
      [](const ScopedJavaGlobalRef<jobject>& done, std::optional<SyncPhraseInfo> phrase) {
        JNIEnv* env = jni_zero::AttachCurrentThread();
        base::android::RunObjectCallbackAndroid(
            done, phrase ? ScopedJavaLocalRef<jobject>(base::android::ConvertUTF16ToJavaString(
                               env, PhraseMadeLine(phrase->made)))
                         : ScopedJavaLocalRef<jobject>());
      },
      ScopedJavaGlobalRef<jobject>(done)));
}

static void JNI_Sync_MakeRecoveryPhrase(JNIEnv* env,
                                        const JavaRef<jobject>& activity,
                                        const JavaRef<jobject>& done) {
  AskForUnlock(
      activity, UnlockReason::kMakePhrase,
      base::BindOnce(
          [](const ScopedJavaGlobalRef<jobject>& done, std::optional<UnlockProof> proof) {
            if (!proof) {
              GiveWords(done, std::nullopt);
              return;
            }
            SyncService::Get().MakeRecoveryPhrase(
                *std::move(proof),
                base::BindOnce([](const ScopedJavaGlobalRef<jobject>& done,
                                  std::vector<std::string> words) { GiveWords(done, words); },
                               done));
          },
          ScopedJavaGlobalRef<jobject>(done)));
}

static jboolean JNI_Sync_HasPendingRecoveryPhrase(JNIEnv* env) {
  return SyncService::Get().HasPendingRecoveryPhrase();
}

static void JNI_Sync_ShowRecoveryPhrase(JNIEnv* env,
                                        const JavaRef<jobject>& activity,
                                        const JavaRef<jobject>& done) {
  AskForUnlock(
      activity, UnlockReason::kShowPhrase,
      base::BindOnce(
          [](const ScopedJavaGlobalRef<jobject>& done, std::optional<UnlockProof> proof) {
            if (!proof) {
              GiveWords(done, std::nullopt);
              return;
            }
            SyncService::Get().PendingRecoveryPhrase(
                *std::move(proof),
                base::BindOnce([](const ScopedJavaGlobalRef<jobject>& done,
                                  std::vector<std::string> words) { GiveWords(done, words); },
                               done));
          },
          ScopedJavaGlobalRef<jobject>(done)));
}

static void JNI_Sync_RecoveryPhraseShown(JNIEnv* env) {
  SyncService::Get().RecoveryPhraseShown();
}

static std::string JNI_Sync_PlatformDisplayName(JNIEnv* env, const std::string& platform) {
  return PlatformDisplayName(platform);
}

static std::u16string JNI_Sync_DeviceStatusLine(JNIEnv* env,
                                                const std::string& platform,
                                                const std::u16string& synced) {
  return DeviceStatusLine(platform, synced);
}

static void JNI_Sync_RemoveRecoveryPhrase(JNIEnv* env) {
  SyncService::Get().RemoveRecoveryPhrase();
}

// Sync.java's NOTICE_ numbers.
static_assert(static_cast<int>(SyncNotice::Kind::kNone) == 0 &&
                  static_cast<int>(SyncNotice::Kind::kPhrase) == 1 &&
                  static_cast<int>(SyncNotice::Kind::kDevice) == 2 &&
                  static_cast<int>(SyncNotice::Kind::kDevices) == 3,
              "Sync.java's notice numbers");
static void JNI_Sync_NextNotice(JNIEnv* env, const JavaRef<jobject>& done) {
  SyncService::Get().NextNotice(base::BindOnce(
      [](const ScopedJavaGlobalRef<jobject>& done, SyncNotice notice) {
        std::vector<std::u16string> rows;
        for (const auto& [name, added] : notice.rows) {
          rows.push_back(name);
          rows.push_back(added);
        }
        // Java shows one at a time: while one is up, it asks for no other.
        ShownNotice() = notice;
        Java_Sync_onNotice(jni_zero::AttachCurrentThread(), done, static_cast<int>(notice.kind),
                           notice.name, notice.title, notice.text, rows, notice.removed);
      },
      ScopedJavaGlobalRef<jobject>(done)));
}

static void JNI_Sync_NoticeAnswered(JNIEnv* env) {
  SyncService::Get().NoticeAnswered(ShownNotice());
}

static void JNI_Sync_NoticePutOff(JNIEnv* env) {
  SyncService::Get().NoticePutOff(ShownNotice());
}

// Whether what the notice shown is about is still there.
static void JNI_Sync_IsNoticeDue(JNIEnv* env, const JavaRef<jobject>& done) {
  SyncService::Get().IsNoticeDue(ShownNotice(), GiveAnswer(done));
}

// Removes what the notice shown is about: the phrase, if it is still that one, or the device.
// `done` gets whether something was removed.
static void JNI_Sync_NoticeRemove(JNIEnv* env, const JavaRef<jobject>& done) {
  const SyncNotice notice = ShownNotice();
  // It is on its way out: no look before then brings the notice back.
  SyncService::Get().NoticePutOff(notice);
  if (notice.kind == SyncNotice::Kind::kPhrase) {
    SyncService::Get().RemoveRecoveryPhrase(notice.phrase, GiveAnswer(done));
    return;
  }
  if (notice.kind == SyncNotice::Kind::kDevice) {
    SyncService::Get().RemoveToldDevice(notice.devices.front());
  }
  GiveAnswer(done).Run(notice.kind == SyncNotice::Kind::kDevice);
}

}  // namespace lb

DEFINE_JNI(Sync)
