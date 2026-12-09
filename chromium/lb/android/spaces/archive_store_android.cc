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
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "chrome/browser/browser_process.h"
#include "components/prefs/pref_service.h"
#include "content/public/browser/web_contents.h"
#include "lb/android/jni_headers/ArchiveStore_jni.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_model.h"
#include "url/gurl.h"

namespace lb {

using base::android::JavaRef;
using base::android::ScopedJavaLocalRef;

namespace {

PrefService& LocalState() {
  return *g_browser_process->local_state();
}

std::vector<ArchivedTab> Archive() {
  return ReadArchive(LocalState(), base::Time::Now());
}

template <typename T, typename F>
std::vector<T> Map(F field) {
  std::vector<T> values;
  for (const ArchivedTab& tab : Archive()) {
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

Placement Place() {
  const std::vector<ArchivedTab> archive = Archive();
  Placement placement{std::vector<int>(archive.size()), std::vector<int>(archive.size())};
  const std::vector<ArchiveRow> rows = ArchiveRows(archive, base::Time::Now());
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

static std::vector<std::string> JNI_ArchiveStore_Ids(JNIEnv* env) {
  return Map<std::string>([](const ArchivedTab& t) { return t.id; });
}

static std::vector<std::string> JNI_ArchiveStore_Urls(JNIEnv* env) {
  return Map<std::string>([](const ArchivedTab& t) { return t.url.spec(); });
}

static std::vector<std::string> JNI_ArchiveStore_Titles(JNIEnv* env) {
  return Map<std::string>([](const ArchivedTab& t) { return base::UTF16ToUTF8(t.title); });
}

static std::vector<std::string> JNI_ArchiveStore_Names(JNIEnv* env) {
  return Map<std::string>([](const ArchivedTab& t) { return base::UTF16ToUTF8(t.name); });
}

static std::vector<std::string> JNI_ArchiveStore_DisplayTitles(JNIEnv* env) {
  return Map<std::string>(
      [](const ArchivedTab& t) { return base::UTF16ToUTF8(t.DisplayTitle()); });
}

static std::vector<std::string> JNI_ArchiveStore_Spaces(JNIEnv* env) {
  return Map<std::string>([](const ArchivedTab& t) { return t.space; });
}

static std::vector<std::string> JNI_ArchiveStore_GroupIds(JNIEnv* env) {
  return Map<std::string>([](const ArchivedTab& t) { return t.group_id; });
}

static std::vector<std::string> JNI_ArchiveStore_GroupTitles(JNIEnv* env) {
  return Map<std::string>([](const ArchivedTab& t) { return base::UTF16ToUTF8(t.group_title); });
}

static ScopedJavaLocalRef<jintArray> JNI_ArchiveStore_GroupColors(JNIEnv* env) {
  return base::android::ToJavaIntArray(env,
                                       Map<int>([](const ArchivedTab& t) { return t.group_color; }));
}

static ScopedJavaLocalRef<jlongArray> JNI_ArchiveStore_ArchivedMs(JNIEnv* env) {
  return base::android::ToJavaLongArray(env, Map<int64_t>([](const ArchivedTab& t) {
                                          return t.archived.InMillisecondsSinceUnixEpoch();
                                        }));
}

static ScopedJavaLocalRef<jintArray> JNI_ArchiveStore_Rows(JNIEnv* env) {
  return base::android::ToJavaIntArray(env, Place().rows);
}

static ScopedJavaLocalRef<jintArray> JNI_ArchiveStore_DaysAgo(JNIEnv* env) {
  return base::android::ToJavaIntArray(env, Place().days_ago);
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
      env, TodayTabsToArchive(tabs, base::Time::Now(), GetAutoArchive(LocalState())));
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
      archived.push_back(ArchivedTabOf(tab, space_id, now));
    }
  }
  AddToArchive(LocalState(), archived, now);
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

static bool JNI_ArchiveStore_IsAudible(JNIEnv* env, const JavaRef<jobject>& java_contents) {
  content::WebContents* contents = content::WebContents::FromJavaWebContents(java_contents);
  return contents && contents->IsCurrentlyAudible();
}

}  // namespace lb

DEFINE_JNI(ArchiveStore)
