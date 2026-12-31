// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.view.View;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetContent;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetController;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetType;

import app.littlebrowser.lb.shell.PagePanel.Action;

import java.util.ArrayList;
import java.util.List;

/** The page panel: what it lists over a page, an incognito page and home, and what a tap does. */
@RunWith(BaseRobolectricTestRunner.class)
public class PagePanelTest {
    private Activity mActivity;
    private BottomSheetController mSheets;
    private final List<Action> mChosen = new ArrayList<>();

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        mSheets = mock(BottomSheetController.class);
    }

    private static PagePanel.State page() {
        PagePanel.State state = new PagePanel.State();
        state.onPage = true;
        state.domain = "example.com";
        state.canGoBack = true;
        state.hasAdsSetting = true;
        state.otherSpaces = true;
        return state;
    }

    private PagePanel panel(PagePanel.State state) {
        return new PagePanel(mActivity, mSheets, mChosen::add, state);
    }

    // The user opens it: it shows over a sheet Chromium opened by itself (a tip), as a modal sheet
    // that stays until dismissed.
    @Test
    public void itIsAUserInitiatedModalSheet() {
        BottomSheetType type = panel(page()).getSheetType();
        assertTrue(type.isUserInitiated());
        assertTrue(type.isModal());
        assertFalse(type.isSuppressible());
        assertTrue(type.canSupersede(BottomSheetType.Type.IPH));
    }

    @Test
    public void overAPageItListsThePageAndTheTab() {
        PagePanel.State state = page();
        assertEquals(
                List.of(Action.BACK, Action.FORWARD, Action.ADDRESS, Action.COPY_LINK, Action.RELOAD),
                PagePanel.pill(state));
        assertEquals(
                List.of(Action.PIN, Action.BOOKMARK, Action.FIND, Action.SHARE),
                PagePanel.tiles(state));
        assertEquals(
                List.of(
                        Action.TRANSLATE,
                        Action.ZOOM_RESET,
                        Action.DESKTOP_SITE,
                        Action.SITE_SETTINGS),
                PagePanel.pageItems(state));
        assertEquals(
                List.of(
                        Action.RENAME,
                        Action.MOVE_TO_SPACE,
                        Action.ADD_TO_NEW_GROUP,
                        Action.CLOSE_TAB),
                PagePanel.tabItems(state));
        assertTrue(PagePanel.showsAdsLine(state));
    }

    // With another device in the sync group, the tab's items offer Send to device after Move to
    // space; its icon and label are the panel's own.
    @Test
    public void aPageThatCanBeSentHasSendToDevice() {
        PagePanel.State state = page();
        state.canSend = true;
        assertEquals(
                List.of(
                        Action.RENAME,
                        Action.MOVE_TO_SPACE,
                        Action.SEND_TO_DEVICE,
                        Action.ADD_TO_NEW_GROUP,
                        Action.CLOSE_TAB),
                PagePanel.tabItems(state));
        assertEquals(R.string.lb_panel_send, PagePanel.labelId(state, Action.SEND_TO_DEVICE));
        assertEquals(R.drawable.lb_send, PagePanel.iconId(state, Action.SEND_TO_DEVICE));
        assertFalse(PagePanel.keepsOpen(Action.SEND_TO_DEVICE));
        // An incognito tab is never sent.
        state.incognito = true;
        assertEquals(List.of(Action.CLOSE_TAB), PagePanel.tabItems(state));
    }

    @Test
    public void aPinnedTabHasItsLinksItems() {
        PagePanel.State state = page();
        state.pinned = true;
        state.editLink = true;
        state.usePageAsLink = true;
        state.otherSpaces = false;
        assertEquals(
                List.of(
                        Action.RENAME,
                        Action.EDIT_LINK,
                        Action.USE_PAGE_AS_LINK,
                        Action.ADD_TO_NEW_GROUP,
                        Action.CLOSE_TAB),
                PagePanel.tabItems(state));
    }

    @Test
    public void anIncognitoTabHasCloseAloneAndNoPin() {
        PagePanel.State state = page();
        state.incognito = true;
        assertEquals(List.of(Action.CLOSE_TAB), PagePanel.tabItems(state));
        assertFalse(PagePanel.enabled(state, Action.PIN));
    }

    @Test
    public void homeHasTheSpacesItemsAndTheBrowsersPages() {
        PagePanel.State home = new PagePanel.State();
        assertTrue(PagePanel.pill(home).isEmpty());
        assertTrue(PagePanel.tiles(home).isEmpty());
        assertTrue(PagePanel.pageItems(home).isEmpty());
        assertEquals(
                List.of(
                        Action.NEW_TAB,
                        Action.ARCHIVED_TABS,
                        Action.ARCHIVE_NOW,
                        Action.IMPORT_BOOKMARKS),
                PagePanel.tabItems(home));
        // The incognito tabs' page shows no space to tidy.
        PagePanel.State incognito = new PagePanel.State();
        incognito.noSpace = true;
        assertEquals(
                List.of(Action.NEW_TAB, Action.ARCHIVED_TABS, Action.IMPORT_BOOKMARKS),
                PagePanel.tabItems(incognito));
        assertEquals(R.string.lb_archived_tabs, PagePanel.labelId(home, Action.ARCHIVED_TABS));
        assertEquals(R.string.lb_archive_now, PagePanel.labelId(home, Action.ARCHIVE_NOW));
        assertEquals(R.drawable.lb_archived, PagePanel.iconId(home, Action.ARCHIVED_TABS));
        assertEquals(R.drawable.lb_archive, PagePanel.iconId(home, Action.ARCHIVE_NOW));
        assertFalse(PagePanel.showsAdsLine(home));
        assertEquals(
                List.of(
                        Action.INCOGNITO,
                        Action.BOOKMARKS,
                        Action.HISTORY,
                        Action.DOWNLOADS,
                        Action.SETTINGS),
                PagePanel.apps());
    }

    @Test
    public void aBrowserPageHasNoAdsLine() {
        PagePanel.State state = page();
        state.hasAdsSetting = false;
        assertFalse(PagePanel.showsAdsLine(state));
    }

    @Test
    public void backAndForwardOnlyWhereThereIsSomewhereToGo() {
        PagePanel.State state = page();
        assertTrue(PagePanel.enabled(state, Action.BACK));
        assertFalse(PagePanel.enabled(state, Action.FORWARD));
        state.canGoBack = false;
        state.canGoForward = true;
        assertFalse(PagePanel.enabled(state, Action.BACK));
        assertTrue(PagePanel.enabled(state, Action.FORWARD));
    }

    @Test
    public void whatKeepsItOpen() {
        for (Action action :
                List.of(
                        Action.BACK,
                        Action.FORWARD,
                        Action.BOOKMARK,
                        Action.ZOOM_IN,
                        Action.ZOOM_OUT,
                        Action.ZOOM_RESET,
                        Action.DESKTOP_SITE)) {
            assertTrue(action.name(), PagePanel.keepsOpen(action));
        }
        for (Action action :
                List.of(Action.ADDRESS, Action.FIND, Action.CLOSE_TAB, Action.SETTINGS)) {
            assertFalse(action.name(), PagePanel.keepsOpen(action));
        }
    }

    @Test
    public void zoomStepsThroughChromiumsLevels() {
        double[] levels = PagePanel.zoomLevels();
        assertEquals(100, PagePanel.percent(0));
        assertEquals(0.52, PagePanel.stepZoom(0, /* in= */ true), 1e-9);
        assertEquals(-0.58, PagePanel.stepZoom(0, /* in= */ false), 1e-9);
        // Between two levels, the next one in that direction.
        assertEquals(0.52, PagePanel.stepZoom(0.3, true), 1e-9);
        assertEquals(0.0, PagePanel.stepZoom(0.3, false), 1e-9);
        // At either end it stays, and that end's button is off.
        double last = levels[levels.length - 1];
        assertEquals(last, PagePanel.stepZoom(last, true), 1e-9);
        assertEquals(levels[0], PagePanel.stepZoom(levels[0], false), 1e-9);
        PagePanel.State state = page();
        state.zoomLevel = last;
        assertFalse(PagePanel.enabled(state, Action.ZOOM_IN));
        assertTrue(PagePanel.enabled(state, Action.ZOOM_OUT));
        state.zoomLevel = levels[0];
        assertFalse(PagePanel.enabled(state, Action.ZOOM_OUT));
    }

    @Test
    public void everyItemHasALabel() {
        PagePanel.State state = page();
        for (Action action : Action.values()) {
            assertNotNull(mActivity.getString(PagePanel.labelId(state, action)));
        }
        assertEquals(R.string.lb_pin, PagePanel.labelId(state, Action.PIN));
        state.pinned = true;
        state.bookmarked = true;
        assertEquals(R.string.lb_unpin, PagePanel.labelId(state, Action.PIN));
        assertEquals(R.string.lb_bookmarked, PagePanel.labelId(state, Action.BOOKMARK));
    }

    // The panel's own labels, in sentence case; a pinned tab's Close says it sleeps, and isn't red.
    @Test
    public void theTabsItemsSayWhatTheyDo() {
        PagePanel.State state = page();
        assertEquals(R.string.lb_panel_rename, PagePanel.labelId(state, Action.RENAME));
        assertEquals(R.string.lb_panel_move, PagePanel.labelId(state, Action.MOVE_TO_SPACE));
        assertEquals(R.string.lb_panel_group, PagePanel.labelId(state, Action.ADD_TO_NEW_GROUP));
        assertEquals(R.string.lb_panel_close, PagePanel.labelId(state, Action.CLOSE_TAB));
        assertTrue(PagePanel.closeIsFinal(state));
        state.pinned = true;
        assertEquals(R.string.lb_panel_close_sleeps, PagePanel.labelId(state, Action.CLOSE_TAB));
        assertFalse(PagePanel.closeIsFinal(state));
    }

    // Off 100%, Zoom's label says a tap resets it.
    @Test
    public void zoomOff100SaysATapResetsIt() {
        PagePanel.State state = page();
        View row = panel(state).itemView(Action.ZOOM_RESET);
        String at100 = ((android.widget.TextView) ((android.view.ViewGroup) row).getChildAt(1)).getText().toString();
        assertEquals(mActivity.getString(R.string.lb_zoom), at100);
        state.zoomLevel = 0.52;
        View zoomed = panel(state).itemView(Action.ZOOM_RESET);
        String text = ((android.widget.TextView) ((android.view.ViewGroup) zoomed).getChildAt(1)).getText().toString();
        assertEquals(
                mActivity.getString(R.string.lb_zoom)
                        + " "
                        + mActivity.getString(R.string.lb_zoom_tap_to_reset),
                text);
    }

    @Test
    public void everyItemButTheTextOnesHasAnIcon() {
        PagePanel.State state = page();
        for (Action action : Action.values()) {
            boolean text =
                    action == Action.ADDRESS
                            || action == Action.ZOOM_IN
                            || action == Action.ZOOM_OUT;
            assertEquals(action.name(), text, PagePanel.iconId(state, action) == 0);
            if (!text) assertNotNull(mActivity.getDrawable(PagePanel.iconId(state, action)));
        }
        assertEquals(R.drawable.lb_pin, PagePanel.iconId(state, Action.PIN));
        assertEquals(R.drawable.lb_star, PagePanel.iconId(state, Action.BOOKMARK));
        state.pinned = true;
        state.bookmarked = true;
        assertEquals(R.drawable.lb_pin_filled, PagePanel.iconId(state, Action.PIN));
        assertEquals(R.drawable.lb_star_filled, PagePanel.iconId(state, Action.BOOKMARK));
    }

    @Test
    public void theViewShowsWhatItLists() {
        PagePanel panel = panel(page());
        assertNotNull(panel.itemView(Action.ADDRESS));
        assertNotNull(panel.itemView(Action.SHARE));
        assertNotNull(panel.itemView(Action.ZOOM_IN));
        assertNotNull(panel.itemView(Action.SETTINGS));
        assertNull(panel.itemView(Action.NEW_TAB));
        assertNotNull(panel.getContentView().findViewWithTag("ads"));
        PagePanel home = panel(new PagePanel.State());
        assertNull(home.itemView(Action.ADDRESS));
        assertNotNull(home.itemView(Action.NEW_TAB));
        assertNull(home.getContentView().findViewWithTag("ads"));
    }

    @Test
    public void aTapChoosesAndClosesItUnlessItKeepsItOpen() {
        PagePanel panel = panel(page());
        panel.itemView(Action.FIND).performClick();
        assertEquals(List.of(Action.FIND), mChosen);
        verify(mSheets).hideContent(panel, true);

        PagePanel open = panel(page());
        open.itemView(Action.BACK).performClick();
        assertEquals(List.of(Action.FIND, Action.BACK), mChosen);
        verify(mSheets, never()).hideContent(open, true);
    }

    @Test
    public void aDisabledItemDoesNothing() {
        PagePanel panel = panel(page());
        View forward = panel.itemView(Action.FORWARD);
        assertFalse(forward.isEnabled());
        forward.performClick();
        assertTrue(mChosen.isEmpty());
    }

    @Test
    public void theAdsLineOpensSiteSettings() {
        PagePanel panel = panel(page());
        panel.getContentView().findViewWithTag("ads").performClick();
        assertEquals(List.of(Action.SITE_SETTINGS), mChosen);
    }

    @Test
    public void anUpdateShowsTheNewState() {
        PagePanel panel = panel(page());
        assertFalse(panel.itemView(Action.FORWARD).isEnabled());
        PagePanel.State after = page();
        after.canGoForward = true;
        panel.update(after);
        assertTrue(panel.itemView(Action.FORWARD).isEnabled());
        assertTrue(panel.state().canGoForward);
    }

    @Test
    public void homesPanelFitsItsItems() {
        assertEquals(
                BottomSheetContent.HeightMode.WRAP_CONTENT,
                panel(new PagePanel.State()).getFullHeightRatio(),
                0);
        assertEquals(
                BottomSheetContent.HeightMode.DEFAULT, panel(page()).getFullHeightRatio(), 0);
    }

    // A secure page's domain has a lock before it; another's has none.
    @Test
    public void aSecurePagesDomainHasALock() {
        PagePanel.State state = page();
        CharSequence plain = ((android.widget.TextView) panel(state).itemView(Action.ADDRESS)).getText();
        assertFalse(
                plain instanceof android.text.Spanned spanned
                        && spanned.getSpans(0, plain.length(), android.text.style.ImageSpan.class)
                                        .length
                                > 0);
        state.secure = true;
        CharSequence locked = ((android.widget.TextView) panel(state).itemView(Action.ADDRESS)).getText();
        assertTrue(locked.toString().endsWith(state.domain));
        assertEquals(
                1,
                ((android.text.Spanned) locked)
                        .getSpans(0, locked.length(), android.text.style.ImageSpan.class)
                        .length);
    }

    // The panel is dark on an incognito page in the light theme too: Desktop site's box shows on it.
    @Test
    public void theDesktopSiteBoxShowsOnAnIncognitoPagesPanel() {
        PagePanel.State state = page();
        assertEquals(0, boxColor(state));
        state.incognito = true;
        android.widget.TextView label =
                (android.widget.TextView)
                        ((android.view.ViewGroup) panel(state).itemView(Action.DESKTOP_SITE))
                                .getChildAt(1);
        assertEquals(label.getCurrentTextColor(), boxColor(state));
    }

    private int boxColor(PagePanel.State state) {
        android.view.ViewGroup row =
                (android.view.ViewGroup) panel(state).itemView(Action.DESKTOP_SITE);
        android.widget.CheckBox box =
                (android.widget.CheckBox) row.getChildAt(row.getChildCount() - 1);
        android.content.res.ColorStateList tint = box.getButtonTintList();
        return tint == null ? 0 : tint.getDefaultColor();
    }

    @Test
    public void thePanelHasAGrabHandle() {
        assertTrue(panel(page()).showHandlebar());
    }

    @Test
    public void showAsksForTheSheet() {
        PagePanel panel = panel(page());
        panel.show();
        verify(mSheets).requestShowContent(panel, true);
    }
}
