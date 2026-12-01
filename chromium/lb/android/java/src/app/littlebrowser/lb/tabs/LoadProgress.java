// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import org.chromium.build.annotations.NullMarked;
import org.jni_zero.JNINamespace;
import org.jni_zero.NativeMethods;

/**
 * The load progress line's state (docs/ux.md §2), fed with the shown page's load: what the line
 * shows. Its rules are lb-core's (lb_core::load_progress), which the desktop shares, through
 * lb::LoadProgress (lb/android/tabs/load_progress_android.cc); this class only keeps the state.
 */
@JNINamespace("lb")
@NullMarked
public final class LoadProgress {
    private boolean mVisible;
    private double mFraction;
    private boolean mFinishing;

    /** The line's height in dp. */
    public static int heightDp() {
        return LoadProgressJni.get().height();
    }

    /** How long the line takes to catch up with the page's progress, in milliseconds. */
    public static long growMs() {
        return LoadProgressJni.get().growMs();
    }

    /** How long the line takes to fade out once the load is done, in milliseconds. */
    public static long fadeMs() {
        return LoadProgressJni.get().fadeMs();
    }

    /**
     * Another page is shown: the line shows its load as it is ({@code loading} a new document,
     * {@code progress} 0 to 1), with no fade from the page shown before.
     */
    public void reset(boolean loading, double progress) {
        take(LoadProgressJni.get().reset(loading, progress));
    }

    /**
     * The shown page's load changed: a load that starts shows the line at its progress; one going
     * on only grows it; one that ends fills it and fades it out.
     */
    public void update(boolean loading, double progress) {
        take(LoadProgressJni.get().update(mVisible, mFraction, mFinishing, loading, progress));
    }

    /** The fade is over: the line is gone, unless a new load started meanwhile. */
    public void fadedOut() {
        take(LoadProgressJni.get().fadedOut(mVisible, mFraction, mFinishing));
    }

    public boolean isVisible() {
        return mVisible;
    }

    /** How much of the page's width the line fills, 0 to 1. */
    public double fraction() {
        return mFraction;
    }

    /** The load is done: the line is full and fades out. */
    public boolean isFinishing() {
        return mFinishing;
    }

    private void take(double[] line) {
        mVisible = line[0] != 0;
        mFraction = line[1];
        mFinishing = line[2] != 0;
    }

    @NativeMethods
    public interface Natives {
        int height();

        long growMs();

        long fadeMs();

        /** The line, as {visible, fraction, finishing}, each true as 1. */
        double[] reset(boolean loading, double progress);

        double[] update(
                boolean visible,
                double fraction,
                boolean finishing,
                boolean loading,
                double progress);

        double[] fadedOut(boolean visible, double fraction, boolean finishing);
    }
}
