// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.app.Activity;
import android.graphics.Color;
import android.view.animation.DecelerateInterpolator;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.tabs.LoadProgress;

/**
 * The load progress line (docs/ux.md §2): while the shown page loads, a thin line in the shown
 * space's colour runs along the page's edge as far as the page has loaded; it never runs back
 * during a load, and when the load is done it fills and fades out. With reduced motion it jumps
 * to each step and goes without a fade. What it shows is lb-core's ({@link LoadProgress}); this
 * class animates it. The window's compositor draws it with the page (load-progress-line.patch):
 * on a phone along the bar's edge of the page, on a tablet just above the framed page.
 */
@NullMarked
public final class LoadProgressLine {
    /** Where the line runs: just above the page, which the frame leaves room for. */
    public static final int EDGE_ABOVE = 0;

    /** Along the page's top edge, under a bar above it. */
    public static final int EDGE_TOP = 1;

    /** Along the page's bottom edge, over a bar below it. */
    public static final int EDGE_BOTTOM = 2;

    /** The gap between the line and a framed page, in dp. */
    public static final int GAP_DP = 3;

    private final Activity mActivity;
    private final LoadProgress mProgress = new LoadProgress();
    private float mFraction;
    private float mAlpha;
    private int mColor = Color.GRAY;
    private @Nullable Runnable mOnChange;
    private @Nullable ValueAnimator mGrow;
    private @Nullable ValueAnimator mFade;

    private LoadProgressLine(Activity activity) {
        mActivity = activity;
    }

    /** Adds the line to {@code activity}'s window, hidden until a page loads. */
    public static LoadProgressLine attach(Activity activity) {
        LoadProgressLine line = new LoadProgressLine(activity);
        activity.getWindow().getDecorView().setTag(R.id.lb_load_progress_line, line);
        return line;
    }

    /** The line of {@code activity}'s window, which its shell adds (LbPhoneShell). */
    public static @Nullable LoadProgressLine of(@Nullable Activity activity) {
        if (activity == null || activity.getWindow() == null) return null;
        Object line = activity.getWindow().getDecorView().getTag(R.id.lb_load_progress_line);
        return line instanceof LoadProgressLine ? (LoadProgressLine) line : null;
    }

    /** Runs {@code onChange} whenever the line changes, for the window to draw it again. */
    public void setOnChange(@Nullable Runnable onChange) {
        mOnChange = onChange;
    }

    /** The shown space's colour, which the line takes. */
    void setColor(int color) {
        if (mColor == color) return;
        mColor = color;
        changed();
    }

    /**
     * Another page is shown (a tab switch): its load as it is, {@code loading} a new document and
     * {@code progress} 0 to 1, straight away, with no fade from the page shown before.
     */
    void show(boolean loading, double progress) {
        cancel();
        mProgress.reset(loading, progress);
        mFraction = (float) mProgress.fraction();
        mAlpha = mProgress.isVisible() ? 1 : 0;
        changed();
    }

    /** The shown page's load changed. */
    void update(boolean loading, double progress) {
        boolean wasShowingALoad = mProgress.isVisible() && !mProgress.isFinishing();
        boolean wasFinishing = mProgress.isFinishing();
        mProgress.update(loading, progress);
        if (!mProgress.isVisible()) return;
        float target = (float) mProgress.fraction();
        if (mProgress.isFinishing()) {
            if (!wasFinishing) finish(target);
            return;
        }
        // A load going on, or a new one, also while the last one fades.
        cancelFade();
        mAlpha = 1;
        if (!wasShowingALoad || !animates()) {
            // A new load shows at its own progress straight away; reduced motion jumps.
            cancelGrow();
            mFraction = target;
            changed();
        } else if (target > mFraction) {
            grow(target, null);
        }
    }

    /** Fills the line, then fades it out. */
    private void finish(float target) {
        if (!animates()) {
            cancel();
            mProgress.fadedOut();
            mFraction = 0;
            mAlpha = 0;
            changed();
            return;
        }
        grow(target, this::fade);
    }

