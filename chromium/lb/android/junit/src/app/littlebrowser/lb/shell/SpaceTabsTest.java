// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.AdditionalMatchers.aryEq;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyString;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.Token;
import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.SavedTab;
import app.littlebrowser.lb.tabs.TabNames;
import app.littlebrowser.lb.tabs.TabRules;

import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/** A space's tabs to and from their saved records, and matching Chromium's restored tabs. */
@RunWith(BaseRobolectricTestRunner.class)
public class SpaceTabsTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private SpaceStore.Natives mStore;
    @Mock private TabRules.Natives mRules;

    @Before
    public void setUp() {
        SpaceStore.setNativesForTesting(mStore);
        TabRules.setNativesForTesting(mRules);
        // The shared rule (IsBlankTabUrl), as far as these tests need it.
        doAnswer(i -> ((String) i.getArgument(0)).startsWith("chrome-native://newtab"))
                .when(mStore)
                .isBlankUrl(anyString());
    }

    private static TabInfo tab(String url, boolean pinned) {
        return new TabInfo(1, url, "T " + url, pinned);
    }

    // Every field a record has comes from the tab; blank pages aren't saved.
    @Test
    public void toSavedKeepsEveryFieldAndSkipsBlankPages() {
        TabInfo pinned = tab("https://mail.example/", true);
        pinned.custom = new TabNames.Custom("Inbox", "https://mail.example/", true, "Mail");
        pinned.groupId = "pg";
        pinned.groupTitle = "Work";
        pinned.groupColor = 2;
        pinned.groupCollapsed = true;
        TabInfo active = tab("https://news.example/", false);
        active.active = true;
        List<SavedTab> saved =
                SpaceTabs.toSaved(
                        Arrays.asList(pinned, tab("chrome-native://newtab/", false), active));
        assertEquals(2, saved.size());
        SavedTab first = saved.get(0);
        assertTrue(first.pinned);
        assertEquals("Inbox", first.name);
        assertEquals("https://mail.example/", first.pinnedUrl);
        assertTrue(first.wakesAtLink);
        assertEquals("Mail", first.pinnedTitle);
        assertEquals("pg", first.groupId);
        assertEquals("Work", first.groupTitle);
        assertEquals(2, first.groupColor);
        assertTrue(first.groupCollapsed);
        assertTrue(saved.get(1).active);
        assertFalse(first.active);
    }

    // Saved tabs come back asleep, with the same fields.
    @Test
    public void fromSavedRoundTrips() {
        TabInfo pinned = tab("https://mail.example/", true);
        pinned.custom = new TabNames.Custom("Inbox", "https://mail.example/", false, "Mail");
        TabInfo today = tab("https://news.example/", false);
        today.active = true;
        today.groupId = "g";
        today.lastUsedMs = 1_700_000_000_000L;
        List<TabInfo> back = SpaceTabs.fromSaved(SpaceTabs.toSaved(Arrays.asList(pinned, today)));
        assertEquals(2, back.size());
        assertEquals(1_700_000_000_000L, back.get(1).lastUsedMs);
        assertEquals(0, back.get(0).lastUsedMs);
        assertEquals(pinned.custom, back.get(0).custom);
        assertTrue(back.get(0).pinned);
        assertTrue(back.get(0).asleep);
        assertEquals("g", back.get(1).groupId);
        assertEquals(1, SpaceTabs.activeIndex(back));
    }

    @Test
    public void theFirstTabShowsWhenNoneWasActive() {
        assertEquals(0, SpaceTabs.activeIndex(Arrays.asList(tab("https://a/", false))));
        assertEquals(-1, SpaceTabs.activeIndex(Collections.emptyList()));
    }

    // Records match restored tabs in order, by address; unmatched tabs get -1 and later ones still
    // find theirs.
    @Test
    public void restoredTabsMatchTheirRecordsInOrder() {
        List<SavedTab> saved =
                Arrays.asList(
                        new SavedTab("https://a/", "A", true),
                        new SavedTab("https://b/", "B", false),
                        new SavedTab("https://a/", "A2", false),
                        new SavedTab("https://c/", "C", false));
        assertArrayEquals(
                new int[] {0, 1, -1, 2, 3},
                SpaceTabs.matchRestored(
                        saved,
                        Arrays.asList(
                                "https://a/", "https://b/", "https://new/", "https://a/",
                                "https://c/"),
                        Arrays.asList("", "", "", "", "")));
        // A tab closed since the save shifts nothing after it.
        assertArrayEquals(
                new int[] {0, 3},
                SpaceTabs.matchRestored(
                        saved, Arrays.asList("https://a/", "https://c/"), Arrays.asList("", "")));
    }

    // A tab the window had saved is the record with its sync id, whatever the address; one whose
    // record is gone is none, not another on its address.
    @Test
    public void aRestoredTabTheWindowHadSavedIsTheRecordWithItsSyncId() {
        SavedTab a = new SavedTab("https://a/", "A", false);
        a.syncId = "1";
        SavedTab b = new SavedTab("https://b/", "B", false);
        b.syncId = "2";
        assertArrayEquals(
                new int[] {1, -1, 0},
                SpaceTabs.matchRestored(
                        Arrays.asList(a, b),
                        Arrays.asList("https://next/", "https://a/", "https://a/"),
                        Arrays.asList("2", "gone", "")));
    }

    // Sync gave a saved tab another id meanwhile: it is still the tab with its address, unless
    // another tab is that record.
    @Test
    public void aRestoredTabWhoseRecordTookAnotherIdIsTheOneWithItsAddress() {
        SavedTab a = new SavedTab("https://a/", "A", false);
        a.syncId = "new";
        SavedTab b = new SavedTab("https://b/", "B", false);
        b.syncId = "2";
        assertArrayEquals(
                new int[] {0, -1, 1},
                SpaceTabs.matchRestored(
                        Arrays.asList(a, b),
                        Arrays.asList("https://a/", "https://b/", "https://next/"),
                        Arrays.asList("old", "gone", "2")));
    }

    // A window whose restored tabs aren't the space's (a new window for it) opens the saved
    // ones; one that has any of them keeps what it has, and an empty space keeps its new tab.
    @Test
    public void aNewWindowForASpaceOpensItsSavedTabs() {
        assertTrue(SpaceTabs.opensSavedTabs(new int[] {-1}, 3));
        assertTrue(SpaceTabs.opensSavedTabs(new int[0], 2));
        assertFalse(SpaceTabs.opensSavedTabs(new int[] {-1, 1}, 3));
        assertFalse(SpaceTabs.opensSavedTabs(new int[] {-1}, 0));
    }

    // Restored tabs are an older window's if a window saved the space since with none of them; not
    // if one is known, nor if none was ever saved by Chromium's ids.
    @Test
    public void restoredTabsNoneOfWhichWasSavedAreOutOfDate() {
        assertTrue(SpaceTabs.areOutOfDate(List.of("", ""), true));
        assertFalse(SpaceTabs.areOutOfDate(List.of("", "a1"), true));
        assertFalse(SpaceTabs.areOutOfDate(List.of("", ""), false));
        assertFalse(SpaceTabs.areOutOfDate(List.of(), true));
    }

    // A tab picked by its place in the saved list is found by its address if it moved.
    @Test
    public void aTabIsFoundByItsAddressIfItMoved() {
        List<TabInfo> tabs =
                Arrays.asList(tab("https://p/", true), tab("https://m/", true), tab("https://t/", false));
        assertEquals(1, SpaceTabs.indexOfTab(tabs, 1, "https://m/"));
        assertEquals(1, SpaceTabs.indexOfTab(tabs, 2, "https://m/"));
        assertEquals(1, SpaceTabs.indexOfTab(tabs, 7, "https://m/"));
        assertEquals(-1, SpaceTabs.indexOfTab(tabs, 0, "https://x/"));
    }

    private static TabInfo listed(int id, String url, boolean pinned, String syncId) {
        TabInfo tab = new TabInfo(id, url, "T " + url, pinned);
        tab.syncId = syncId;
        return tab;
    }

    // The tab a ✕ is on is the open tab it was listed as, or the one with its sync id, wherever it
    // is now and whatever it shows; gone, no other tab stands in for it.
    @Test
    public void aListedTabIsTheOneWithItsIds() {
        List<TabInfo> open =
                Arrays.asList(
                        listed(4, "https://a/", false, "s4"), listed(5, "https://a/", false, "s5"));
        assertEquals(1, SpaceTabs.indexOfTab(open, 0, listed(5, "https://was/", false, "s5")));
        // Saved as it was listed, open in a window now.
        assertEquals(1, SpaceTabs.indexOfTab(open, 0, listed(-1, "https://was/", false, "s5")));
        // Open as it was listed, only saved now.
        List<TabInfo> saved =
                Arrays.asList(
                        listed(-1, "https://a/", false, "s4"),
                        listed(-1, "https://b/", false, "s5"));
        assertEquals(1, SpaceTabs.indexOfTab(saved, 0, listed(5, "https://was/", false, "s5")));
        assertEquals(-1, SpaceTabs.indexOfTab(saved, 0, listed(-1, "https://a/", false, "gone")));
        assertEquals(-1, SpaceTabs.indexOfTab(List.of(), 0, listed(-1, "https://a/", false, "")));
    }

    // Without a sync id, it is the tab with its address, pinned as it was: the one in its place if
    // there are several, and never one that has an id.
    @Test
    public void aListedTabWithoutASyncIdIsTheOneWithItsAddress() {
        TabInfo pin = listed(-1, "https://p/", true, "");
        List<TabInfo> saved =
                Arrays.asList(
                        listed(-1, "https://p/", true, "s"),
                        listed(-1, "https://p/", true, ""),
                        listed(-1, "https://p/", true, ""),
                        listed(-1, "https://p/", false, ""));
        assertEquals(2, SpaceTabs.indexOfTab(saved, 2, pin));
        assertEquals(1, SpaceTabs.indexOfTab(saved, 0, pin));
        assertEquals(1, SpaceTabs.indexOfTab(saved, 3, pin));
        assertEquals(1, SpaceTabs.indexOfTab(saved, 9, pin));
        assertEquals(-1, SpaceTabs.indexOfTab(saved, 0, listed(-1, "https://x/", true, "")));
    }

    // A saved tab closed leaves the others as they are, and the space's shown tab shown.
    @Test
    public void closingASavedTabKeepsTheShownOne() {
        SavedTab a = new SavedTab("https://a/", "A", false);
        SavedTab b = new SavedTab("https://b/", "B", false);
        b.active = true;
        List<SavedTab> saved = Arrays.asList(a, b);
        assertEquals(List.of(b), SpaceTabs.without(saved, 0));
        assertTrue(b.active);
        assertEquals(2, saved.size());
        verify(mRules, never()).chooseTabToShow(any(), any(), any());
        assertEquals(List.of(), SpaceTabs.without(List.of(b), 0));
    }

    // The shown one closed: the shared rule picks the next, told which tabs would have to wake
    // (pinned ones), when each was used, and which a collapsed group hides.
    @Test
    public void closingTheShownSavedTabShowsAnother() {
        SavedTab pin = new SavedTab("https://p/", "P", true);
        pin.lastUsedMs = 9;
        SavedTab hidden = new SavedTab("https://h/", "H", false);
        hidden.groupId = "g";
        hidden.groupCollapsed = true;
        hidden.lastUsedMs = 8;
        SavedTab shown = new SavedTab("https://s/", "S", false);
        shown.active = true;
        SavedTab next = new SavedTab("https://n/", "N", false);
        next.lastUsedMs = 7;
        doReturn(2)
                .when(mRules)
                .chooseTabToShow(
                        aryEq(new boolean[] {true, false, false}),
                        aryEq(new long[] {9, 8, 7}),
                        aryEq(new boolean[] {false, true, false}));
        List<SavedTab> kept = SpaceTabs.without(Arrays.asList(pin, hidden, shown, next), 2);
        assertEquals(List.of(pin, hidden, next), kept);
        assertTrue(next.active);
        assertFalse(pin.active);
        assertFalse(hidden.active);
    }

    // A pinned tab syncs by its pinned link, else by its address.
    @Test
    public void aPinnedTabSyncsByItsLink() {
        assertEquals(
                "https://mail/",
                SpaceTabs.pinnedLink(
                        "https://mail/inbox", new TabNames.Custom("", "https://mail/", false, "")));
        assertEquals("https://p/", SpaceTabs.pinnedLink("https://p/", TabNames.Custom.NONE));
        SavedTab saved = new SavedTab("https://mail/inbox", "M", true);
        assertEquals("https://mail/inbox", SpaceTabs.pinnedLink(saved));
        saved.pinnedUrl = "https://mail/";
        assertEquals("https://mail/", SpaceTabs.pinnedLink(saved));
    }

    // A pinned tab's ✕ puts it to sleep, once: asleep since it was listed, there is nothing left to
    // do. What was listed asleep, or isn't pinned, is closed.
    @Test
    public void aPinnedTabThatFellAsleepSinceItWasListed() {
        TabInfo awake = listed(5, "https://a/", true, "s5");
        TabInfo asleep = listed(5, "https://a/", true, "s5");
        asleep.asleep = true;
        assertTrue(SpaceTabs.sleptSince(awake, asleep));
        assertFalse(SpaceTabs.sleptSince(asleep, asleep));
        assertFalse(SpaceTabs.sleptSince(awake, awake));
        assertFalse(SpaceTabs.sleptSince(asleep, awake));
        TabInfo today = listed(6, "https://b/", false, "s6");
        TabInfo unloaded = listed(6, "https://b/", false, "s6");
        unloaded.asleep = true;
        assertFalse(SpaceTabs.sleptSince(today, unloaded));
    }

    // Blank tabs aren't saved, nor listed on another window's home, unless sync knows them; one
    // listed there is counted among all of its window's tabs.
    @Test
    public void whichTabsAreSavedAndWhereTheyAre() {
        TabInfo a = listed(1, "https://a/", false, "");
        TabInfo blank = listed(2, "chrome-native://newtab/", false, "");
        TabInfo wentBlank = listed(3, "chrome-native://newtab/", false, "s3");
        TabInfo b = listed(4, "https://b/", false, "s4");
        assertTrue(SpaceTabs.isSaved(a));
        assertFalse(SpaceTabs.isSaved(blank));
        assertTrue(SpaceTabs.isSaved(wentBlank));
        List<TabInfo> all = List.of(blank, a, wentBlank, blank, b);
        assertEquals(1, SpaceTabs.indexAmongAll(all, 0));
        assertEquals(2, SpaceTabs.indexAmongAll(all, 1));
        assertEquals(4, SpaceTabs.indexAmongAll(all, 2));
        assertEquals(-1, SpaceTabs.indexAmongAll(all, 3));
        assertEquals(-1, SpaceTabs.indexAmongAll(all, -1));
    }

    // A tab that was open and has gone is no other: not one with its address either.
    @Test
    public void anOpenTabThatHasGoneIsNoOther() {
        List<TabInfo> open = List.of(listed(6, "https://a/", true, ""));
        assertEquals(-1, SpaceTabs.indexOfTab(open, 0, listed(5, "https://a/", true, "")));
        assertEquals(0, SpaceTabs.indexOfTab(open, 0, listed(-1, "https://a/", true, "")));
    }

    // The live pinned tabs none of the synced ones is close, in order.
    @Test
    public void livePinnedTabsNoSyncedOneIsClose() {
        assertEquals(List.of(0, 2), SpaceTabs.closedBySync(4, new int[] {1, -1, 3}));
        assertEquals(List.of(), SpaceTabs.closedBySync(2, new int[] {1, 0}));
        assertEquals(List.of(0, 1), SpaceTabs.closedBySync(2, new int[0]));
        assertEquals(List.of(), SpaceTabs.closedBySync(0, new int[] {-1}));
    }

    @Test
    public void aGroupIdIsChromiumsTokenAsTheDesktopWritesIt() {
        Token token = new Token(0x0123456789ABCDEFL, 0xFEDCBA9876543210L);
        assertEquals("0123456789ABCDEFFEDCBA9876543210", token.toString());
        assertEquals(token, SpaceTabs.groupToken(token.toString()));
        assertEquals(token, SpaceTabs.groupToken("0123456789abcdeffedcba9876543210"));
        assertEquals(null, SpaceTabs.groupToken("g1"));
        assertEquals(null, SpaceTabs.groupToken(""));
        assertEquals(null, SpaceTabs.groupToken("0123456789ABCDEFFEDCBA987654321Z"));
    }
}
