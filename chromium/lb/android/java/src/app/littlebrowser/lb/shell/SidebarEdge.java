// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.graphics.Rect;
import android.os.Bundle;
import android.view.Gravity;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.FrameLayout;

import org.chromium.base.Callback;
import org.chromium.base.ContextUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import java.util.List;

/**
 * The hidden tablet sidebar's edge (docs/ux.md §2 and §10, Tablets). Hidden, nothing of the
 * sidebar is on screen; a swipe from the window's left edge, or a mouse resting on it, slides the
 * sidebar in over the page, at its full width. Slid in, a tap on the page, or the mouse moving
 * onto the page, slides it out again. The middle of the left edge is taken from Android's Back
 * gesture, so the swipe reaches the sidebar there; Back still works from the right edge and the
 * rest of the left. For accessibility services the edge is a "Show sidebar" control, and the page
 * beside the slid-in sidebar a "Hide sidebar" one. While the rail can't show at all (vertical
 * tabs off, fullscreen), the edge is gone. Chromium's rail makes it (sidebar-slide-in.patch),
 * tells it its state and slides the rail in and out when it asks.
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

    private final Activity mActivity;
    private final View mRail;
    private final Callback<Boolean> mSlideIn;
    private final View mZone;
    private int mState = SHOWN;
    private boolean mRailShown = true;
    private float mDownX = Float.NaN;
    private final View.OnLayoutChangeListener mRailMoved =
            (v, l, t, r, b, ol, ot, or, ob) -> place();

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
        // Before the view's own hover handling, which a clickable view has.
        mZone.setOnHoverListener((v, event) -> onHover(event));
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
        rail.addOnLayoutChangeListener(mRailMoved);
        mZone.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> exclude());
        place();
    }

    /** The rail's state: {@link #HIDDEN}, {@link #SLID_IN} or {@link #SHOWN}. */
    public void setState(int state) {
        if (mState == state) return;
        mState = state;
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

    /** Takes the edge away, with the rail. */
    public void destroy() {
        mRail.removeOnLayoutChangeListener(mRailMoved);
        if (mZone.getParent() instanceof ViewGroup parent) parent.removeView(mZone);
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
     * A mouse resting on the hidden sidebar's edge slides it in; once slid in, the mouse moving
     * onto the page beside it (the zone there) slides it out.
     */
    private boolean onHover(MotionEvent event) {
        if (!event.isFromSource(InputDevice.SOURCE_MOUSE)) return false;
        int action = event.getActionMasked();
        if (action != MotionEvent.ACTION_HOVER_ENTER
                && action != MotionEvent.ACTION_HOVER_MOVE) {
            return false;
        }
        if (mState == HIDDEN) {
            mSlideIn.onResult(true);
            return true;
        }
        // Not while the rail is still growing under the mouse that slid it in, at the edge.
        if (mState == SLID_IN
                && leftThePage(event.getRawX(), railRightOnScreen(), edgeRightOnScreen())) {
            mSlideIn.onResult(false);
            return true;
        }
        return false;
    }

    /**
     * Whether a mouse at {@code x} on screen has moved onto the page beside the slid-in sidebar,
     * whose right edge is at {@code railRight} on screen: past it and past the edge strip it came
     * from, which ends at {@code edge} on screen.
     */
    static boolean leftThePage(float x, int railRight, int edge) {
        return x > railRight && x > edge;
    }

    /** The right of the edge strip on screen: the window's left, wherever it is, and the strip. */
    private int edgeRightOnScreen() {
        int[] content = new int[2];
        if (mZone.getParent() instanceof View parent) parent.getLocationOnScreen(content);
        return content[0] + dp(EDGE_DP);
    }

    private int railRightOnScreen() {
        int[] rail = new int[2];
        mRail.getLocationOnScreen(rail);
        return rail[0] + mRail.getWidth();
    }

    View zoneForTesting() {
        return mZone;
    }

    private int dp(int value) {
        return Math.round(value * mRail.getResources().getDisplayMetrics().density);
    }
}
