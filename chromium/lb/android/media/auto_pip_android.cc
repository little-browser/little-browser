// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The native side of app.littlebrowser.lb.media.AutoPip: auto-PiP's setting (Chromium's
// "auto-picture-in-picture" content setting) and the question's rule
// (lb/browser/media/auto_pip.h, tested by lb_unittests) for a profile, and whether leaving the app
// should take it into picture-in-picture for a tab's video (Chromium's AutoPictureInPictureTabHelper,
// chromium/patches/auto-pip-leave-app.patch). This file only gathers the state and converts types.

#include <jni.h>

#include "base/android/scoped_java_ref.h"

#include "chrome/browser/browser_process.h"
#include "chrome/browser/content_settings/host_content_settings_map_factory.h"
#include "chrome/browser/picture_in_picture/auto_picture_in_picture_tab_helper.h"
#include "chrome/browser/profiles/profile.h"
#include "components/prefs/pref_service.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/media/auto_pip.h"

// Must come after all headers that specialize FromJniType() / ToJniType().
#include "lb/android/jni_headers/AutoPip_jni.h"

namespace lb {

static bool JNI_AutoPip_ShouldAsk(JNIEnv* env, Profile* profile) {
  return ShouldAskAutoPip(*profile->GetPrefs(), *g_browser_process->local_state(),
                          profile->GetBaseName().AsUTF8Unsafe(), profile->IsOffTheRecord());
}

static void JNI_AutoPip_MarkAsked(JNIEnv* env, Profile* profile) {
  MarkAutoPipAsked(*profile->GetPrefs());
}

static bool JNI_AutoPip_IsOn(JNIEnv* env, Profile* profile) {
  return AutoPipOn(*HostContentSettingsMapFactory::GetForProfile(profile));
}

static void JNI_AutoPip_SetOn(JNIEnv* env, Profile* profile, bool on) {
  SetAutoPipOn(*HostContentSettingsMapFactory::GetForProfile(profile), on);
}

static bool JNI_AutoPip_CanPopOutOnLeave(JNIEnv* env,
                                         const base::android::JavaRef<jobject>& java_tab) {
  content::WebContents* tab = content::WebContents::FromJavaWebContents(java_tab);
  auto* helper = tab ? AutoPictureInPictureTabHelper::FromWebContents(tab) : nullptr;
  return helper && helper->CanPopOutWhenAppLeaves();
}

}  // namespace lb

DEFINE_JNI(AutoPip)
