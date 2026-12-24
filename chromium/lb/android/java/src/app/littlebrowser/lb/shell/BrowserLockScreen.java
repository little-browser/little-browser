// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.lock.BrowserLock;

/**
 * First run's question for the lock on Android (docs/ux.md §12; the lock is "Device unlock"): a full
 * screen over the window, "Lock Little Browser when you're away?", with Don't lock chosen. It can't
 * be skipped: Use this, its only button, sets the choice, and so does Back; the lock asks for the
 * device's unlock first, and without it the question stays. Asked once per browser
 * (lb.browser_lock_asked, as the desktop's, by lb-core's setting_question rule: on the first run, or
 * on the first window after the update that brought it), on a device with a screen lock, between the
 * auto-PiP and password manager questions, and recorded as asked only once answered. One window asks
 * at a time. {@code done} runs once it is answered, or at once when it isn't asked.
 */
@NullMarked
final class BrowserLockScreen extends QuestionScreen {
    /** The choices' labels: off, then on. */
    static final int[] CHOICES = {R.string.lb_lock_ask_off, R.string.lb_lock_ask_on};

    // The device's unlock is being asked for, for Use this.
    private boolean mUnlocking;

    // The screen asking now, in any window.
    private static @Nullable BrowserLockScreen sAsking;

    /**
     * Asks over {@code activity} unless it was asked before, the device has no screen lock, or
     * another window is asking it; returns the screen shown, or null.
     */
    static @Nullable BrowserLockScreen maybeShow(Activity activity, Runnable done) {
        if (!BrowserLock.supported() || !BrowserLock.shouldAsk() || sAsking != null) {
            done.run();
            return null;
        }
        BrowserLockScreen screen = new BrowserLockScreen(activity, done);
        screen.show();
        return screen;
    }

    BrowserLockScreen(Activity activity, Runnable done) {
        super(
                activity,
                R.string.lb_lock_ask_title,
                R.string.lb_lock_ask_intro,
                CHOICES,
                /* chosen= */ 0,
                done);
    }

    /**
     * The chosen value becomes the setting, and the question is answered. Turning the lock on takes
     * the unlock: without it, it can be answered again.
     */
    @Override
    void onUse(int index) {
        if (index != 1) {
            answered();
            return;
        }
        if (mUnlocking) return;
        mUnlocking = true;
        BrowserLock.set(
                mActivity,
                BrowserLock.offered(),
                unlocked -> {
                    mUnlocking = false;
                    if (unlocked) answered();
                });
    }

    private void answered() {
        BrowserLock.markAsked();
        dismiss();
    }

    @Override
    void onAsking(boolean asking) {
        sAsking = asking ? this : null;
    }
}
