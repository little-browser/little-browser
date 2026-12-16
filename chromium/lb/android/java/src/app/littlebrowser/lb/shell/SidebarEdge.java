// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.SharedPreferences;
import android.graphics.Rect;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.FrameLayout;
import android.widget.Toast;

import org.chromium.base.Callback;
import org.chromium.base.ContextUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import java.util.List;

/**
 * The hidden tablet sidebar's edge (docs/ux.md §2 and §10, Tablets). Hidden, nothing of the
 * sidebar is on screen but a grip in the page's left margin, in the shown space's colour; a swipe from the window's left edge,
 * or a tap on the grip, slides the sidebar in over the page, at its full width. A tap on the bare
 * edge doesn't, nor does a pointer resting there: a tablet is touched, and the grip shows where to
 * start. Slid in, a tap on the page slides it out again. Each time it hides the grip nudges; the
 * first time a notice also says how to bring it back. Shown, a faint grip on its edge says it can be
 * dragged wider. The middle of the left edge is taken from Android's Back gesture, so the swipe
 * reaches the sidebar there; Back still works from the right edge and the rest of the left. For
 * accessibility services the grip is a "Show sidebar" control, and the page beside the slid-in
 * sidebar a "Hide sidebar" one. While the rail can't show at all (vertical tabs off, fullscreen),
 * the edge is gone. Chromium's rail makes it (sidebar-slide-in.patch), tells it its state and
 * slides the rail in and out when it asks.
 */
@NullMarked
public final class SidebarEdge {
    /** The rail's state, as the sidebar sees it. */
    public static final int HIDDEN = 0;

    public static final int SLID_IN = 1;
    public static final int SHOWN = 2;

    /** The edge zone's width, the page's margin. */
    static final int EDGE_DP = 8;

    /** How far a swipe from the edge goes before it slides the sidebar in. */
    static final int SWIPE_DP = 16;

    /** The height of the left edge taken from Android's Back gesture, at most Android's 200 dp. */
    static final int EXCLUSION_DP = 200;

    /** The hidden sidebar's grip: its pill, and the margin around it a tap still reaches. */
    static final int GRIP_WIDTH_DP = 5;

    static final int GRIP_HEIGHT_DP = 56;
    static final int GRIP_TOUCH_DP = 24;

    /** The shown sidebar's width grip, faint, on its edge. */
    static final int WIDTH_GRIP_WIDTH_DP = 4;

    static final int WIDTH_GRIP_HEIGHT_DP = 40;

    /** Whether the first hide's notice was shown (an app preference: once for the app). */
    static final String HIDE_NOTICE_PREF = "lb_sidebar_hide_notice_shown";

    private final Activity mActivity;
    private final View mRail;
    private final Callback<Boolean> mSlideIn;
    private final View mZone;
    private final View mGrip;
    private final GradientDrawable mGripPill;
    private final View mWidthGrip;
    private int mState = SHOWN;
    private boolean mRailShown = true;
    private float mDownX = Float.NaN;
    private final View.OnLayoutChangeListener mRailMoved =
            (v, l, t, r, b, ol, ot, or, ob) -> onRailMoved(r - l, or - ol);

    /**
     * Adds the edge to the window of {@code rail}; {@code slideIn} slides the rail in (true) or
     * out (false). Null where the rail has no window to add it to.
     */
    public static @Nullable SidebarEdge attach(View rail, Callback<Boolean> slideIn) {
        Activity activity = ContextUtils.activityFromContext(rail.getContext());
        if (activity == null) return null;
        ViewGroup content = activity.findViewById(android.R.id.content);
        if (content == null) return null;
        SidebarEdge edge = new SidebarEdge(activity, content, rail, slideIn);
        activity.getWindow().getDecorView().setTag(R.id.lb_sidebar_edge, edge);
        return edge;
    }

