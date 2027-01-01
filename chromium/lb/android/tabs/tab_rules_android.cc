// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The native side of app.littlebrowser.lb.tabs.TabRules: lb-core's tab rules through their C++
// binding (lb/core_bridge/tabs.rs), which only converts types. The rules are tested in lb-core;
// PageInput reads the page state they take, and HasPainted what Chromium's Java can't tell.

#include <jni.h>

#include <cstdint>
#include <vector>

#include "base/android/jni_array.h"
#include "base/android/scoped_java_ref.h"
#include "content/public/browser/web_contents.h"
#include "lb/android/jni_headers/TabRules_jni.h"
#include "lb/browser/tabs/page_input.h"
#include "lb/core_bridge/tabs.rs.h"

namespace lb {

using base::android::JavaRef;

static int32_t JNI_TabRules_DecideClose(JNIEnv* env,
                                        bool user_gesture,
                                        bool closing_all,
                                        bool pinned,
                                        bool split,
                                        bool asleep,
                                        bool closed_already,
                                        bool asks_before_leaving,
                                        bool had_user_edits,
                                        bool page_agreed) {
  const core::PinnedCloseState state{
      .user_gesture = user_gesture,
      .closing_all = closing_all,
      .pinned = pinned,
      .split = split,
      .asleep = asleep,
      .closed_already = closed_already,
      .asks_before_leaving = asks_before_leaving,
      .had_user_edits = had_user_edits,
      .page_agreed = page_agreed,
  };
  // TabRules.CloseOutcome's values, by name: the bridge's enum may be reordered.
  switch (core::decide_pinned_close(state)) {
    case core::PinnedCloseOutcome::Close:
      return 0;
    case core::PinnedCloseOutcome::Sleep:
      return 1;
    case core::PinnedCloseOutcome::SleepAskingFirst:
      return 2;
    case core::PinnedCloseOutcome::AlreadySleeping:
      return 3;
  }
  return 0;
}

static int32_t JNI_TabRules_ChooseTabToShow(JNIEnv* env,
                                            const JavaRef<jbooleanArray>& java_asleep,
                                            const JavaRef<jlongArray>& java_last_focused,
                                            const JavaRef<jbooleanArray>& java_in_collapsed_group) {
  std::vector<bool> asleep;
  std::vector<int64_t> last_focused;
  std::vector<bool> in_collapsed_group;
  base::android::JavaBooleanArrayToBoolVector(env, java_asleep, &asleep);
  base::android::JavaLongArrayToInt64Vector(env, java_last_focused, &last_focused);
  base::android::JavaBooleanArrayToBoolVector(env, java_in_collapsed_group, &in_collapsed_group);
  std::vector<core::TabToShowCandidate> others;
  for (size_t i = 0; i < asleep.size(); ++i) {
    others.push_back({.asleep = asleep[i],
                      .last_focused = last_focused[i],
                      .in_collapsed_group = in_collapsed_group[i]});
  }
  return static_cast<int32_t>(core::choose_tab_to_show(
      rust::Slice<const core::TabToShowCandidate>(others.data(), others.size())));
}

static int32_t JNI_TabRules_PeekTabAction(JNIEnv* env,
                                          bool tab_in_window,
                                          bool tab_shown,
                                          bool peek_shown) {
  // TabRules.PeekTabAction's values, by name: the bridge's enum may be reordered.
  switch (core::peek_tab_action(tab_in_window, tab_shown, peek_shown)) {
    case core::PeekTabAction::None:
      return 0;
    case core::PeekTabAction::Hide:
      return 1;
    case core::PeekTabAction::Show:
      return 2;
    case core::PeekTabAction::Close:
      return 3;
  }
  return 0;
}

// Whether the page may hold unsaved input: TabRules.ASKS_BEFORE_LEAVING | HAD_USER_EDITS.
static int32_t JNI_TabRules_PageInput(JNIEnv* env, const JavaRef<jobject>& java_contents) {
  content::WebContents* contents = content::WebContents::FromJavaWebContents(java_contents);
  if (!contents) {
    return 0;
  }
  const PageInput input = ReadPageInput(*contents);
  return (input.asks_before_leaving ? 1 : 0) | (input.had_user_edits ? 2 : 0);
}

// Whether the page shown has drawn something of its own, since it was navigated to.
static bool JNI_TabRules_HasPainted(JNIEnv* env, const JavaRef<jobject>& java_contents) {
  content::WebContents* contents = content::WebContents::FromJavaWebContents(java_contents);
  return contents && contents->CompletedFirstVisuallyNonEmptyPaint();
}

}  // namespace lb

DEFINE_JNI(TabRules)
