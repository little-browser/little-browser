// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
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

/** The hidden tablet sidebar's edge: a swipe or a mouse slides it in, a tap beside it out. */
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

    @Test
    public void aMouseOnTheHiddenSidebarsEdgeSlidesItIn() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.HIDDEN);
        edge.zoneForTesting().dispatchGenericMotionEvent(mouse(MotionEvent.ACTION_HOVER_ENTER));
        assertEquals(List.of(true), mSlides);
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

    @Test
    public void theMouseMovingOntoThePageSlidesTheSidebarOut() {
        SidebarEdge edge = attach();
        edge.setState(SidebarEdge.SLID_IN);
        edge.zoneForTesting()
                .dispatchGenericMotionEvent(mouseAt(MotionEvent.ACTION_HOVER_MOVE, 400));
        assertEquals(List.of(false), mSlides);
        // Not while it is still at the edge it came from, where the rail is growing.
        assertFalse(SidebarEdge.leftThePage(5, 1, 8));
        assertFalse(SidebarEdge.leftThePage(200, 300, 8));
        assertTrue(SidebarEdge.leftThePage(301, 300, 8));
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
}