    private SidebarEdge(
            Activity activity, ViewGroup content, View rail, Callback<Boolean> slideIn) {
        mActivity = activity;
        mRail = rail;
        mSlideIn = slideIn;
        mZone = new View(content.getContext());
        mZone.setOnTouchListener((v, event) -> onTouch(event));
        // What a click from an accessibility service does; touches are onTouch's, and the zone
        // isn't clickable to them, so a tap beside the slid-in sidebar goes through it.
        mZone.setAccessibilityDelegate(
                new View.AccessibilityDelegate() {
                    @Override
                    public void onInitializeAccessibilityNodeInfo(
                            View host, AccessibilityNodeInfo info) {
                        super.onInitializeAccessibilityNodeInfo(host, info);
                        info.setClickable(true);
                        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK);
                    }

                    @Override
                    public boolean performAccessibilityAction(
                            View host, int action, @Nullable Bundle args) {
                        if (action != AccessibilityNodeInfo.ACTION_CLICK) {
                            return super.performAccessibilityAction(host, action, args);
                        }
                        mSlideIn.onResult(mState == HIDDEN);
                        return true;
                    }
                });
        // The rail is on the window's left in every layout direction, and so is its edge.
        FrameLayout.LayoutParams params =
                new FrameLayout.LayoutParams(dp(EDGE_DP), ViewGroup.LayoutParams.MATCH_PARENT);
        params.gravity = Gravity.TOP | Gravity.LEFT;
        content.addView(mZone, params);
        // The grip, over the zone: a swipe from it slides the sidebar in, as from the edge, and so
        // does a tap on it.
        mGrip = new View(content.getContext());
        mGripPill = pill(0x66);
        mGrip.setOnTouchListener((v, event) -> onGripTouch(event));
        mGrip.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        // The pill sits in the page's left margin, centred in it; its touch target reaches over the
        // page's edge.
        int gripLeft = gripLeft(dp(PageFrame.MARGIN_DP), dp(GRIP_WIDTH_DP));
        int gripRight = dp(GRIP_TOUCH_DP) - gripLeft - dp(GRIP_WIDTH_DP);
        FrameLayout.LayoutParams gripParams =
                new FrameLayout.LayoutParams(dp(GRIP_TOUCH_DP), dp(GRIP_HEIGHT_DP + 16));
        gripParams.gravity = Gravity.CENTER_VERTICAL | Gravity.LEFT;
        // The pill is drawn inset in its touch target, which reaches a little around it.
        mGrip.setBackground(
                new android.graphics.drawable.InsetDrawable(
                        mGripPill, gripLeft, dp(8), gripRight, dp(8)));
        content.addView(mGrip, gripParams);
        // The width grip: only drawn, so the drag reaches Chromium's resize handle under it.
        mWidthGrip = new View(content.getContext());
        GradientDrawable widthPill = pill(0x33);
        mWidthGripRest = widthPill.getColor() == null ? 0 : widthPill.getColor().getDefaultColor();
        mWidthGrip.setBackground(widthPill);
        mWidthGrip.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        FrameLayout.LayoutParams widthParams =
                new FrameLayout.LayoutParams(dp(WIDTH_GRIP_WIDTH_DP), dp(WIDTH_GRIP_HEIGHT_DP));
        widthParams.gravity = Gravity.CENTER_VERTICAL | Gravity.LEFT;
        content.addView(mWidthGrip, widthParams);
        rail.addOnLayoutChangeListener(mRailMoved);
        mZone.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> exclude());
        place();
    }

    /**
     * Whether a rail in {@code state} ({@link #stateFor}) can be resized: only the shown sidebar
     * can, by its width grip. Hidden, the rail has no edge beside the page to drag, and slid in it
     * is over the page; Chromium shows no resize handle on it then
     * (android/patches/sidebar-slide-in.patch).
     */
    public static boolean resizable(int state) {
        return state == SHOWN;
    }

    /**
     * Where the hidden sidebar's grip, {@code pill} wide, starts from the window's left edge:
     * centred in the page's left margin, {@code margin} wide, and never over the page.
     */
    static int gripLeft(int margin, int pill) {
        return Math.max(0, (margin - pill) / 2);
    }

    /** The rail's state: {@link #HIDDEN}, {@link #SLID_IN} or {@link #SHOWN}. */
    public void setState(int state) {
        if (mState == state) return;
        int was = mState;
        mState = state;
        // Each hide nudges the grip; the first also says what to do, once.
        if (was == SHOWN && state == HIDDEN) {
            SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
            boolean notice = firstHide(was, state, prefs.getBoolean(HIDE_NOTICE_PREF, false));
            if (notice) prefs.edit().putBoolean(HIDE_NOTICE_PREF, true).apply();
            nudge(notice);
        }
        mDownX = Float.NaN;
        place();
        exclude();
    }

    /**
     * Whether the rail can show at all: not while vertical tabs are off or the page is fullscreen,
     * when the edge is gone.
     */
    public void setRailShown(boolean shown) {
        if (mRailShown == shown) return;
        mRailShown = shown;
        // A slid-in sidebar slides out with it: it isn't slid in again when the rail is back.
        if (!shown && mState == SLID_IN) mSlideIn.onResult(false);
        mDownX = Float.NaN;
        place();
        exclude();
    }

    /**
     * The rail's state ({@link #HIDDEN}, {@link #SLID_IN} or {@link #SHOWN}): shown unless the
     * user hid it or the window is too narrow to show it beside the page ({@code forcedCollapsed});
     * hidden, slid in over the page while {@code hoverExpanded} (a swipe or a mouse at the edge),
     * in a narrow window too.
     */
    public static int railState(
            boolean forcedCollapsed, boolean collapsedByUser, boolean hoverExpanded) {
        if (!forcedCollapsed && !collapsedByUser) return SHOWN;
        return hoverExpanded ? SLID_IN : HIDDEN;
    }

    /**
     * The edge's state for the rail's: {@code collapsed} (hidden), {@code hoverExpanded} (slid in
     * over the page) or neither (shown).
     */
    public static int stateFor(boolean collapsed, boolean hoverExpanded) {
        if (hoverExpanded) return SLID_IN;
        return collapsed ? HIDDEN : SHOWN;
    }

    /** Slides the sidebar of {@code activity}'s window out if it is slid in. */
    static void slideOut(Activity activity) {
        Object edge = activity.getWindow().getDecorView().getTag(R.id.lb_sidebar_edge);
        if (edge instanceof SidebarEdge sidebarEdge && sidebarEdge.mState == SLID_IN) {
            sidebarEdge.mSlideIn.onResult(false);
        }
    }

    /**
     * A tab picked in the sidebar of {@code activity}'s window: picking it says which page to see,
     * so a slid-in sidebar slides out from over it, as nothing else on a touch screen tells it the
     * user is done with it (docs/ux.md §10, Tablets). A shown or hidden sidebar stays as it is.
     */
    public static void tabPicked(@Nullable Activity activity) {
        if (activity != null) slideOut(activity);
    }

    /**
     * Whether the change from {@code was} to {@code state} is the first hide, whose notice hasn't
     * been shown ({@code noticeShown}): shown, then hidden.
     */
    static boolean firstHide(int was, int state, boolean noticeShown) {
        return !noticeShown && was == SHOWN && state == HIDDEN;
    }

    /** A hide: the grip nudges right and back; with {@code notice}, a notice says what to do. */
    private void nudge(boolean notice) {
        mGrip.animate()
                .translationX(dp(8))
                .setDuration(180)
                .withEndAction(() -> mGrip.animate().translationX(0).setDuration(180));
        if (notice) {
            Toast.makeText(mActivity, R.string.lb_sidebar_swipe_notice, Toast.LENGTH_LONG).show();
        }
    }

    /** The edge of {@code activity}'s window, if it has one. */
    static @Nullable SidebarEdge of(Activity activity) {
        return activity.getWindow().getDecorView().getTag(R.id.lb_sidebar_edge)
                        instanceof SidebarEdge edge
                ? edge
                : null;
    }

    /**
     * Where the page area starts in the window, from its left: the shown sidebar's right edge, or
     * 0 while the sidebar is hidden or slid in over the page.
     */
    int pageLeft() {
        return mRailShown && mState == SHOWN ? railRight() : 0;
    }

    /** The hidden sidebar's grip in {@code color}, the shown space's. */
    void setGripColor(int color) {
        mGripPill.setColor(color);
        mGripColor = color;
    }

    private int mGripColor;

    /** The width grip's colour at rest, faint. */
    private int mWidthGripRest;

    /**
     * Whether the rail going from {@code oldWidth} to {@code width} px wide while in {@code state}
     * is its width being dragged: shown, and laid out before.
     */
    static boolean widthDragged(int state, int width, int oldWidth) {
        return state == SHOWN && oldWidth > 0 && width != oldWidth;
    }

    /** The rail moved or resized: a drag of its width colours the width grip until it rests. */
    private void onRailMoved(int width, int oldWidth) {
        if (widthDragged(mState, width, oldWidth)
                && mWidthGrip.getBackground() instanceof GradientDrawable pill) {
            pill.setColor(mGripColor != 0 ? mGripColor : mWidthGripRest);
            mWidthGrip.removeCallbacks(mRestWidthGrip);
            mWidthGrip.postDelayed(mRestWidthGrip, WIDTH_GRIP_REST_MS);
        }
        place();
    }

    /** How long after the last change of width the width grip goes back to faint. */
    static final int WIDTH_GRIP_REST_MS = 300;

    private final Runnable mRestWidthGrip = this::restWidthGrip;

    private void restWidthGrip() {
        if (mWidthGrip.getBackground() instanceof GradientDrawable pill) {
            pill.setColor(mWidthGripRest);
        }
    }

    int widthGripColorForTesting() {
        return mWidthGrip.getBackground() instanceof GradientDrawable pill
                && pill.getColor() != null
                ? pill.getColor().getDefaultColor()
                : 0;
    }

    int gripColorForTesting() {
        return mGripColor;
    }

    /** Takes the edge away, with the rail. */
    public void destroy() {
        mRail.removeOnLayoutChangeListener(mRailMoved);
        if (mZone.getParent() instanceof ViewGroup parent) parent.removeView(mZone);
        if (mGrip.getParent() instanceof ViewGroup parent) parent.removeView(mGrip);
        if (mWidthGrip.getParent() instanceof ViewGroup parent) parent.removeView(mWidthGrip);
        if (mActivity.getWindow().getDecorView().getTag(R.id.lb_sidebar_edge) == this) {
            mActivity.getWindow().getDecorView().setTag(R.id.lb_sidebar_edge, null);
        }
    }

    /**
     * Where the zone is: hidden, a strip along the left edge; slid in, the rest of the window
     * right of the sidebar, where a tap slides it out; shown, or with no rail to show, nowhere.
     */
    private void place() {
        boolean there = mRailShown && mState != SHOWN;
        mZone.setVisibility(there ? View.VISIBLE : View.GONE);
        mGrip.setVisibility(mRailShown && mState == HIDDEN ? View.VISIBLE : View.GONE);
        mWidthGrip.setVisibility(mRailShown && mState == SHOWN ? View.VISIBLE : View.GONE);
        if (mWidthGrip.getLayoutParams() instanceof FrameLayout.LayoutParams widthParams) {
            int left = Math.max(0, railRight() - dp(WIDTH_GRIP_WIDTH_DP) - dp(2));
            if (widthParams.leftMargin != left) {
                widthParams.leftMargin = left;
                mWidthGrip.setLayoutParams(widthParams);
            }
        }
        mZone.setContentDescription(
                mActivity.getString(
                        mState == SLID_IN ? R.string.lb_hide_sidebar : R.string.lb_show_sidebar));
        if (!(mZone.getLayoutParams() instanceof FrameLayout.LayoutParams params)) return;
        int start = mState == SLID_IN ? railRight() : 0;
        int width = mState == SLID_IN ? ViewGroup.LayoutParams.MATCH_PARENT : dp(EDGE_DP);
        if (params.leftMargin == start && params.width == width) return;
        params.leftMargin = start;
        params.width = width;
        mZone.setLayoutParams(params);
    }

    private int railRight() {
        int[] rail = new int[2];
        int[] zoneParent = new int[2];
        mRail.getLocationInWindow(rail);
        if (mZone.getParent() instanceof View parent) parent.getLocationInWindow(zoneParent);
        return Math.max(0, rail[0] + mRail.getWidth() - zoneParent[0]);
    }

    /** Takes the middle of the strip from Android's Back gesture while the sidebar is hidden. */
    private void exclude() {
        if (mState != HIDDEN || !mRailShown) {
            mZone.setSystemGestureExclusionRects(List.of());
            return;
        }
        mZone.setSystemGestureExclusionRects(
                List.of(exclusion(mZone.getWidth(), mZone.getHeight(), dp(EXCLUSION_DP))));
    }

    /**
     * The band of a strip {@code width} by {@code height} taken from Back: its middle, at most
     * {@code most} high.
     */
    static Rect exclusion(int width, int height, int most) {
        int band = Math.min(height, most);
        int top = (height - band) / 2;
        return new Rect(0, top, width, top + band);
    }

    /**
     * What a touch on the zone does: a swipe right from the edge slides the sidebar in; a touch
     * beside the slid-in sidebar slides it out and goes on to what is there (the page, a sheet, a
     * dialog), as a click beside it does on the desktop.
     */
    private boolean onTouch(MotionEvent event) {
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN -> {
                if (mState == SLID_IN) {
                    mSlideIn.onResult(false);
                    return false;
                }
                mDownX = event.getRawX();
            }
            case MotionEvent.ACTION_MOVE -> {
                if (mState == HIDDEN && slides(mDownX, event.getRawX(), dp(SWIPE_DP))) {
                    mDownX = Float.NaN;
                    mSlideIn.onResult(true);
                }
            }
            case MotionEvent.ACTION_UP -> mDownX = Float.NaN;
            case MotionEvent.ACTION_CANCEL -> mDownX = Float.NaN;
            default -> {}
        }
        return true;
    }

    /** Whether a touch that went down at {@code downX} and is now at {@code x} is a swipe in. */
    static boolean slides(float downX, float x, int distance) {
        return !Float.isNaN(downX) && x - downX >= distance;
    }

    /**
     * A touch on the grip: a swipe slides the sidebar in, as from the edge, and so does a tap
     * (let go where it went down, without a swipe).
     */
    private boolean onGripTouch(MotionEvent event) {
        boolean down = !Float.isNaN(mDownX);
        onTouch(event);
        if (event.getActionMasked() == MotionEvent.ACTION_UP && down && mState == HIDDEN) {
            mSlideIn.onResult(true);
        }
        return true;
    }

    /** A rounded pill in the text colour at {@code alpha}, inset by the view's padding. */
    private GradientDrawable pill(int alpha) {
        GradientDrawable pill = new GradientDrawable();
        pill.setCornerRadius(dp(4));
        android.content.res.TypedArray a =
                mActivity.obtainStyledAttributes(new int[] {android.R.attr.textColorPrimary});
        int text = a.getColor(0, 0xFF000000);
        a.recycle();
        pill.setColor((text & 0x00FFFFFF) | (alpha << 24));
        return pill;
    }

    View zoneForTesting() {
        return mZone;
    }

    View gripForTesting() {
        return mGrip;
    }

    GradientDrawable gripPillForTesting() {
        return mGripPill;
    }

    View widthGripForTesting() {
        return mWidthGrip;
    }

    private int dp(int value) {
        return Math.round(value * mRail.getResources().getDisplayMetrics().density);
    }
}