    private void grow(float target, @Nullable Runnable then) {
        cancelGrow();
        ValueAnimator grow = ValueAnimator.ofFloat(mFraction, target);
        grow.setDuration(LoadProgress.growMs());
        grow.setInterpolator(new DecelerateInterpolator());
        grow.addUpdateListener(
                a -> {
                    mFraction = (float) a.getAnimatedValue();
                    changed();
                });
        grow.addListener(
                new AnimatorListenerAdapter() {
                    private boolean mCancelled;

                    @Override
                    public void onAnimationCancel(Animator animation) {
                        mCancelled = true;
                    }

                    @Override
                    public void onAnimationEnd(Animator animation) {
                        if (mGrow == animation) mGrow = null;
                        if (!mCancelled && then != null) then.run();
                    }
                });
        mGrow = grow;
        grow.start();
    }

    private void fade() {
        cancelFade();
        ValueAnimator fade = ValueAnimator.ofFloat(mAlpha, 0f);
        fade.setDuration(LoadProgress.fadeMs());
        fade.addUpdateListener(
                a -> {
                    mAlpha = (float) a.getAnimatedValue();
                    changed();
                });
        fade.addListener(
                new AnimatorListenerAdapter() {
                    private boolean mCancelled;

                    @Override
                    public void onAnimationCancel(Animator animation) {
                        mCancelled = true;
                    }

                    @Override
                    public void onAnimationEnd(Animator animation) {
                        if (mFade == animation) mFade = null;
                        if (mCancelled) return;
                        mProgress.fadedOut();
                        if (!mProgress.isVisible()) {
                            mFraction = 0;
                            mAlpha = 0;
                            changed();
                        }
                    }
                });
        mFade = fade;
        fade.start();
    }

    private static boolean animates() {
        return ValueAnimator.areAnimatorsEnabled();
    }

    private void cancelGrow() {
        if (mGrow == null) return;
        ValueAnimator grow = mGrow;
        mGrow = null;
        grow.cancel();
    }

    private void cancelFade() {
        if (mFade == null) return;
        ValueAnimator fade = mFade;
        mFade = null;
        fade.cancel();
    }

    private void cancel() {
        cancelGrow();
        cancelFade();
    }

    private void changed() {
        if (mOnChange != null) mOnChange.run();
    }

    /** Takes the line off the window. */
    void destroy() {
        cancel();
        mOnChange = null;
        mActivity.getWindow().getDecorView().setTag(R.id.lb_load_progress_line, null);
    }

    /** How much of the page's width the line in {@code activity}'s window fills now, 0 to 1. */
    public static float fractionOf(@Nullable Activity activity) {
        LoadProgressLine line = of(activity);
        return line != null && line.mAlpha > 0 ? line.mFraction : 0;
    }

    /** The line's opacity in {@code activity}'s window now: 0 while nothing loads. */
    public static float alphaOf(@Nullable Activity activity) {
        LoadProgressLine line = of(activity);
        return line != null && line.mFraction > 0 ? line.mAlpha : 0;
    }

    /** The line's colour in {@code activity}'s window: the shown space's. */
    public static int colorOf(@Nullable Activity activity) {
        LoadProgressLine line = of(activity);
        return line != null ? line.mColor : Color.GRAY;
    }

    /** The line's height in {@code activity}'s window, in pixels. */
    public static int heightPx(Activity activity) {
        return Math.round(LoadProgress.heightDp() * density(activity));
    }

    /** The gap between the line and a framed page in {@code activity}'s window, in pixels. */
    public static int gapPx(Activity activity) {
        return Math.round(GAP_DP * density(activity));
    }

    /**
     * Where the line runs: above a framed page (a tablet's), or along the page's edge by the bar,
     * below it when the bar is at the bottom.
     */
    public static int edge(boolean framed, boolean barAtBottom) {
        if (framed) return EDGE_ABOVE;
        return barAtBottom ? EDGE_BOTTOM : EDGE_TOP;
    }

    private static float density(Activity activity) {
        return activity.getResources().getDisplayMetrics().density;
    }
}
