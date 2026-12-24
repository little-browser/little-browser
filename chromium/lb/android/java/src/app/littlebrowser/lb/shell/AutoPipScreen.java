// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.profiles.Profile;

import app.littlebrowser.lb.media.AutoPip;

import java.util.Map;
import java.util.WeakHashMap;

/**
 * First run's auto-PiP question on Android (docs/ux.md §12; auto-PiP is docs/design.md §7.10): a
 * full screen over the window, "Pop out playing videos when you switch away?", On or Off with the
 * profile's setting chosen (On, Chromium's default, whose Ask counts as Allow). It can't
 * be skipped: Use this, its only button, sets the choice, and so does Back. Asked once per profile
 * (lb.auto_pip_asked, as the desktop's, by lb-core's setting_question rule: on a new profile, or on
 * the first window after the update that brought it), between the auto-archive and password
 * manager questions, and recorded as asked only once answered: a window that goes first
 * (recreated, or the app ended) leaves it to be asked again. One window asks a profile at a time. {@code
 * done} runs once it is answered, or at once when it isn't asked.
 */
@NullMarked
final class AutoPipScreen extends QuestionScreen {
    /** The choices' labels: on, then off. */
    static final int[] CHOICES = {R.string.lb_auto_pip_on, R.string.lb_auto_pip_off};

    private final Profile mProfile;

    // The screen asking each profile now, in any window: the question is the profile's.
    private static final Map<Profile, AutoPipScreen> sAsking = new WeakHashMap<>();

    /**
     * Asks over {@code activity} unless {@code profile} was asked before, or another window is
     * asking it; returns the screen shown, or null.
     */
    static @Nullable AutoPipScreen maybeShow(Activity activity, Profile profile, Runnable done) {
        if (!AutoPip.shouldAsk(profile) || sAsking.containsKey(profile)) {
            done.run();
            return null;
        }
        AutoPipScreen screen = new AutoPipScreen(activity, profile, done);
        screen.show();
        return screen;
    }

    AutoPipScreen(Activity activity, Profile profile, Runnable done) {
        super(
                activity,
                R.string.lb_auto_pip_title,
                R.string.lb_auto_pip_intro,
                CHOICES,
                AutoPip.isOn(profile) ? 0 : 1,
                done);
        mProfile = profile;
    }

    /** The chosen value becomes the setting, and the question is answered. */
    @Override
    void onUse(int index) {
        if (index >= 0) AutoPip.setOn(mProfile, index == 0);
        AutoPip.markAsked(mProfile);
        dismiss();
    }

    @Override
    void onAsking(boolean asking) {
        if (asking) {
            sAsking.put(mProfile, this);
        } else {
            sAsking.remove(mProfile);
        }
    }
}
