// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.tabs.PinnedGroups;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * A space's page in the all-tabs view: pinned rows (PinnedGroups' rows, faked here as lb-core
 * gives them), then the Tabs section's, each group a collapsible part, each section as rows or
 * cards by its own switch.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class AllTabsPageTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private PinnedGroups.Natives mPinnedGroups;

    @Before
    public void setUp() {
        PinnedGroups.setNativesForTesting(mPinnedGroups);
        // Groups already whole.
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
    }

    private static TabInfo tab(boolean pinned, String group, boolean collapsed) {
        TabInfo tab = new TabInfo(1, "https://x/", "X", pinned);
        tab.groupId = group;
        tab.groupCollapsed = collapsed;
        return tab;
    }

    private static List<String> render(List<AllTabsPage.Item> items) {
        List<String> out = new ArrayList<>();
        for (AllTabsPage.Item item : items) out.add(item.toString());
        return out;
    }

    // A space with no tabs (its blank new tab wasn't saved) keeps both its headings, and offers a
    // new tab under them.
    @Test
    public void anEmptySpaceOffersANewTab() {
        List<AllTabsPage.Item> items = AllTabsPage.items(new ArrayList<>());
        assertEquals(List.of("LABEL@-1", "LABEL@-1", "NEW_TAB@-1"), render(items));
        assertEquals(true, items.get(0).pinnedLabel);
        assertEquals(false, items.get(1).pinnedLabel);
    }

    // A tab gone from between the headings: the next tab has its place, or the last one before.
    @Test
    public void theNearestTabIsTheNextOneElseTheLastBefore() {
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        List<AllTabsPage.Item> items =
                AllTabsPage.items(
                        new ArrayList<>(List.of(tab(true, "", false), tab(false, "", false))));
        assertEquals("LABEL@-1", items.get(0).toString());
        assertEquals("LABEL@-1", items.get(2).toString());
        assertEquals(1, AllTabsPage.nearestTab(items, 0));
        assertEquals(1, AllTabsPage.nearestTab(items, 1));
        assertEquals(3, AllTabsPage.nearestTab(items, 2));
        assertEquals(3, AllTabsPage.nearestTab(items, 9));
        assertEquals(1, AllTabsPage.nearestTab(items.subList(0, 3), 2));
        assertEquals(-1, AllTabsPage.nearestTab(AllTabsPage.items(new ArrayList<>()), 2));
    }

    // With no pinned tabs, "Pinned" still shows, empty, so a tab can be dragged up into it; with
    // no today tabs, "Tabs" shows, empty, under the pinned tabs.
    @Test
    public void bothSectionsShowWhenEmpty() {
        List<AllTabsPage.Item> items =
                AllTabsPage.items(Arrays.asList(tab(false, "", false), tab(false, "", false)));
        assertEquals(List.of("LABEL@-1", "LABEL@-1", "CARD@0", "CARD@1"), render(items));
        assertEquals(true, items.get(0).pinnedLabel);
        // A today tab dragged right under "Pinned" is pinned, first.
        List<AllTabsPage.Item> order = new ArrayList<>(items);
        order.add(1, order.remove(3));
        assertEquals("pinned after -1", AllTabsPage.drop(order, 1).toString());

        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        items = AllTabsPage.items(Arrays.asList(tab(true, "", false)));
        assertEquals(List.of("LABEL@-1", "PINNED_TAB@0", "LABEL@-1"), render(items));
        assertEquals(false, items.get(2).pinnedLabel);
    }

    // Incognito's page has no pinned tabs: one heading over its tabs, and with none only the
    // empty page.
    @Test
    public void incognitoHasOneSection() {
        assertEquals(
                List.of("NEW_TAB@-1"),
                render(AllTabsPage.incognitoItems(new ArrayList<>(), AllTabsPage.Look.DEFAULT)));
        assertEquals(
                List.of("LABEL@-1", "CARD@0"),
                render(AllTabsPage.incognitoItems(
                        Arrays.asList(tab(false, "", false)), AllTabsPage.Look.DEFAULT)));
    }

    // Loose tabs are cards after the "Tabs" label; a group is a section with its count,
    // and a collapsed one shows no cards. A line divides each group from what is around it.
    @Test
    public void todayGroupsAreSections() {
        List<TabInfo> tabs =
                Arrays.asList(
                        tab(false, "", false),
                        tab(false, "g", false),
                        tab(false, "g", false),
                        tab(false, "h", true),
                        tab(false, "", false));
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "LABEL@-1", "CARD@0", "DIVIDER@-1", "GROUP@1 2", "CARD@1 indented",
                        "CARD@2 indented", "DIVIDER@-1", "GROUP@3 1 collapsed", "DIVIDER@-1",
                        "CARD@4"),
                render(AllTabsPage.items(tabs)));
    }

    // A new tab's own home lists the space's other tabs, by their indices in the whole list; with
    // none, it is the empty space's page, under its headings.
    @Test
    public void aNewTabsHomeLeavesOutThatTab() {
        List<TabInfo> tabs =
                Arrays.asList(
                        tab(false, "", false), tab(false, "", false), tab(false, "", false));
        assertEquals(
                Arrays.asList("LABEL@-1", "LABEL@-1", "CARD@0", "CARD@2"),
                render(AllTabsPage.itemsWithout(tabs, 1)));
        assertEquals(
                Arrays.asList("LABEL@-1", "LABEL@-1", "CARD@1", "CARD@2"),
                render(AllTabsPage.itemsWithout(tabs, 0)));
        // The space's only tab is the new tab: the empty space's page.
        assertEquals(
                Arrays.asList("LABEL@-1", "LABEL@-1", "NEW_TAB@-1"),
                render(AllTabsPage.itemsWithout(Arrays.asList(tab(false, "", false)), 0)));
        // Out of range: every item.
        assertEquals(
                render(AllTabsPage.items(tabs)), render(AllTabsPage.itemsWithout(tabs, -1)));
    }

    // Pinned tabs come first under their label, laid out by lb-core's rows: a group header, its
    // tabs indented, and a tab hidden in a collapsed group left out; a line after the group.
    @Test
    public void pinnedTabsFollowLbCoresRows() {
        doReturn(new int[] {0, 0, 0, 1, -1, 0, 1, 1, -1, 1, 1, 0, -1, 2, 0, 1})
                .when(mPinnedGroups)
                .rows(any(), any(), any(), any());
        List<TabInfo> tabs =
                Arrays.asList(
                        tab(true, "pg", true),
                        tab(true, "pg", true),
                        tab(true, "", false),
                        tab(false, "", false));
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "PINNED_GROUP@0 2 collapsed", "PINNED_TAB@0 indented",
                        "DIVIDER@-1", "PINNED_TAB@2", "LABEL@-1", "CARD@3"),
                render(AllTabsPage.items(tabs)));
    }

    @Test
    public void labelsSayWhichArea() {
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        List<AllTabsPage.Item> items =
                AllTabsPage.items(Arrays.asList(tab(true, "", false), tab(false, "", false)));
        assertEquals(true, items.get(0).pinnedLabel);
        assertEquals(false, items.get(2).pinnedLabel);
    }

    // Each section's switch is its own: flipping one leaves the other.
    @Test
    public void eachSectionSwitchesOnItsOwn() {
        AllTabsPage.Look look = AllTabsPage.Look.DEFAULT;
        assertEquals(false, look.cards(/* pinned= */ true));
        assertEquals(true, look.cards(/* pinned= */ false));
        AllTabsPage.Look pinnedCards = look.switched(/* pinned= */ true);
        assertEquals(true, pinnedCards.cards(true));
        assertEquals(true, pinnedCards.cards(false));
        AllTabsPage.Look tabRows = look.switched(/* pinned= */ false);
        assertEquals(false, tabRows.cards(true));
        assertEquals(false, tabRows.cards(false));
        // Switching twice is back where it started.
        assertEquals(false, pinnedCards.switched(true).cards(true));
    }

    // The look decides each tab item's drawing; groups and labels don't change.
    @Test
    public void theLookDrawsEachSectionsTabs() {
        doReturn(new int[] {-1, 0, 0, 1, -1, 1, 0, 1}).when(mPinnedGroups)
                .rows(any(), any(), any(), any());
        List<TabInfo> tabs =
                Arrays.asList(
                        tab(true, "", false),
                        tab(true, "", false),
                        tab(false, "g", false),
                        tab(false, "", false));
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "PINNED_TAB@0 card", "PINNED_TAB@1 card", "LABEL@-1",
                        "GROUP@2 1", "CARD@2 indented row", "DIVIDER@-1", "CARD@3 row"),
                render(AllTabsPage.items(tabs, new AllTabsPage.Look(true, false))));
        // The default draws pinned tabs as rows and the others as cards.
        assertEquals(
                render(AllTabsPage.items(tabs)),
                render(AllTabsPage.items(tabs, AllTabsPage.Look.DEFAULT)));
        // A new tab's home keeps the look.
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "PINNED_TAB@0 card", "PINNED_TAB@1 card", "LABEL@-1",
                        "GROUP@2 1", "CARD@2 indented row"),
                render(AllTabsPage.itemsWithout(tabs, 3, new AllTabsPage.Look(true, false))));
    }

    // A dragged tab lands in the section of the heading above it, after the tab above it there.
    @Test
    public void aDroppedTabFollowsTheTabAboveIt() {
        doReturn(new int[] {-1, 0, 0, 1, -1, 1, 0, 1}).when(mPinnedGroups)
                .rows(any(), any(), any(), any());
        List<TabInfo> tabs =
                Arrays.asList(
                        tab(true, "", false),
                        tab(true, "", false),
                        tab(false, "", false),
                        tab(false, "", false));
        // "Pinned", P0, P1, "Tabs", T2, T3.
        List<AllTabsPage.Item> items = new ArrayList<>(AllTabsPage.items(tabs));
        assertEquals("LABEL@-1", items.get(3).toString());
        // T3 dragged up between P0 and P1: pinned, after P0.
        items.add(2, items.remove(5));
        assertEquals("pinned after 0", AllTabsPage.drop(items, 2).toString());
        // Right under "Pinned": first pinned.
        items = new ArrayList<>(AllTabsPage.items(tabs));
        items.add(1, items.remove(5));
        assertEquals("pinned after -1", AllTabsPage.drop(items, 1).toString());
        // P0 dragged right under "Tabs": unpinned, first of the tabs.
        items = new ArrayList<>(AllTabsPage.items(tabs));
        items.add(3, items.remove(1));
        assertEquals("tabs after -1", AllTabsPage.drop(items, 3).toString());
        // T2 dragged below T3: after T3.
        items = new ArrayList<>(AllTabsPage.items(tabs));
        items.add(5, items.remove(4));
        assertEquals("tabs after 3", AllTabsPage.drop(items, 5).toString());
    }

    // Under a group's header, a tab goes after the group's last tab; with no heading above it,
    // it takes the first section's.
    @Test
    public void aDropAfterAGroupGoesAfterItsLastTab() {
        List<TabInfo> tabs =
                Arrays.asList(
                        tab(false, "g", true),
                        tab(false, "g", true),
                        tab(false, "", false));
        // "Pinned" (empty), "Tabs", GROUP g (collapsed), its line, T2.
        List<AllTabsPage.Item> items = new ArrayList<>(AllTabsPage.items(tabs));
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "LABEL@-1", "GROUP@0 2 collapsed", "DIVIDER@-1", "CARD@2"),
                render(items));
        assertEquals("tabs after 1", AllTabsPage.drop(items, 4).toString());
        // Dropped right under the group's header, above its line: after the group too.
        items.add(3, items.remove(4));
        assertEquals("tabs after 1", AllTabsPage.drop(items, 3).toString());
        // Above every heading: the first section's, pinned.
        items.add(0, items.remove(3));
        assertEquals("pinned after -1", AllTabsPage.drop(items, 0).toString());
    }

    // A group first in its section has no line above it; two groups in a row have one between
    // them, as do pinned groups and the loose pinned tabs around them.
    @Test
    public void linesGoOnlyBetweenAGroupAndWhatIsBesideIt() {
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "LABEL@-1", "GROUP@0 1", "CARD@0 indented", "DIVIDER@-1", "GROUP@1 1",
                        "CARD@1 indented"),
                render(AllTabsPage.items(Arrays.asList(
                        tab(false, "g", false), tab(false, "h", false)))));
        // No group: no lines.
        assertEquals(
                Arrays.asList("LABEL@-1", "LABEL@-1", "CARD@0", "CARD@1"),
                render(AllTabsPage.items(Arrays.asList(
                        tab(false, "", false), tab(false, "", false)))));
        // Pinned: P0, then group pg (header, its tab), then P2: lines on both sides of the group.
        doReturn(new int[] {-1, 0, 0, 1, 0, 0, 0, 1, -1, 1, 1, 1, -1, 2, 0, 1})
                .when(mPinnedGroups)
                .rows(any(), any(), any(), any());
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "PINNED_TAB@0", "DIVIDER@-1", "PINNED_GROUP@1 1",
                        "PINNED_TAB@1 indented", "DIVIDER@-1", "PINNED_TAB@2", "LABEL@-1"),
                render(AllTabsPage.items(Arrays.asList(
                        tab(true, "", false), tab(true, "pg", false), tab(true, "", false)))));
    }

    // A split pinned group (an older saved list) reaches lb-core's rows normalized: one header
    // per run, not two headers of one group.
    @Test
    public void pinnedGroupsAreNormalizedForTheRows() {
        doReturn(new String[] {"g", "", "g2"}).when(mPinnedGroups).normalize(any());
        doReturn(new int[0]).when(mPinnedGroups).rows(any(), any(), any(), any());
        AllTabsPage.items(
                Arrays.asList(tab(true, "g", false), tab(true, "", false), tab(true, "g", true)));
        ArgumentCaptor<String[]> items = ArgumentCaptor.forClass(String[].class);
        ArgumentCaptor<String[]> groups = ArgumentCaptor.forClass(String[].class);
        ArgumentCaptor<boolean[]> collapsed = ArgumentCaptor.forClass(boolean[].class);
        verify(mPinnedGroups).rows(items.capture(), any(), groups.capture(), collapsed.capture());
        assertArrayEquals(new String[] {"g", "", "g2"}, items.getValue());
        assertArrayEquals(new String[] {"g", "g2"}, groups.getValue());
        assertArrayEquals(new boolean[] {false, true}, collapsed.getValue());
    }

    // Home opens on the shown tab's item: its own, or the header of the collapsed group it is in.
    @Test
    public void theShownTabsItem() {
        List<TabInfo> tabs =
                Arrays.asList(
                        tab(false, "", false),
                        tab(false, "g", true),
                        tab(false, "g", true),
                        tab(false, "", false));
        List<AllTabsPage.Item> items = AllTabsPage.items(tabs);
        assertEquals(
                Arrays.asList(
                        "LABEL@-1", "LABEL@-1", "CARD@0", "DIVIDER@-1", "GROUP@1 2 collapsed",
                        "DIVIDER@-1", "CARD@3"),
                render(items));
        assertEquals(-1, AllTabsPage.itemOfShownTab(items, tabs)); // none is shown
        tabs.get(3).active = true;
        assertEquals(6, AllTabsPage.itemOfShownTab(items, tabs));
        tabs.get(3).active = false;
        tabs.get(2).active = true;
        assertEquals(4, AllTabsPage.itemOfShownTab(items, tabs));
        // The group open: the tab itself, not its header.
        tabs.get(1).groupCollapsed = false;
        tabs.get(2).groupCollapsed = false;
        List<AllTabsPage.Item> open = AllTabsPage.items(tabs);
        assertEquals("CARD@2 indented", open.get(6).toString());
        assertEquals(6, AllTabsPage.itemOfShownTab(open, tabs));
    }

    // Home scrolls the shown tab's item a quarter down the room, only if it isn't in view, and never
    // under ＋, which the room ends above.
    @Test
    public void whereHomeScrollsTheShownTab() {
        assertEquals(200, AllTabsPage.revealOffset(800, 0, 0)); // not laid out
        assertEquals(AllTabsPage.IN_VIEW, AllTabsPage.revealOffset(800, 100, 234));
        assertEquals(AllTabsPage.IN_VIEW, AllTabsPage.revealOffset(800, 0, 234));
        assertEquals(AllTabsPage.IN_VIEW, AllTabsPage.revealOffset(800, 566, 234));
        assertEquals(200, AllTabsPage.revealOffset(800, -1, 234)); // cut off at the top
        assertEquals(200, AllTabsPage.revealOffset(800, 567, 234)); // cut off at the bottom
        assertEquals(46, AllTabsPage.revealOffset(280, 70, 234)); // a short window
        assertEquals(AllTabsPage.IN_VIEW, AllTabsPage.revealOffset(280, 46, 234));
        assertEquals(0, AllTabsPage.revealOffset(200, 50, 234)); // no room for all of it
    }
}
