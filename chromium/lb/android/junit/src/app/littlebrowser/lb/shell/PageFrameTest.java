// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.graphics.Color;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker.LayerScrollBehavior;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker.LayerType;
import org.chromium.chrome.browser.browser_controls.BottomControlsStacker.LayerVisibility;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker.ScrollBehavior;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker.TopControlType;
import org.chromium.chrome.browser.browser_controls.TopControlsStacker.TopControlVisibility;
import org.chromium.content_public.browser.WebContents;

/** The page's frame on a tablet: margins above and below as controls, and left and right. */
@RunWith(BaseRobolectricTestRunner.class)
public class PageFrameTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private TopControlsStacker mTop;
    @Mock private BottomControlsStacker mBottom;

    private Activity mActivity;
    private int mMargin;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        mMargin =
                Math.round(
                        PageFrame.MARGIN_DP * mActivity.getResources().getDisplayMetrics().density);
    }

    @Test
    public void itAddsAMarginAboveAndBelowThePage() {
        PageFrame frame = PageFrame.attach(mActivity, mTop, mBottom);
        verify(mTop).addControl(frame.topForTesting());
        verify(mBottom).addLayer(frame.bottomForTesting());
        assertSame(frame, PageFrame.of(mActivity));
        assertEquals(TopControlType.LB_PAGE_FRAME, frame.topForTesting().getTopControlType());
        assertEquals(LayerType.LB_PAGE_FRAME, frame.bottomForTesting().getType());
        // They stay while the page scrolls.
        assertEquals(ScrollBehavior.NEVER_SCROLLABLE, frame.topForTesting().getScrollBehavior());
        assertEquals(
                LayerScrollBehavior.NEVER_SCROLL_OFF, frame.bottomForTesting().getScrollBehavior());
        assertEquals(mMargin, frame.topForTesting().getTopControlHeight());
        assertEquals(mMargin, frame.bottomForTesting().getHeight());
    }

    // The scene draws the frame again when it differs from the last one drawn, the page's size
    // included: the frame clips the page to it (the sidebar dragged wider or narrower).
    @Test
    public void aFrameIsDrawnAgainWhenItOrThePagesSizeChanges() {
        WebContents page = mock(WebContents.class);
        doReturn(900).when(page).getWidth();
        doReturn(700).when(page).getHeight();
        PageFrame.Drawn drawn = new PageFrame.Drawn();
        assertTrue(drawn.changes(16f, Color.BLUE, page));
        assertFalse(drawn.changes(16f, Color.BLUE, page));
        doReturn(1100).when(page).getWidth();
        assertTrue(drawn.changes(16f, Color.BLUE, page));
        assertFalse(drawn.changes(16f, Color.BLUE, page));
        doReturn(500).when(page).getHeight();
        assertTrue(drawn.changes(16f, Color.BLUE, page));
        assertTrue(drawn.changes(16f, Color.RED, page));
        assertTrue(drawn.changes(8f, Color.RED, page));
        assertFalse(drawn.changes(8f, Color.RED, page));
    }

    // An unframed page isn't clipped, so its size says nothing; a page with no contents, or whose
    // contents are gone, has none.
    @Test
    public void onlyAFramedLivePagesSizeCounts() {
        WebContents page = mock(WebContents.class);
        doReturn(900).when(page).getWidth();
        PageFrame.Drawn drawn = new PageFrame.Drawn();
        assertTrue(drawn.changes(0f, Color.BLUE, page));
        doReturn(1100).when(page).getWidth();
        assertFalse(drawn.changes(0f, Color.BLUE, page));
        assertFalse(drawn.changes(0f, Color.BLUE, null));

        assertTrue(drawn.changes(16f, Color.BLUE, null));
        assertFalse(drawn.changes(16f, Color.BLUE, null));
        doReturn(true).when(page).isDestroyed();
        assertFalse(drawn.changes(16f, Color.BLUE, page));
    }

    @Test
    public void itFramesThePageOnlyWhileActive() {
        PageFrame frame = PageFrame.attach(mActivity, mTop, mBottom);
        assertFalse(frame.isActive());
        assertEquals(
                TopControlVisibility.HIDDEN, frame.topForTesting().getTopControlVisibility());
        assertEquals(LayerVisibility.HIDDEN, frame.bottomForTesting().getLayerVisibility());
        assertEquals(0, PageFrame.sideMarginPx(mActivity));
        assertEquals(0f, PageFrame.cornerRadiusPx(mActivity), 0f);
        assertEquals(0, PageFrame.shadowPx(mActivity));

        frame.setActive(true);
        assertTrue(frame.isActive());
        verify(mTop).requestLayerUpdatePost(false);
        verify(mBottom).requestLayerUpdate(false);
        assertEquals(
                TopControlVisibility.VISIBLE, frame.topForTesting().getTopControlVisibility());
        assertEquals(LayerVisibility.VISIBLE, frame.bottomForTesting().getLayerVisibility());
        assertEquals(mMargin, PageFrame.sideMarginPx(mActivity));
        assertEquals(
                PageFrame.CORNER_DP * mActivity.getResources().getDisplayMetrics().density,
                PageFrame.cornerRadiusPx(mActivity),
                0.01f);
        assertEquals(
                Math.round(
                        PageFrame.SHADOW_DP * mActivity.getResources().getDisplayMetrics().density),
                PageFrame.shadowPx(mActivity));

        // Off again, the page has the whole window.
        frame.setActive(false);
        assertEquals(0, PageFrame.sideMarginPx(mActivity));
        assertEquals(0f, PageFrame.cornerRadiusPx(mActivity), 0f);
        assertEquals(0, PageFrame.shadowPx(mActivity));
    }

    @Test
    public void theWindowHearsWhenTheFrameComesGoesOrChangesColour() {
        PageFrame frame = PageFrame.attach(mActivity, mTop, mBottom);
        int[] changes = {0};
        frame.setOnChange(() -> changes[0]++);
        assertFalse(PageFrame.isFramed(mActivity));
        // Unframed, the colour isn't shown.
        PageFrame.colorChanged(mActivity);
        assertEquals(0, changes[0]);

        frame.setActive(true);
        assertTrue(PageFrame.isFramed(mActivity));
        assertEquals(1, changes[0]);
        frame.setActive(true);
        assertEquals(1, changes[0]);
        PageFrame.colorChanged(mActivity);
        assertEquals(2, changes[0]);

        frame.setActive(false);
        assertFalse(PageFrame.isFramed(mActivity));
        assertEquals(3, changes[0]);

        frame.setActive(true);
        frame.destroy();
        assertFalse(PageFrame.isFramed(mActivity));
        PageFrame.colorChanged(mActivity);
        assertEquals(4, changes[0]);
        assertFalse(PageFrame.isFramed(null));
    }

    @Test
    public void destroyTakesItOff() {
        PageFrame frame = PageFrame.attach(mActivity, mTop, mBottom);
        frame.setActive(true);
        frame.destroy();
        verify(mTop).removeControl(frame.topForTesting());
        verify(mBottom).removeLayer(frame.bottomForTesting());
        assertNull(PageFrame.of(mActivity));
        assertEquals(0, PageFrame.sideMarginPx(mActivity));
        assertEquals(0, PageFrame.shadowPx(mActivity));
    }

    @Test
    public void withoutASidebarTheWindowAroundThePageIsWhite() {
        PageFrame.attach(mActivity, mTop, mBottom);
        assertEquals(android.graphics.Color.WHITE, PageFrame.colorOf(mActivity));
        assertEquals(android.graphics.Color.WHITE, PageFrame.colorOf(null));
    }

    @Test
    public void aWindowWithoutAFrameHasNoMargin() {
        assertEquals(0, PageFrame.sideMarginPx(mActivity));
        assertEquals(0, PageFrame.sideMarginPx(null));
        assertEquals(0f, PageFrame.cornerRadiusPx(null), 0f);
        assertEquals(0, PageFrame.shadowPx(null));
    }

    // Peek on a tablet: 8% narrower on each side than the page area, centred on it; the whole
    // window is the page area while the sidebar is hidden.
    @Test
    public void peekSpansTheMiddleOfThePageArea() {
        // A container over the whole window, the sidebar 300 px wide.
        int[] shown = PageFrame.peekSpan(300, 0, 1300);
        assertEquals(380, shown[0]);
        assertEquals(840, shown[1]);
        // A container that already starts beside the sidebar: the same page area.
        int[] beside = PageFrame.peekSpan(300, 300, 1000);
        assertEquals(80, beside[0]);
        assertEquals(840, beside[1]);
        int[] hidden = PageFrame.peekSpan(0, 0, 1000);
        assertEquals(80, hidden[0]);
        assertEquals(840, hidden[1]);
        // A page area of nothing gives nothing, never a negative width.
        assertEquals(0, PageFrame.peekSpan(500, 0, 400)[1]);
    }
}
