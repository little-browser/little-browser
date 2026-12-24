// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.spaces.ArchiveStore;

/**
 * First run's auto-archive question on Android (docs/ux.md §12; auto-archive is §6): a full
 * screen over the window, "Tidy up unused tabs?", with the four choices and the setting's value
 * chosen. It can't be skipped: Use this, its only button, sets the choice, and so does Back.
 * Asked once per browser (lb.auto_archive_asked, as the desktop's, by lb-core's
 * setting_question rule: on the first run, or on the first window after the update that brought
 * it), between the search engine and password manager questions, and recorded as asked only once
 * answered: a window that goes first (recreated, or the app ended) leaves it to be asked again.
 * One window asks at a time. {@code done} runs once it is answered, or at once when it isn't
 * asked.
 */
@NullMarked
final class AutoArchiveScreen extends QuestionScreen {
    /** The choices' labels, in the setting's order (ArchiveStore.DAY to NEVER). */
    static final int[] CHOICES = {
        R.string.lb_archive_day,
        R.string.lb_archive_week,
        R.string.lb_archive_month,
        R.string.lb_archive_never
    };

    // The screen asking now, in any window.
    private static @Nullable AutoArchiveScreen sAsking;

    /**
     * Asks over {@code activity} unless it was asked before, or another window is asking it;
     * returns the screen shown, or null.
     */
    static @Nullable AutoArchiveScreen maybeShow(Activity activity, Runnable done) {
        if (!ArchiveStore.shouldAsk() || sAsking != null) {
            done.run();
            return null;
        }
        AutoArchiveScreen screen = new AutoArchiveScreen(activity, done);
        screen.show();
        return screen;
    }

    AutoArchiveScreen(Activity activity, Runnable done) {
        super(
                activity,
                R.string.lb_auto_archive_title,
                R.string.lb_auto_archive_intro,
                CHOICES,
                ArchiveStore.setting(),
                done);
    }

    /** The chosen value becomes the setting, and the question is answered. */
    @Override
    void onUse(int index) {
        if (index >= 0) ArchiveStore.setSetting(index);
        ArchiveStore.markAsked();
        dismiss();
    }

    @Override
    void onAsking(boolean asking) {
        sAsking = asking ? this : null;
    }
}
