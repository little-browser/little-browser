// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The native side of app.littlebrowser.lb.spaces.ArchiveStore: auto-archive's setting and the
// archive in Local State, through the shared store (lb/browser/spaces/archive_store.h), which is
// tested in lb_unittests. This file only converts types.

#include <jni.h>

#include <cstdint>
#include <string>
#include <vector>

#include "base/android/jni_array.h"
#include "base/android/jni_string.h"
#include "base/android/scoped_java_ref.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "chrome/browser/browser_process.h"
#include "chrome/common/chrome_constants.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "content/public/browser/web_contents.h"
#include "lb/android/jni_headers/ArchiveStore_jni.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_rules.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "third_party/jni_zero/jni_zero.h"
#include "url/gurl.h"

namespace lb {

using base::android::JavaRef;
using base::android::ScopedJavaLocalRef;

namespace {

PrefService& LocalState() {
  return *g_browser_process->local_state();
}

// Java reads the archive a field at a time, every field as of the same moment `now_ms` (its
// milliseconds since the Unix epoch), so an entry expiring in between is in all of them or none.
base::Time TimeOf(int64_t now_ms) {
  return base::Time::FromMillisecondsSinceUnixEpoch(now_ms);
}

std::vector<ArchivedTab> Archive(int64_t now_ms) {
  return ReadArchive(LocalState(), TimeOf(now_ms));
}

template <typename T, typename F>
std::vector<T> Map(int64_t now_ms, F field) {
  std::vector<T> values;
  for (const ArchivedTab& tab : Archive(now_ms)) {
    values.push_back(field(tab));
  }
  return values;
}

std::vector<bool> ToBools(JNIEnv* env, const JavaRef<jbooleanArray>& array) {
  std::vector<bool> values;
  base::android::JavaBooleanArrayToBoolVector(env, array, &values);
  return values;
}

// Each entry's row in the list and how many days ago that row was archived.
struct Placement {
  std::vector<int> rows;
  std::vector<int> days_ago;
};

Placement Place(int64_t now_ms) {
  const std::vector<ArchivedTab> archive = Archive(now_ms);
  Placement placement{std::vector<int>(archive.size()), std::vector<int>(archive.size())};
  const std::vector<ArchiveRow> rows = ArchiveRows(archive, TimeOf(now_ms));
  for (size_t row = 0; row < rows.size(); ++row) {
    for (size_t i : rows[row].tabs) {
      placement.rows[i] = static_cast<int>(row);
      placement.days_ago[i] = rows[row].days_ago;
    }
  }
  return placement;
}

}  // namespace

static int32_t JNI_ArchiveStore_Setting(JNIEnv* env) {
  return static_cast<int32_t>(GetAutoArchive(LocalState()));
}

static void JNI_ArchiveStore_SetSetting(JNIEnv* env, int32_t value) {
  if (value >= 0 && value <= static_cast<int32_t>(AutoArchive::kNever)) {
    SetAutoArchive(LocalState(), static_cast<AutoArchive>(value));
  }
}

static bool JNI_ArchiveStore_ShouldAsk(JNIEnv* env) {
  // The phone shell asks in its normal window only.
  return ShouldAskAutoArchive(LocalState(), /*off_the_record=*/false);
}

static void JNI_ArchiveStore_MarkAsked(JNIEnv* env) {
  MarkAutoArchiveAsked(LocalState());
}

// Tells Java whenever the archive changes, whoever changed it (a shell, sync, an archive pass).
static void JNI_ArchiveStore_Observe(JNIEnv* env) {
  static base::NoDestructor<PrefChangeRegistrar> registrar;
  if (!registrar->IsEmpty()) {
    return;
  }
  registrar->Init(&LocalState());
  registrar->Add(kArchivePref, base::BindRepeating([] {
                   Java_ArchiveStore_onChanged(jni_zero::AttachCurrentThread());
                 }));
}

static std::vector<std::string> JNI_ArchiveStore_Ids(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms, [](const ArchivedTab& t) { return t.id; });
}

