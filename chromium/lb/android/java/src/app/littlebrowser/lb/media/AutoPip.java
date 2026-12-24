// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.media;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.content_public.browser.WebContents;

import app.littlebrowser.lb.lock.BrowserLock;

import org.jni_zero.JNINamespace;
import org.jni_zero.JniType;
import org.jni_zero.NativeMethods;

/**
 * Auto-PiP for any playing video (docs/design.md §7.10, docs/ux.md §12): its setting, whether a
 * video playing with sound pops out when the user switches tab or space or leaves the app, which is
 * Chromium's "auto-picture-in-picture" content setting (on unless Block); its first-run question,
 * asked once per profile, on a new profile or on the first window after the update that brought
 * auto-PiP; and leaving the app, which takes the whole app into picture-in-picture for the shown
 * tab's video, as Chromium does for a fullscreen video (Android lets no app open the video-only
 * window once the user has left it). The native side is chromium/lb/android/media/auto_pip_android.cc, over the rules the desktop uses too
 * (lb/browser/media/auto_pip.h).
 */
@NullMarked
@JNINamespace("lb")
public final class AutoPip {
    private AutoPip() {}

    /** Whether to ask {@code profile} the question now. */
    public static boolean shouldAsk(Profile profile) {
        return AutoPipJni.get().shouldAsk(profile);
    }

    /** Records the question as asked in {@code profile}, whatever the answer. */
    public static void markAsked(Profile profile) {
        AutoPipJni.get().markAsked(profile);
    }

    /** Whether playing videos pop out in {@code profile} (the setting's default for every site). */
    public static boolean isOn(Profile profile) {
        return AutoPipJni.get().isOn(profile);
    }

    /** Turns auto-PiP on or off for every site of {@code profile} but those set on their own. */
    public static void setOn(Profile profile, boolean on) {
        AutoPipJni.get().setOn(profile, on);
    }

    /**
     * Whether leaving the app now (Home, or another app) should take it into picture-in-picture for
     * the video of {@code tab}, the shown one: a video auto-PiP would pop out of it on a tab switch
     * (Chromium's {@code FullscreenVideoPictureInPictureController} asks, for a video that isn't
     * fullscreen).
     */
    public static boolean canPopOutOnLeave(@Nullable WebContents tab) {
        return tab != null && !tab.isDestroyed() && AutoPipJni.get().canPopOutOnLeave(tab);
    }

    /**
     * Whether Chromium's {@code FullscreenVideoPictureInPictureController} takes the app into
     * picture-in-picture: for a fullscreen video that allows it ({@code fullscreenVideoAllowed}),
     * as Chromium does, or, on leaving the app ({@code leaving}), for the shown tab's video that
     * auto-PiP would pop out, unless something of the app's covers that tab ({@code tabCovered}:
     * the window would shrink with it instead of the video). Not while the browser is locked: the
     * lock screen covers whatever plays.
     */
    public static boolean takesAppToPictureInPicture(
            boolean fullscreenVideoAllowed,
            boolean leaving,
            boolean tabCovered,
            @Nullable WebContents tab) {
        if (BrowserLock.supported() && BrowserLock.locked()) return false;
        return fullscreenVideoAllowed || (leaving && !tabCovered && canPopOutOnLeave(tab));
    }

    @NativeMethods
    public interface Natives {
        boolean shouldAsk(@JniType("Profile*") Profile profile);

        void markAsked(@JniType("Profile*") Profile profile);

        boolean isOn(@JniType("Profile*") Profile profile);

        void setOn(@JniType("Profile*") Profile profile, boolean on);

        boolean canPopOutOnLeave(WebContents tab);
    }

    public static void setNativesForTesting(Natives natives) {
        AutoPipJni.setInstanceForTesting(natives);
    }
}
