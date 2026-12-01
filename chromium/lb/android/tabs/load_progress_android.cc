// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The native side of app.littlebrowser.lb.tabs.LoadProgress: the load progress line's rules
// through the shared C++ (lb/browser/tabs/load_progress.h, over lb-core), tested in lb-core and
// lb_unittests. This file only converts types.

#include <jni.h>

#include <cstdint>
#include <vector>

#include "base/android/jni_array.h"
#include "base/android/scoped_java_ref.h"
#include "lb/android/jni_headers/LoadProgress_jni.h"
#include "lb/browser/tabs/load_progress.h"

namespace lb {

using base::android::ScopedJavaLocalRef;

namespace {

ScopedJavaLocalRef<jdoubleArray> ToJava(JNIEnv* env, const LoadProgressLine& line) {
  // LoadProgress.Natives: {visible, fraction, finishing}, each true as 1.
  const std::vector<double> values = {line.visible ? 1.0 : 0.0, line.fraction,
                                      line.finishing ? 1.0 : 0.0};
  return base::android::ToJavaDoubleArray(env, values);
}

LoadProgress WithLine(bool visible, double fraction, bool finishing) {
  LoadProgress progress;
  progress.Restore({.visible = visible, .fraction = fraction, .finishing = finishing});
  return progress;
}

}  // namespace

static int32_t JNI_LoadProgress_Height(JNIEnv* env) {
  return LoadProgressHeight();
}

static int64_t JNI_LoadProgress_GrowMs(JNIEnv* env) {
  return LoadProgressGrowDuration().InMilliseconds();
}

static int64_t JNI_LoadProgress_FadeMs(JNIEnv* env) {
  return LoadProgressFadeDuration().InMilliseconds();
}

static ScopedJavaLocalRef<jdoubleArray> JNI_LoadProgress_Reset(JNIEnv* env,
                                                               bool loading,
                                                               double progress) {
  LoadProgress line;
  line.Reset({.loading = loading, .progress = progress});
  return ToJava(env, line.line());
}

static ScopedJavaLocalRef<jdoubleArray> JNI_LoadProgress_Update(JNIEnv* env,
                                                                bool visible,
                                                                double fraction,
                                                                bool finishing,
                                                                bool loading,
                                                                double progress) {
  LoadProgress line = WithLine(visible, fraction, finishing);
  line.Update({.loading = loading, .progress = progress});
  return ToJava(env, line.line());
}

static ScopedJavaLocalRef<jdoubleArray> JNI_LoadProgress_FadedOut(JNIEnv* env,
                                                                  bool visible,
                                                                  double fraction,
                                                                  bool finishing) {
  LoadProgress line = WithLine(visible, fraction, finishing);
  line.FadedOut();
  return ToJava(env, line.line());
}

}  // namespace lb

DEFINE_JNI(LoadProgress)
