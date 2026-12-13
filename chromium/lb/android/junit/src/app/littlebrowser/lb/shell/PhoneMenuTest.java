// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.tabs.TabNames;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** The phone's ⋯ menu: home's, and a page's with the shown tab's own items. */
@RunWith(BaseRobolectricTestRunner.class)
public class PhoneMenuTest {
    private static final TabNames.MenuItem RENAME =
            new TabNames.MenuItem(TabNames.Command.RENAME, "Rename Tab…", true);
    private static final TabNames.MenuItem EDIT_LINK =
            new TabNames.MenuItem(TabNames.Command.EDIT_PINNED_LINK, "Edit Link…", true);
    private static final TabNames.MenuItem USE_PAGE =
            new TabNames.MenuItem(
                    TabNames.Command.USE_PAGE_AS_PINNED_LINK, "Use Current Page as Link", false);

    private static List<String> kinds(List<PhoneMenu.Entry> entries) {
        List<String> out = new ArrayList<>();
        for (PhoneMenu.Entry entry : entries) out.add(entry.kind.name());
        return out;
    }

    // Home shows no tab: only what opens or finds tabs, Import, Downloads and Settings.
    @Test
    public void homesMenuHasNoTabItems() {
        assertEquals(
                Arrays.asList(
                        "NEW_TAB", "NEW_INCOGNITO_TAB", "DIVIDER", "HISTORY", "DOWNLOADS",
                        "BOOKMARKS", "ITEM", "SETTINGS"),
                kinds(PhoneMenu.forHome()));
        assertEquals(R.id.lb_menu_import_bookmarks, PhoneMenu.forHome().get(6).id);
    }

    // Over a today tab: the icon row with Pin off, the tab's header, its items, then Downloads
    // and Settings; no New tab, incognito, History, Bookmarks or Import.
    @Test
    public void aPagesMenuHasTheTabsItems() {
        List<PhoneMenu.Entry> entries =
                PhoneMenu.forPage(
                        "Mail", false, false, false, Arrays.asList(RENAME), Arrays.asList("💼 Work"));
        assertEquals(
                Arrays.asList(
                        "ICON_ROW", "HEADER Mail", "ITEM Rename Tab…",
                        "SUBMENU #" + R.string.lb_move_to_space + " [ITEM 💼 Work]",
                        "ITEM #" + R.string.lb_add_to_new_group,
                        "ITEM #" + R.string.lb_add_bookmark, "SHARE", "FIND",
                        "ITEM #" + R.string.lb_close_tab, "DIVIDER", "DOWNLOADS", "SETTINGS"),
                render(entries));
        assertEquals(R.id.lb_menu_pin, entries.get(0).id);
        assertEquals(R.string.lb_pin, entries.get(0).titleRes);
        assertEquals(PhoneMenu.spaceId(0), entries.get(3).children.get(0).id);
    }

    // A pinned tab's Pin is filled, and its link items are under Pinned Link ▸; a bookmarked page
    // offers Remove Bookmark; with no other space there is no Move to Space.
    @Test
    public void aPinnedBookmarkedTab() {
        List<PhoneMenu.Entry> entries =
                PhoneMenu.forPage(
                        "Docs",
                        false,
                        true,
                        true,
                        Arrays.asList(RENAME, EDIT_LINK, USE_PAGE),
                        new ArrayList<>());
        assertEquals(
                Arrays.asList(
                        "ICON_ROW checked", "HEADER Docs", "ITEM Rename Tab…",
                        "SUBMENU #" + R.string.lb_pinned_link
                                + " [ITEM Edit Link…, ITEM Use Current Page as Link off]",
                        "ITEM #" + R.string.lb_add_to_new_group,
                        "ITEM #" + R.string.lb_remove_bookmark, "SHARE", "FIND",
                        "ITEM #" + R.string.lb_close_tab, "DIVIDER", "DOWNLOADS", "SETTINGS"),
                render(entries));
        assertEquals(R.string.lb_unpin, entries.get(0).titleRes);
        assertEquals(R.id.lb_menu_remove_bookmark, entries.get(5).id);
    }

    // An incognito tab: Pin off, none of the hold menu's items but Close Tab.
    @Test
    public void anIncognitoTab() {
        assertEquals(
                Arrays.asList(
                        "ICON_ROW off", "HEADER Secret", "SHARE", "FIND",
                        "ITEM #" + R.string.lb_close_tab, "DIVIDER", "DOWNLOADS", "SETTINGS"),
                render(
                        PhoneMenu.forPage(
                                "Secret",
                                true,
                                false,
                                false,
                                Arrays.asList(RENAME),
                                Arrays.asList("💼 Work"))));
    }