static std::vector<std::string> JNI_ArchiveStore_Urls(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms, [](const ArchivedTab& t) { return t.url.spec(); });
}

static std::vector<std::string> JNI_ArchiveStore_Titles(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms, [](const ArchivedTab& t) { return base::UTF16ToUTF8(t.title); });
}

static std::vector<std::string> JNI_ArchiveStore_Names(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms, [](const ArchivedTab& t) { return base::UTF16ToUTF8(t.name); });
}

static std::vector<std::string> JNI_ArchiveStore_DisplayTitles(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms,
                          [](const ArchivedTab& t) { return base::UTF16ToUTF8(t.DisplayTitle()); });
}

static std::vector<std::string> JNI_ArchiveStore_Spaces(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms, [](const ArchivedTab& t) { return t.space; });
}

static std::vector<std::string> JNI_ArchiveStore_GroupIds(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms, [](const ArchivedTab& t) { return t.group_id; });
}

static std::vector<std::string> JNI_ArchiveStore_GroupTitles(JNIEnv* env, int64_t now_ms) {
  return Map<std::string>(now_ms,
                          [](const ArchivedTab& t) { return base::UTF16ToUTF8(t.group_title); });
}

static ScopedJavaLocalRef<jintArray> JNI_ArchiveStore_GroupColors(JNIEnv* env, int64_t now_ms) {
  return base::android::ToJavaIntArray(
      env, Map<int>(now_ms, [](const ArchivedTab& t) { return t.group_color; }));
}

static ScopedJavaLocalRef<jlongArray> JNI_ArchiveStore_ArchivedMs(JNIEnv* env, int64_t now_ms) {
  return base::android::ToJavaLongArray(env, Map<int64_t>(now_ms, [](const ArchivedTab& t) {
                                          return t.archived.InMillisecondsSinceUnixEpoch();
                                        }));
}

static ScopedJavaLocalRef<jintArray> JNI_ArchiveStore_Rows(JNIEnv* env, int64_t now_ms) {
  return base::android::ToJavaIntArray(env, Place(now_ms).rows);
}

static ScopedJavaLocalRef<jintArray> JNI_ArchiveStore_DaysAgo(JNIEnv* env, int64_t now_ms) {
  return base::android::ToJavaIntArray(env, Place(now_ms).days_ago);
}

static std::vector<std::string> JNI_ArchiveStore_IdsOfProfile(JNIEnv* env,
                                                              int64_t now_ms,
                                                              const std::string& profile) {
  const std::vector<Space> spaces = ReadSpacesWithProfiles(LocalState());
  std::vector<std::string> ids;
  for (const ArchivedTab& tab : ArchiveOfProfile(Archive(now_ms), spaces, profile)) {
    ids.push_back(tab.id);
  }
  return ids;
}

static ScopedJavaLocalRef<jbooleanArray> JNI_ArchiveStore_ToArchive(
    JNIEnv* env,
    const std::vector<std::string>& groups,
    const JavaRef<jlongArray>& java_last_used,
    const JavaRef<jbooleanArray>& java_in_use) {
  std::vector<int64_t> last_used;
  base::android::JavaLongArrayToInt64Vector(env, java_last_used, &last_used);
  const std::vector<bool> in_use = ToBools(env, java_in_use);
  std::vector<TodayTabUse> tabs;
  for (size_t i = 0; i < groups.size() && i < last_used.size() && i < in_use.size(); ++i) {
    tabs.push_back({groups[i],
                    last_used[i] > 0 ? base::Time::FromMillisecondsSinceUnixEpoch(last_used[i])
                                     : base::Time(),
                    in_use[i]});
  }
  return base::android::ToJavaBooleanArray(
      env, TodayTabsToArchive(tabs, base::Time::Now(), AutoArchiveInEffect(LocalState())));
}

