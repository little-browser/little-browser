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

    @Test
    public void anotherTabShownKeepsHomeOnlyAsItsOwn() {
        assertTrue(Home.staysWhenShownTabChanges(/* showsForShown= */ true));
        assertFalse(Home.staysWhenShownTabChanges(false));
    }

    @Test
    public void typingTakesAwayHomeOverAPageOnly() {
        assertTrue(Home.typingDismisses(/* forNewTab= */ false));
        assertFalse(Home.typingDismisses(true));
    }

    @Test
    public void homeShowsOnlyWithNeitherTypingNorASheet() {
        assertTrue(Home.visible(/* typing= */ false, /* sheetOpen= */ false));
        assertFalse(Home.visible(true, false));
        assertFalse(Home.visible(false, true));
        assertFalse(Home.visible(true, true));
    }

    @Test
    public void backLeavesHomeOnlyOverAPage() {
        assertTrue(Home.backDismisses(/* forNewTab= */ false));
        assertFalse(Home.backDismisses(true));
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
        assertEquals(44, Home.topPadding(/* topMargin= */ 0, 44));
        // Under a bar at the top that is already below the status bar: no padding.
        assertEquals(0, Home.topPadding(100, 44));
        assertEquals(0, Home.topPadding(44, 44));
        // Under a bar at the top that the status bar covers in part: the rest of it.
        assertEquals(14, Home.topPadding(30, 44));
        // No status bar (full screen): none.
        assertEquals(0, Home.topPadding(0, 0));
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
