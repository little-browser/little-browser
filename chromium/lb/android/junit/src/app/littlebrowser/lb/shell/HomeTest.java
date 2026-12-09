// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** The phone's home: when it shows and stays, typing, Back, its margins. */
@RunWith(BaseRobolectricTestRunner.class)
public class HomeTest {
    @Test
    public void phonesAreNarrowerThanChromiumsTablets() {
        assertTrue(Home.isPhone(411));
        assertTrue(Home.isPhone(599));
        // Chromium's tablet layout (and its vertical tabs) starts at 600 dp.
        assertFalse(Home.isPhone(600));
        assertFalse(Home.isPhone(800));
    }

    @Test
    public void onlyChromiumsNewTabPageIsANewTab() {
        assertTrue(Home.isNewTabPage("chrome-native://newtab/"));
        assertTrue(Home.isNewTabPage("chrome://newtab/"));
        // A page's popup it writes into stays at about:blank, or has no address yet: a page.
        assertFalse(Home.isNewTabPage("about:blank"));
        assertFalse(Home.isNewTabPage(""));
        assertFalse(Home.isNewTabPage("https://example.com/"));
    }

    @Test
    public void aRegularNewTabOnAPhoneShowsHome() {
        assertTrue(Home.showsFor(/* phone= */ true, /* incognito= */ false, /* newTab= */ true));
        // A page, incognito's new tab page, and tablets (their sidebar has the tabs) don't.
        assertFalse(Home.showsFor(true, false, false));
        assertFalse(Home.showsFor(true, true, true));
        assertFalse(Home.showsFor(false, false, true));
    }

    // After ＋, or in the blank address of home over a page, typing searches for a new tab;
    // a new tab's own home and incognito's page don't (the shown tab is already new, or not
    // of their kind).
    @Test
    public void typingIsForANewTabAfterPlusOrFromHomeOverAPage() {
        assertTrue(Home.typingIsForNewTab(/* searchOn= */ true, false, false, false));
        assertTrue(Home.typingIsForNewTab(false, /* homeShown= */ true, false, false));
        assertFalse(Home.typingIsForNewTab(false, true, /* homeForNewTab= */ true, false));
        assertFalse(Home.typingIsForNewTab(false, true, false, /* homeIncognito= */ true));
        assertFalse(Home.typingIsForNewTab(false, false, false, false));
    }

    // The address's ＋ shows over a page on a phone, but not while typing, with home up (its
    // own ＋ is there), on a new tab (already one) or on a tablet.
    @Test
    public void theBarShowsThePageOverAPageOnAPhone() {
        assertTrue(Home.barOverPage(/* phone= */ true, false, false, false));
        assertFalse(Home.barOverPage(false, false, false, false));
        assertFalse(Home.barOverPage(true, /* typing= */ true, false, false));
        assertFalse(Home.barOverPage(true, false, /* homeShown= */ true, false));
        assertFalse(Home.barOverPage(true, false, false, /* newTabPage= */ true));
    }

    @Test
    public void cancelShowsWhileTypingOnAPhone() {
        assertTrue(Home.cancelShows(/* phone= */ true, /* typing= */ true));
        assertFalse(Home.cancelShows(true, false));
        // A tablet's address folds into the sidebar's rows, with Chromium's own controls.
        assertFalse(Home.cancelShows(false, true));
    }

    @Test
    public void onlyASleepingPinnedTabIsFaded() {
        assertTrue(Home.fades(/* pinned= */ true, /* asleep= */ true));
        assertFalse(Home.fades(true, false));
        // A tab not loaded since a restart is asleep too, but isn't a pinned tab put to sleep.
        assertFalse(Home.fades(false, true));
        assertFalse(Home.fades(false, false));
    }

    @Test
    public void thePanelButtonShowsOnHomeAndANewTab() {
        assertTrue(Home.panelButtonShows(/* phone= */ true, false, /* homeShown= */ true, false));
        assertTrue(Home.panelButtonShows(true, false, false, /* newTabPage= */ true));
        assertFalse(Home.panelButtonShows(true, false, false, false));
        assertFalse(Home.panelButtonShows(true, /* typing= */ true, true, false));
        assertFalse(Home.panelButtonShows(/* phone= */ false, false, true, true));
    }

    // The bottom edge's tap is the bar's only while it is hidden there, on a phone.
    @Test
    public void theBottomEdgeBringsTheHiddenBarBack() {
        assertTrue(Home.edgeTapShowsBar(/* phone= */ true, /* barHiddenAtBottom= */ true));
        assertFalse(Home.edgeTapShowsBar(true, false));
        assertFalse(Home.edgeTapShowsBar(false, true));
    }