static ScopedJavaLocalRef<jbooleanArray> JNI_ArchiveStore_ToArchiveNow(
    JNIEnv* env,
    const std::vector<std::string>& groups,
    const JavaRef<jbooleanArray>& java_in_use) {
  const std::vector<bool> in_use = ToBools(env, java_in_use);
  std::vector<TodayTabUse> tabs;
  for (size_t i = 0; i < groups.size() && i < in_use.size(); ++i) {
    tabs.push_back({groups[i], base::Time(), in_use[i]});
  }
  return base::android::ToJavaBooleanArray(env, TodayTabsToArchiveNow(tabs));
}

static void JNI_ArchiveStore_Add(JNIEnv* env,
                                 const std::string& space_id,
                                 const std::string& profile,
                                 const std::vector<std::string>& urls,
                                 const std::vector<std::string>& titles,
                                 const std::vector<std::string>& names,
                                 const std::vector<std::string>& group_ids,
                                 const std::vector<std::string>& group_titles,
                                 const JavaRef<jintArray>& java_group_colors,
                                 const std::vector<std::string>& sync_ids) {
  std::vector<int> group_colors;
  base::android::JavaIntArrayToIntVector(env, java_group_colors, &group_colors);
  const base::Time now = base::Time::Now();
  std::vector<ArchivedTab> archived;
  for (size_t i = 0; i < urls.size(); ++i) {
    SavedTab tab{GURL(urls[i]), base::UTF8ToUTF16(titles[i]), false, false};
    tab.custom.name = base::UTF8ToUTF16(names[i]);
    tab.group_id = group_ids[i];
    tab.group_title = base::UTF8ToUTF16(group_titles[i]);
    tab.group_color = group_colors[i];
    tab.custom.sync_id = sync_ids[i];
    if (tab.url.is_valid()) {
      archived.push_back(ArchivedTabOf(tab, space_id, profile, now));
    }
  }
  AddToArchive(LocalState(), archived, now);
}

// The ids archived tabs come back with (RestoredTabsOf): for the tabs in groups `group_ids`
// (empty for none), in order, each tab's new sync id then its new group id (empty for none).
static std::vector<std::string> JNI_ArchiveStore_RestoredIds(
    JNIEnv* env,
    const std::vector<std::string>& group_ids) {
  std::vector<ArchivedTab> tabs(group_ids.size());
  for (size_t i = 0; i < group_ids.size(); ++i) {
    tabs[i].group_id = group_ids[i];
  }
  std::vector<std::string> ids;
  for (const SavedTab& tab : RestoredTabsOf(tabs)) {
    ids.push_back(tab.custom.sync_id);
    ids.push_back(tab.group_id);
  }
  return ids;
}

static void JNI_ArchiveStore_Remove(JNIEnv* env, const std::vector<std::string>& ids) {
  RemoveFromArchive(LocalState(), ids);
}

static void JNI_ArchiveStore_Clear(JNIEnv* env) {
  ClearArchive(LocalState());
}

static int32_t JNI_ArchiveStore_ArchiveSavedTabs(JNIEnv* env, const std::string& space_id) {
  return static_cast<int32_t>(ArchiveSavedTabs(LocalState(), space_id, base::Time::Now()));
}

static int32_t JNI_ArchiveStore_ArchiveSavedTabsNow(JNIEnv* env, const std::string& space_id) {
  return static_cast<int32_t>(ArchiveSavedTabsNow(LocalState(), space_id, base::Time::Now()));
}

// A phone has no split views; a tab with no page yet (asleep) is in use only when shown.
static bool JNI_ArchiveStore_TodayTabInUse(JNIEnv* env,
                                           const JavaRef<jobject>& java_contents,
                                           bool shown) {
  content::WebContents* contents =
      java_contents.is_null() ? nullptr : content::WebContents::FromJavaWebContents(java_contents);
  return TodayTabInUse({
      .shown = shown,
      .audible = contents && contents->IsCurrentlyAudible(),
      .asks_before_leaving = contents && contents->NeedToFireBeforeUnload(),
  });
}

}  // namespace lb

DEFINE_JNI(ArchiveStore)
