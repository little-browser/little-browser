// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.view.KeyEvent;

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

    // Home takes the keyboard nothing has while it covers the page; the search, a sheet and our
    // screens over home keep it.
    @Test
    public void homeTakesTheKeyboardOnlyWithNothingOverIt() {
        assertTrue(Home.takesKeyboard(false, false, false));
        assertFalse(Home.takesKeyboard(/* typing= */ true, false, false));
        assertFalse(Home.takesKeyboard(false, /* sheetOpen= */ true, false));
        assertFalse(Home.takesKeyboard(false, false, /* screenOver= */ true));
    }

    private static KeyEvent key(int action, int code, int repeat, int modifiers, int flags) {
        return new KeyEvent(0, 0, action, code, repeat, modifiers, 0, 0, flags);
    }

    private static boolean opensMenu(int action, int code, int repeat, int modifiers, int flags) {
        return Home.opensMenu(code, key(action, code, repeat, modifiers, flags));
    }

    @Test
    public void thePanelsIncognitoKnowsWhatItWasChosenOver() {
        assertEquals(Home.IncognitoFrom.PAGE, Home.incognitoFrom(false, false));
        assertEquals(Home.IncognitoFrom.HOME, Home.incognitoFrom(true, false));
        assertEquals(Home.IncognitoFrom.INCOGNITO_HOME, Home.incognitoFrom(true, true));
        assertEquals(Home.IncognitoFrom.INCOGNITO_PAGE, Home.incognitoFrom(false, true));
    }

    @Test
    public void aNewTabsButtonSaysWhichKindItMakes() {
        assertEquals(R.string.lb_new_tab, Home.newTabName(/* incognito= */ false));
        assertEquals(R.string.lb_new_incognito_tab, Home.newTabName(/* incognito= */ true));
    }

    @Test
    public void shiftF10OrEnterHeldOpensATabsMenu() {
        int down = KeyEvent.ACTION_DOWN;
        int held = KeyEvent.FLAG_LONG_PRESS;
        assertTrue(opensMenu(down, KeyEvent.KEYCODE_F10, 0, KeyEvent.META_SHIFT_ON, 0));
        assertFalse(opensMenu(down, KeyEvent.KEYCODE_F10, 1, KeyEvent.META_SHIFT_ON, 0));
        assertFalse(opensMenu(down, KeyEvent.KEYCODE_F10, 0, 0, 0));
        for (int enter :
                new int[] {
                    KeyEvent.KEYCODE_ENTER,
                    KeyEvent.KEYCODE_NUMPAD_ENTER,
                    KeyEvent.KEYCODE_DPAD_CENTER
                }) {
            assertTrue(opensMenu(down, enter, 1, 0, held));
            assertFalse(opensMenu(down, enter, 0, 0, 0));
            assertFalse(opensMenu(KeyEvent.ACTION_UP, enter, 0, 0, held));
        }
        assertFalse(opensMenu(down, KeyEvent.KEYCODE_SPACE, 1, 0, held));
    }

    private static boolean arrow(boolean end, boolean rightToLeft, int code, int modifiers) {
        return Home.isArrowTo(
                end, rightToLeft, code, key(KeyEvent.ACTION_DOWN, code, 0, modifiers, 0));
    }

    // ✕ is at a row's end: the right, or right to left the left. Alt+arrow is back and forward.
    @Test
    public void theArrowsGoToARowsEndAndStart() {
        int left = KeyEvent.KEYCODE_DPAD_LEFT;
        int right = KeyEvent.KEYCODE_DPAD_RIGHT;
        assertTrue(arrow(/* end= */ true, false, right, 0));
        assertFalse(arrow(true, false, left, 0));
        assertTrue(arrow(false, false, left, 0));
        assertFalse(arrow(false, false, right, 0));
        assertTrue(arrow(true, /* rightToLeft= */ true, left, 0));
        assertFalse(arrow(true, true, right, 0));
        assertTrue(arrow(false, true, right, 0));
        assertFalse(arrow(true, false, right, KeyEvent.META_ALT_ON));
        assertFalse(arrow(false, false, left, KeyEvent.META_CTRL_ON));
        assertFalse(Home.isArrowTo(true, false, right, key(KeyEvent.ACTION_UP, right, 0, 0, 0)));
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

    // After ＋, or in the blank address of home over a page, the regular tabs' or the incognito
    // tabs', typing searches for a new tab; a new tab's own home doesn't (the shown tab is
    // already new).
    @Test
    public void typingIsForANewTabAfterPlusOrFromHomeOverAPage() {
        assertTrue(Home.typingIsForNewTab(/* searchOn= */ true, false, false));
        assertTrue(Home.typingIsForNewTab(false, /* homeShown= */ true, false));
        assertFalse(Home.typingIsForNewTab(false, true, /* homeForNewTab= */ true));
        assertFalse(Home.typingIsForNewTab(false, false, false));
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
    public void theAddressStatusIconHidesWhileHomeIsUpAndNobodyTypes() {
        assertTrue(Home.addressStatusShows(/* typing= */ false, /* homeShown= */ false));
        assertFalse(Home.addressStatusShows(false, true));
        // Typing from home: the status shows the search engine.
        assertTrue(Home.addressStatusShows(true, true));
        assertTrue(Home.addressStatusShows(true, false));
    }

    @Test
    public void typingWithNoTabShownOpensOneFirst() {
        assertTrue(Home.typingOpensTabFirst(/* forNewTab= */ true, /* tabShown= */ false));
        assertFalse(Home.typingOpensTabFirst(true, true));
        // Typing in a shown page's own address: no new tab.
        assertFalse(Home.typingOpensTabFirst(false, false));
        assertFalse(Home.typingOpensTabFirst(false, true));
    }

    @Test
    public void theBlankedAddressComesBackForTheSamePage() {
        assertTrue(Home.restoresAddress(1, "https://a/", 1, "https://a/"));
        // Another tab showing the same page: Chromium won't set the address again.
        assertTrue(Home.restoresAddress(1, "https://a/", 2, "https://a/"));
        // Another page, such as a new incognito tab's: its own address.
        assertFalse(Home.restoresAddress(1, "https://a/", 2, "chrome-native://newtab/"));
        assertFalse(Home.restoresAddress(1, "", 2, ""));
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
                        /* sameTabs= */ true,
                        /* modelSwitched= */ false));
        assertFalse(Home.staysWhenShownTabChanges(false, false, true, false));
        // The shown tab closed, and Chromium showed the next one: home stays.
        assertTrue(Home.staysWhenShownTabChanges(false, true, true, false));
        assertTrue(Home.staysWhenShownTabChanges(true, true, true, false));
        // The last incognito tab closed, and a regular one is shown: home goes.
        assertFalse(Home.staysWhenShownTabChanges(false, true, /* sameTabs= */ false, true));
        assertTrue(Home.staysWhenShownTabChanges(true, true, false, false));
    }

    // Opening the incognito tabs' page switches the window to Chromium's incognito tabs, which
    // home then lists: it stays. Switching to tabs home doesn't list takes it away.
    @Test
    public void switchingToTheTabsHomeShowsKeepsIt() {
        assertTrue(
                Home.staysWhenShownTabChanges(
                        /* showsForShown= */ false,
                        /* shownTabClosed= */ false,
                        /* sameTabs= */ true,
                        /* modelSwitched= */ true));
        assertFalse(Home.staysWhenShownTabChanges(false, false, /* sameTabs= */ false, true));
    }

    // Home leaving the incognito tabs' page with none open shows the space's tabs again; with
    // some open, the shown incognito tab stays under it.
    @Test
    public void leavingAnEmptyIncognitoPageGoesBackToTheRegularTabs() {
        assertTrue(Home.leavesIncognito(/* incognitoSelected= */ true, /* incognitoTabs= */ 0));
        assertFalse(Home.leavesIncognito(true, 2));
        assertFalse(Home.leavesIncognito(false, 0));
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