    // ＋ and the home ⌃ share the bar's last place: never both at once, on any screen.
    @Test
    public void theBarsPlusAndPanelButtonNeverShowTogether() {
        for (int bits = 0; bits < 16; bits++) {
            boolean phone = (bits & 1) != 0;
            boolean typing = (bits & 2) != 0;
            boolean homeShown = (bits & 4) != 0;
            boolean newTabPage = (bits & 8) != 0;
            assertFalse(
                    Home.barOverPage(phone, typing, homeShown, newTabPage)
                            && Home.panelButtonShows(phone, typing, homeShown, newTabPage));
        }
    }

    @Test
    public void anotherTabShownKeepsHomeOnlyAsItsOwnOrAfterItsClose() {
        assertTrue(
                Home.staysWhenShownTabChanges(
                        /* showsForShown= */ true,
                        /* shownTabClosed= */ false,
                        /* sameTabs= */ true));
        assertFalse(Home.staysWhenShownTabChanges(false, false, true));
        // The shown tab closed, and Chromium showed the next one: home stays.
        assertTrue(Home.staysWhenShownTabChanges(false, true, true));
        assertTrue(Home.staysWhenShownTabChanges(true, true, true));
        // The last incognito tab closed, and a regular one is shown: home goes.
        assertFalse(Home.staysWhenShownTabChanges(false, true, /* sameTabs= */ false));
        assertTrue(Home.staysWhenShownTabChanges(true, true, false));
    }

    @Test
    public void homeHidesWhileTypingAndASheetTakesBack() {
        assertTrue(Home.visible(/* typing= */ false));
        assertFalse(Home.visible(true));
        // A sheet opens over home, which stays; Back is the sheet's.
        assertTrue(Home.takesBack(/* typing= */ false, /* sheetOpen= */ false));
        assertFalse(Home.takesBack(true, false));
        assertFalse(Home.takesBack(false, true));
        assertFalse(Home.takesBack(true, true));
    }

    @Test
    public void backLeavesHomeOverAPageAndANewTabOnItsOwn() {
        assertEquals(Home.Back.DISMISS, Home.back(/* forNewTab= */ false, 0));
        assertEquals(Home.Back.DISMISS, Home.back(false, 3));
        // A new tab's home: the new tab closes, back to the tab before.
        assertEquals(Home.Back.CLOSE_NEW_TAB, Home.back(true, /* otherTabs= */ 1));
        // The only tab: Back leaves the app, as Chromium's does.
        assertEquals(Home.Back.CHROMIUMS, Home.back(true, 0));
    }

    @Test
    public void homeEndsAtTheBar() {
        // A 56-high bar at the bottom of 800: home ends above it.
        assertArrayEquals(new int[] {0, 56}, Home.margins(800, 744, 800));
        // A bar at the top: home starts below it.
        assertArrayEquals(new int[] {56, 0}, Home.margins(800, 0, 56));
        // No bar laid out yet, or one scrolled off: the whole area.
        assertArrayEquals(new int[] {0, 0}, Home.margins(800, 0, 0));
        assertArrayEquals(new int[] {0, 0}, Home.margins(800, 790, 846));
        // A view as tall as the content is no bar: the whole area, not none of it.
        assertArrayEquals(new int[] {0, 0}, Home.margins(800, 0, 800));
        assertArrayEquals(new int[] {0, 0}, Home.margins(800, 400, 800));
    }

    @Test
    public void homeStartsBelowTheStatusBar() {
        // Edge to edge, home from the top runs under a 44-high status bar: its content starts
        // below it.
        assertEquals(44, Home.topPadding(/* topMargin= */ 0, 44, /* parentTop= */ 0));
        // Under a bar at the top that is already below the status bar: no padding.
        assertEquals(0, Home.topPadding(100, 44, 0));
        assertEquals(0, Home.topPadding(44, 44, 0));
        // Under a bar at the top that the status bar covers in part: the rest of it.
        assertEquals(14, Home.topPadding(30, 44, 0));
        // In a parent that starts below the status bar (Chromium's, under the bottom sheets): none.
        assertEquals(0, Home.topPadding(0, 44, 44));
        assertEquals(4, Home.topPadding(0, 44, 40));
        // No status bar (full screen): none.
        assertEquals(0, Home.topPadding(0, 0, 0));
    }

    @Test
    public void docksOnlyToABar() {
        assertTrue(Home.docks(800, 744, 800));
        assertTrue(Home.docks(800, 0, 56));
        assertFalse(Home.docks(800, 0, 0));
        assertFalse(Home.docks(800, 790, 846));
        assertFalse(Home.docks(800, -10, 46));
        assertFalse(Home.docks(800, 0, 800));
        assertFalse(Home.docks(800, 400, 800));
    }
}
