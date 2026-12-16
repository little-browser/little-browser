// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.graphics.Rect;
import android.os.SystemClock;
import android.view.Gravity;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.FrameLayout;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

/** The hidden tablet sidebar's edge: a swipe or its grip slides it in, a tap beside it out. */
@RunWith(BaseRobolectricTestRunner.class)
public class SidebarEdgeTest {
    private Activity mActivity;
    private ViewGroup mContent;
    private View mRail;
    private final List<Boolean> mSlides = new ArrayList<>();

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        mActivity.setContentView(new FrameLayout(mActivity));
        mContent = mActivity.findViewById(android.R.id.content);
        mRail = new View(mActivity);
        ((ViewGroup) mContent.getChildAt(0)).addView(mRail, new FrameLayout.LayoutParams(300, 500));
    }

    private SidebarEdge attach() {
        SidebarEdge edge = SidebarEdge.attach(mRail, mSlides::add);
        assertNotNull(edge);
        return edge;
    }

    private static MotionEvent touch(int action, float x) {
        long now = SystemClock.uptimeMillis();
        return MotionEvent.obtain(now, now, action, x, 100, 0);
    }

    private static MotionEvent mouse(int action) {
        return mouseAt(action, 2);
    }

    private static MotionEvent mouseAt(int action, float x) {
        long now = SystemClock.uptimeMillis();
        MotionEvent event = MotionEvent.obtain(now, now, action, x, 100, 0);
        event.setSource(InputDevice.SOURCE_MOUSE);
        return event;
    }

    // Only the shown sidebar can be resized: Chromium shows no resize handle on the hidden or
    // slid-in rail.
    @Test
    public void onlyTheShownSidebarIsResizable() {
        assertTrue(SidebarEdge.resizable(SidebarEdge.stateFor(false, false)));
        assertFalse(SidebarEdge.resizable(SidebarEdge.stateFor(true, false)));
        assertFalse(SidebarEdge.resizable(SidebarEdge.stateFor(true, true)));
        assertFalse(SidebarEdge.resizable(SidebarEdge.stateFor(false, true)));
    }

    @Test
    public void aSwipeFromTheHiddenSidebarsEdgeSlidesItIn() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        View zone = edge.zoneForTesting();
        assertEquals(View.VISIBLE, zone.getVisibility());
        zone.dispatchTouchEvent(touch(MotionEvent.ACTION_DOWN, 1));
        // Not far enough yet.
        zone.dispatchTouchEvent(touch(MotionEvent.ACTION_MOVE, 5));
        assertTrue(mSlides.isEmpty());
        zone.dispatchTouchEvent(touch(MotionEvent.ACTION_MOVE, 200));
        assertEquals(List.of(true), mSlides);
        // Once per swipe.
        zone.dispatchTouchEvent(touch(MotionEvent.ACTION_MOVE, 300));
        assertEquals(List.of(true), mSlides);
        // Slid in, the swipe's end is no touch beside it: it stays.
        edge.setState(SidebarEdge.SLID_IN);
        zone.dispatchTouchEvent(touch(MotionEvent.ACTION_UP, 300));
        assertEquals(List.of(true), mSlides);
    }

    @Test
    public void aTapBesideTheSlidInSidebarSlidesItOut() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.SLID_IN);
        View zone = edge.zoneForTesting();
        assertEquals(View.VISIBLE, zone.getVisibility());
        assertEquals(
                ViewGroup.LayoutParams.MATCH_PARENT, zone.getLayoutParams().width);
        // The touch slides it out and goes on to what is under it: the zone doesn't keep it.
        assertFalse(zone.dispatchTouchEvent(touch(MotionEvent.ACTION_DOWN, 400)));
        assertEquals(List.of(false), mSlides);
    }

    // A tablet is touched: a pointer resting on the edge, or a tap on the bare edge, slides
    // nothing in; the grip shows where to start.
    @Test
    public void aRestingPointerOrATapOnTheBareEdgeSlidesNothingIn() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        View zone = edge.zoneForTesting();
        zone.dispatchGenericMotionEvent(mouse(MotionEvent.ACTION_HOVER_ENTER));
        zone.dispatchGenericMotionEvent(mouse(MotionEvent.ACTION_HOVER_MOVE));
        zone.dispatchTouchEvent(touch(MotionEvent.ACTION_DOWN, 1));
        zone.dispatchTouchEvent(touch(MotionEvent.ACTION_UP, 1));
        assertTrue(mSlides.isEmpty());
    }

    // The grip shows only while the sidebar is hidden; a tap on it, or a swipe from it, slides
    // the sidebar in.
    @Test
    public void theGripSlidesTheHiddenSidebarIn() {
        SidebarEdge edge = attach();
        View grip = edge.gripForTesting();
        edge.setState(SidebarEdge.SHOWN);
        assertEquals(View.GONE, grip.getVisibility());
        edge.setState(SidebarEdge.HIDDEN);
        assertEquals(View.VISIBLE, grip.getVisibility());
        grip.dispatchTouchEvent(touch(MotionEvent.ACTION_DOWN, 2));
        grip.dispatchTouchEvent(touch(MotionEvent.ACTION_UP, 2));
        assertEquals(List.of(true), mSlides);
        // A swipe from it slides once, not again on letting go.
        grip.dispatchTouchEvent(touch(MotionEvent.ACTION_DOWN, 2));
        grip.dispatchTouchEvent(touch(MotionEvent.ACTION_MOVE, 100));
        grip.dispatchTouchEvent(touch(MotionEvent.ACTION_UP, 100));
        assertEquals(List.of(true, true), mSlides);
        edge.setState(SidebarEdge.SLID_IN);
        assertEquals(View.GONE, grip.getVisibility());
        // With no rail to show, no grip.
        edge.setState(SidebarEdge.HIDDEN);
        edge.setRailShown(false);
        assertEquals(View.GONE, grip.getVisibility());
    }

    // Shown, a faint width grip sits on the sidebar's edge; it takes no touches, which reach
    // Chromium's resize handle.
    @Test
    public void theShownSidebarHasAWidthGripOnItsEdge() {
        SidebarEdge edge = attach();
        View grip = edge.widthGripForTesting();
        edge.setState(SidebarEdge.HIDDEN);
        assertEquals(View.GONE, grip.getVisibility());
        edge.setState(SidebarEdge.SHOWN);
        assertEquals(View.VISIBLE, grip.getVisibility());
        mContent.measure(
                View.MeasureSpec.makeMeasureSpec(1000, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY));
        mContent.layout(0, 0, 1000, 800);
        int right = ((FrameLayout.LayoutParams) grip.getLayoutParams()).leftMargin + grip.getWidth();
        assertTrue(right <= 300 && right > 290);
        assertFalse(grip.isClickable());
        assertFalse(grip.dispatchTouchEvent(touch(MotionEvent.ACTION_DOWN, right - 1)));
    }

    // The first hide's notice shows once: shown, then hidden, and never again.
    @Test
    public void theFirstHideIsNoticedOnce() {
        assertTrue(SidebarEdge.firstHide(SidebarEdge.SHOWN, SidebarEdge.HIDDEN, false));
        assertFalse(SidebarEdge.firstHide(SidebarEdge.SHOWN, SidebarEdge.HIDDEN, true));
        assertFalse(SidebarEdge.firstHide(SidebarEdge.SLID_IN, SidebarEdge.HIDDEN, false));
        assertFalse(SidebarEdge.firstHide(SidebarEdge.HIDDEN, SidebarEdge.SLID_IN, false));
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        assertEquals(
                mActivity.getString(R.string.lb_sidebar_swipe_notice),
                org.robolectric.shadows.ShadowToast.getTextOfLatestToast());
        assertTrue(
                org.chromium.base.ContextUtils.getAppSharedPreferences()
                        .getBoolean(SidebarEdge.HIDE_NOTICE_PREF, false));
        org.robolectric.shadows.ShadowToast.reset();
        edge.setState(SidebarEdge.SHOWN);
        edge.setState(SidebarEdge.HIDDEN);
        assertNull(org.robolectric.shadows.ShadowToast.getLatestToast());
    }

    // The grip takes the colour it is given, the shown space's.
    @Test
    public void theGripTakesTheSpacesColour() {
        SidebarEdge edge = attach();
        assertSame(edge, SidebarEdge.of(mActivity));
        edge.setGripColor(0xFF336699);
        assertEquals(0xFF336699, edge.gripColorForTesting());
        assertEquals(0xFF336699, edge.gripPillForTesting().getColor().getDefaultColor());
        // The pill is inset in its wider touch target, drawn 5 dp wide in the page's 8 dp margin.
        assertTrue(
                edge.gripForTesting().getBackground()
                        instanceof android.graphics.drawable.InsetDrawable);
        android.graphics.Rect insets = new android.graphics.Rect();
        edge.gripForTesting().getBackground().getPadding(insets);
        float density = mActivity.getResources().getDisplayMetrics().density;
        int pill = Math.round(SidebarEdge.GRIP_WIDTH_DP * density);
        int margin = Math.round(PageFrame.MARGIN_DP * density);
        assertEquals(SidebarEdge.gripLeft(margin, pill), insets.left);
        assertTrue(insets.left + pill <= margin);
        int touch = Math.round(SidebarEdge.GRIP_TOUCH_DP * density);
        assertEquals(touch, insets.left + pill + insets.right);
    }

    // The grip is centred in the page's margin, and never over the page.
    @Test
    public void theGripIsCentredInThePagesMargin() {
        assertEquals(3, SidebarEdge.gripLeft(16, 10));
        assertEquals(1, SidebarEdge.gripLeft(8, 5));
        assertEquals(0, SidebarEdge.gripLeft(4, 5));
    }

    @Test
    public void shownTheSidebarHasNoEdge() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.SHOWN);
        assertEquals(View.GONE, edge.zoneForTesting().getVisibility());
    }

    @Test
    public void destroyTakesTheEdgeAway() {
        SidebarEdge edge = attach();
        View zone = edge.zoneForTesting();
        assertNotNull(zone.getParent());
        edge.destroy();
        assertNull(zone.getParent());
        assertNull(edge.gripForTesting().getParent());
        assertNull(edge.widthGripForTesting().getParent());
    }

    @Test
    public void onlyASwipeRightFarEnoughSlides() {
        assertTrue(SidebarEdge.slides(0, 16, 16));
        assertFalse(SidebarEdge.slides(0, 15, 16));
        assertFalse(SidebarEdge.slides(20, 0, 16));
        assertFalse(SidebarEdge.slides(Float.NaN, 100, 16));
    }

    @Test
    public void theMiddleOfTheEdgeIsTakenFromBack() {
        assertEquals(new Rect(0, 400, 8, 600), SidebarEdge.exclusion(8, 1000, 200));
        // A short window: all of it.
        assertEquals(new Rect(0, 0, 8, 150), SidebarEdge.exclusion(8, 150, 200));
    }

    @Test
    public void theEdgeIsOnTheLeftInEveryLayoutDirection() {
        mContent.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        View zone = edge.zoneForTesting();
        FrameLayout.LayoutParams params = (FrameLayout.LayoutParams) zone.getLayoutParams();
        assertEquals(Gravity.TOP | Gravity.LEFT, params.gravity);
        mContent.measure(
                View.MeasureSpec.makeMeasureSpec(1000, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY));
        mContent.layout(0, 0, 1000, 800);
        assertEquals(0, zone.getLeft());
    }

    @Test
    public void withNoRailToShowThereIsNoEdge() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        View zone = edge.zoneForTesting();
        // Vertical tabs off, or fullscreen.
        edge.setRailShown(false);
        assertEquals(View.GONE, zone.getVisibility());
        edge.setRailShown(true);
        assertEquals(View.VISIBLE, zone.getVisibility());
    }

    @Test
    public void aSlidInSidebarSlidesOutWhenTheRailCantShow() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.SLID_IN);
        // Fullscreen, or vertical tabs off.
        edge.setRailShown(false);
        assertEquals(List.of(false), mSlides);
        // Hidden, it just goes.
        edge.setRailShown(true);
        edge.setState(SidebarEdge.HIDDEN);
        edge.setRailShown(false);
        assertEquals(List.of(false), mSlides);
    }

    // Only a tap slides it out: the mouse moving onto the page doesn't.
    @Test
    public void theMouseMovingOntoThePageLeavesTheSidebarIn() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.SLID_IN);
        edge.zoneForTesting()
                .dispatchGenericMotionEvent(mouseAt(MotionEvent.ACTION_HOVER_MOVE, 400));
        assertTrue(mSlides.isEmpty());
    }

    @Test
    public void forAccessibilityTheEdgeShowsAndThePageHidesTheSidebar() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        View zone = edge.zoneForTesting();
        assertEquals(mActivity.getString(R.string.lb_show_sidebar), zone.getContentDescription());
        zone.performAccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, null);
        assertEquals(List.of(true), mSlides);
        edge.setState(SidebarEdge.SLID_IN);
        assertEquals(mActivity.getString(R.string.lb_hide_sidebar), zone.getContentDescription());
        zone.performAccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, null);
        assertEquals(List.of(true, false), mSlides);
        // Not clickable to touches, which go through it.
        assertFalse(zone.isClickable());
    }

    @Test
    public void theRailIsShownUnlessHiddenOrTooNarrowAndSlidInWhileHovered() {
        assertEquals(SidebarEdge.SHOWN, SidebarEdge.railState(false, false, false));
        assertEquals(SidebarEdge.SHOWN, SidebarEdge.railState(false, false, true));
        assertEquals(SidebarEdge.HIDDEN, SidebarEdge.railState(false, true, false));
        assertEquals(SidebarEdge.SLID_IN, SidebarEdge.railState(false, true, true));
        // A window too narrow to show it still slides it in.
        assertEquals(SidebarEdge.HIDDEN, SidebarEdge.railState(true, false, false));
        assertEquals(SidebarEdge.SLID_IN, SidebarEdge.railState(true, false, true));
        assertEquals(SidebarEdge.HIDDEN, SidebarEdge.stateFor(true, false));
        assertEquals(SidebarEdge.SLID_IN, SidebarEdge.stateFor(true, true));
        assertEquals(SidebarEdge.SHOWN, SidebarEdge.stateFor(false, false));
    }

    @Test
    public void slideOutSlidesOnlyASlidInSidebarOut() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        SidebarEdge.slideOut(mActivity);
        assertTrue(mSlides.isEmpty());
        edge.setState(SidebarEdge.SLID_IN);
        SidebarEdge.slideOut(mActivity);
        assertEquals(List.of(false), mSlides);
        edge.destroy();
        SidebarEdge.slideOut(mActivity);
        assertEquals(List.of(false), mSlides);
    }

    // Picking a tab in the slid-in sidebar says which page to see: the sidebar slides out from
    // over it. A shown or hidden sidebar stays as it is, and a window without one is left alone.
    @Test
    public void aTabPickedSlidesTheSlidInSidebarOut() {
        SidebarEdge edge = attach();
        SidebarEdge.tabPicked(mActivity);
        assertTrue(mSlides.isEmpty());
        edge.setState(SidebarEdge.HIDDEN);
        SidebarEdge.tabPicked(mActivity);
        assertTrue(mSlides.isEmpty());
        edge.setState(SidebarEdge.SLID_IN);
        SidebarEdge.tabPicked(mActivity);
        assertEquals(List.of(false), mSlides);
        SidebarEdge.tabPicked(null);
        edge.destroy();
        SidebarEdge.tabPicked(mActivity);
        assertEquals(List.of(false), mSlides);
    }

    // Dragging the shown sidebar's width colours the width grip in the space's colour; it goes
    // back to faint once the width rests.
    @Test
    public void theWidthGripTakesTheSpacesColourWhileDragged() {
        assertTrue(SidebarEdge.widthDragged(SidebarEdge.SHOWN, 320, 300));
        assertFalse(SidebarEdge.widthDragged(SidebarEdge.SHOWN, 300, 300));
        assertFalse(SidebarEdge.widthDragged(SidebarEdge.SHOWN, 300, 0));
        assertFalse(SidebarEdge.widthDragged(SidebarEdge.SLID_IN, 320, 300));
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.SHOWN);
        edge.setGripColor(0xFF3366CC);
        int rest = edge.widthGripColorForTesting();
        mRail.layout(0, 0, 300, 500);
        mRail.layout(0, 0, 340, 500);
        assertEquals(0xFF3366CC, edge.widthGripColorForTesting());
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
                SidebarEdge.WIDTH_GRIP_REST_MS, java.util.concurrent.TimeUnit.MILLISECONDS);
        assertEquals(rest, edge.widthGripColorForTesting());
    }
}