    // Move to Space ▸ lists at most MAX_SPACES spaces, each with its own id.
    @Test
    public void moveToSpaceListsAtMostEightSpaces() {
        List<String> spaces = new ArrayList<>();
        for (int i = 0; i < 10; i++) spaces.add("S" + i);
        PhoneMenu.Entry move =
                PhoneMenu.forPage("T", false, false, false, new ArrayList<>(), spaces).get(2);
        assertEquals(PhoneMenu.MAX_SPACES, move.children.size());
        for (int i = 0; i < PhoneMenu.MAX_SPACES; i++) {
            assertEquals(i, PhoneMenu.spaceIndex(move.children.get(i).id));
        }
        assertEquals(-1, PhoneMenu.spaceIndex(R.id.lb_menu_pin));
    }

    // A tablet's ⋮ menu is the desktop's, less new windows and extensions, with no icon row.
    @Test
    public void aTabletsMenuIsTheDesktops() {
        List<PhoneMenu.Entry> entries =
                PhoneMenu.forTablet(Arrays.asList("A Personal", "B Work"), false, false);
        assertEquals(
                Arrays.asList(
                        "NEW_TAB", "NEW_INCOGNITO_TAB", "DIVIDER", "SUBMENU", "SUBMENU",
                        "HISTORY_MENU", "DOWNLOADS", "SUBMENU", "DELETE_DATA", "DIVIDER", "ZOOM",
                        "DIVIDER", "TRANSLATE", "FIND", "SHARE_MENU", "DIVIDER", "ABOUT",
                        "SETTINGS"),
                kinds(entries));
        // Spaces ▸: every space, then New space… and Archived tabs, as the desktop's Spaces menu.
        PhoneMenu.Entry spaces = entries.get(3);
        assertEquals(R.id.lb_menu_spaces, spaces.id);
        assertEquals(4, spaces.children.size());
        assertEquals("B Work", spaces.children.get(1).label);
        assertEquals(0, PhoneMenu.goSpaceIndex(spaces.children.get(0).id));
        assertEquals(1, PhoneMenu.goSpaceIndex(spaces.children.get(1).id));
        assertEquals(R.id.lb_menu_new_space, spaces.children.get(2).id);
        assertEquals(R.id.lb_menu_archived_tabs, spaces.children.get(3).id);
        assertEquals(R.string.lb_archived_tabs, spaces.children.get(3).titleRes);
        // Autofill ▸: Chromium's Payment methods and Addresses and more, and no password manager
        // of Chromium's (docs/design.md §7.8).
        PhoneMenu.Entry autofill = entries.get(4);
        assertEquals(R.id.lb_menu_autofill, autofill.id);
        assertEquals(R.string.lb_autofill, autofill.titleRes);
        assertEquals(Arrays.asList("PAYMENT_METHODS", "ADDRESSES"), kinds(autofill.children));
        assertEquals(-1, PhoneMenu.goSpaceIndex(PhoneMenu.spaceId(0)));
        // Bookmarks and lists ▸: Add Bookmark, the bookmark manager, Import.
        PhoneMenu.Entry bookmarks = entries.get(7);
        assertEquals(R.id.lb_menu_bookmarks_and_lists, bookmarks.id);
        assertEquals(
                Arrays.asList("ITEM", "BOOKMARKS", "ITEM"), kinds(bookmarks.children));
        assertEquals(R.id.lb_menu_add_bookmark, bookmarks.children.get(0).id);
        assertEquals(R.id.lb_menu_import_bookmarks, bookmarks.children.get(2).id);
    }

    // A bookmarked page offers Remove Bookmark; an incognito tab neither.
    @Test
    public void aTabletsBookmarksFollowThePage() {
        assertEquals(
                R.id.lb_menu_remove_bookmark,
                PhoneMenu.forTablet(Arrays.asList("A"), false, true).get(7).children.get(0).id);
        assertEquals(
                Arrays.asList("BOOKMARKS", "ITEM"),
                kinds(PhoneMenu.forTablet(Arrays.asList("A"), true, false).get(7).children));
    }

    private static List<String> render(List<PhoneMenu.Entry> entries) {
        List<String> out = new ArrayList<>();
        for (PhoneMenu.Entry entry : entries) out.add(entry.toString());
        return out;
    }
}
