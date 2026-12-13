// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.Context;

import org.chromium.build.annotations.NullMarked;

import app.littlebrowser.lb.tabs.TabNames;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/**
 * The ⋯ / ⋮ menu of the shell's windows. On tablets it is the desktop's (docs/ux.md §10, Tablets),
 * less new windows and extensions, with no icon row. The phone's ⋯ menu (docs/ux.md §10, the
 * bar) is trimmed to fit without scrolling. Over a page: the
 * icon row (forward, Pin, page info, reload), then under a header with the tab's title the shown
 * tab's own items, those of its hold menu, then Downloads and Settings. On home, which shows no
 * tab: New tab, New incognito tab, History, Downloads, Bookmarks, Import bookmarks…, Settings.
 * phone-menu.patch draws it in Chromium's menu, building Chromium's own items with Chromium's
 * builders; the shell carries out its own (LbPhoneShell.onMenuItem).
 */
@NullMarked
public final class PhoneMenu {
    /** What an entry is: the shell's own (ITEM, SUBMENU, HEADER) or one Chromium builds. */
    public enum Kind {
        ICON_ROW,
        HEADER,
        ITEM,
        SUBMENU,
        DIVIDER,
        SHARE,
        FIND,
        DOWNLOADS,
        SETTINGS,
        NEW_TAB,
        NEW_INCOGNITO_TAB,
        HISTORY,
        BOOKMARKS,
        // The tablet's: Chromium's submenus and items as its desktop-like menu has them.
        PAYMENT_METHODS,
        ADDRESSES,
        HISTORY_MENU,
        DELETE_DATA,
        ZOOM,
        TRANSLATE,
        SHARE_MENU,
        ABOUT
    }

    /** The most spaces Move to Space ▸ lists, one menu id each (R.id.lb_menu_space_0…). */
    public static final int MAX_SPACES = 8;

    /** One entry, in order. */
    public static final class Entry {
        public final Kind kind;

        /** For ITEM and SUBMENU: the id the menu hands back (LbPhoneShell.onMenuItem). */
        public final int id;

        /** The label's string resource, where {@link #label} is empty. */
        public final int titleRes;

        /** The label as given (a tab's title, a space's name, lb-core's label); or empty. */
        public final String label;

        public final boolean enabled;

        /** For ICON_ROW: the tab is pinned (Pin filled). */
        public final boolean checked;

        public final List<Entry> children;

        Entry(
                Kind kind,
                int id,
                int titleRes,
                String label,
                boolean enabled,
                boolean checked,
                List<Entry> children) {
            this.kind = kind;
            this.id = id;
            this.titleRes = titleRes;
            this.label = label;
            this.enabled = enabled;
            this.checked = checked;
            this.children = children;
        }

        static Entry of(Kind kind) {
            return new Entry(kind, 0, 0, "", true, false, Collections.emptyList());
        }

        static Entry item(int id, int titleRes, String label, boolean enabled) {
            return new Entry(Kind.ITEM, id, titleRes, label, enabled, false, Collections.emptyList());
        }

        /** The label to show. */
        public String title(Context context) {
            return label.isEmpty() ? context.getString(titleRes) : label;
        }

        @Override
        public String toString() {
            String out = kind.name();
            if (kind == Kind.ITEM || kind == Kind.SUBMENU || kind == Kind.HEADER) {
                out += " " + (label.isEmpty() ? "#" + titleRes : label);
            }
            if (!enabled) out += " off";
            if (checked) out += " checked";
            if (!children.isEmpty()) out += " " + children;
            return out;
        }
    }

    private PhoneMenu() {}

    /**
     * The tablet's ⋮ menu, the desktop's: New tab, New incognito tab; Spaces ▸ ({@code spaces},
     * every space's label in order, then New space… and Archived tabs), Autofill ▸ (Payment methods,
     * Addresses and more: no password manager of Chromium's, docs/design.md §7.8), History ▸,
     * Downloads, Bookmarks and lists ▸ (Add or Remove Bookmark, the bookmark manager, Import
     * bookmarks…), Delete browsing data…; Zoom; Translate…, Find in page, Share ▸; About, Settings.
     * Over an incognito tab Bookmarks and lists ▸ has no Add Bookmark.
     */
    public static List<Entry> forTablet(
            List<String> spaces, boolean incognito, boolean bookmarked) {
        List<Entry> entries = new ArrayList<>();
        entries.add(Entry.of(Kind.NEW_TAB));
        entries.add(Entry.of(Kind.NEW_INCOGNITO_TAB));
        entries.add(Entry.of(Kind.DIVIDER));
        List<Entry> spaceItems = new ArrayList<>();
        for (int i = 0; i < spaces.size() && i < MAX_SPACES; i++) {
            spaceItems.add(Entry.item(goSpaceId(i), 0, spaces.get(i), true));
        }
        spaceItems.add(Entry.item(R.id.lb_menu_new_space, R.string.lb_new_space, "", true));
        spaceItems.add(
                Entry.item(R.id.lb_menu_archived_tabs, R.string.lb_archived_tabs, "", true));
        entries.add(
                new Entry(
                        Kind.SUBMENU,
                        R.id.lb_menu_spaces,
                        R.string.lb_spaces,
                        "",
                        true,
                        false,
                        spaceItems));
        entries.add(
                new Entry(
                        Kind.SUBMENU,
                        R.id.lb_menu_autofill,
                        R.string.lb_autofill,
                        "",
                        true,
                        false,
                        Arrays.asList(Entry.of(Kind.PAYMENT_METHODS), Entry.of(Kind.ADDRESSES))));
        entries.add(Entry.of(Kind.HISTORY_MENU));
        entries.add(Entry.of(Kind.DOWNLOADS));
        List<Entry> bookmarks = new ArrayList<>();
        if (!incognito) {
            bookmarks.add(
                    bookmarked
                            ? Entry.item(
                                    R.id.lb_menu_remove_bookmark, R.string.lb_remove_bookmark, "", true)
                            : Entry.item(
                                    R.id.lb_menu_add_bookmark, R.string.lb_add_bookmark, "", true));
        }
        bookmarks.add(Entry.of(Kind.BOOKMARKS));
        bookmarks.add(
                Entry.item(R.id.lb_menu_import_bookmarks, R.string.lb_import_bookmarks, "", true));
        entries.add(
                new Entry(
                        Kind.SUBMENU,
                        R.id.lb_menu_bookmarks_and_lists,
                        R.string.lb_bookmarks_and_lists,
                        "",
                        true,
                        false,
                        bookmarks));
        entries.add(Entry.of(Kind.DELETE_DATA));
        entries.add(Entry.of(Kind.DIVIDER));
        entries.add(Entry.of(Kind.ZOOM));
        entries.add(Entry.of(Kind.DIVIDER));
        entries.add(Entry.of(Kind.TRANSLATE));
        entries.add(Entry.of(Kind.FIND));
        entries.add(Entry.of(Kind.SHARE_MENU));
        entries.add(Entry.of(Kind.DIVIDER));
        entries.add(Entry.of(Kind.ABOUT));
        entries.add(Entry.of(Kind.SETTINGS));
        return entries;
    }

    /** The menu on home: no tab is shown there. */
    public static List<Entry> forHome() {
        List<Entry> entries = new ArrayList<>();
        entries.add(Entry.of(Kind.NEW_TAB));
        entries.add(Entry.of(Kind.NEW_INCOGNITO_TAB));
        entries.add(Entry.of(Kind.DIVIDER));
        entries.add(Entry.of(Kind.HISTORY));
        entries.add(Entry.of(Kind.DOWNLOADS));
        entries.add(Entry.of(Kind.BOOKMARKS));
        entries.add(
                Entry.item(
                        R.id.lb_menu_import_bookmarks, R.string.lb_import_bookmarks, "", true));
        entries.add(Entry.of(Kind.SETTINGS));
        return entries;
    }

    /**
     * The menu over a page, for the shown tab titled {@code title}: {@code incognito}, {@code
     * pinned}, {@code bookmarked}; {@code nameItems} TabNames' items for it; {@code otherSpaces}
     * the labels of the spaces it can move to, in order. An incognito tab has no Pin and none of
     * the hold menu's items but Close Tab.
     */
    public static List<Entry> forPage(
            String title,
            boolean incognito,
            boolean pinned,
            boolean bookmarked,
            List<TabNames.MenuItem> nameItems,
            List<String> otherSpaces) {
        List<Entry> entries = new ArrayList<>();
        entries.add(
                new Entry(
                        Kind.ICON_ROW,
                        R.id.lb_menu_pin,
                        pinned ? R.string.lb_unpin : R.string.lb_pin,
                        "",
                        !incognito,
                        pinned && !incognito,
                        Collections.emptyList()));
        entries.add(
                new Entry(
                        Kind.HEADER,
                        R.id.lb_menu_tab_header,
                        0,
                        title,
                        true,
                        false,
                        Collections.emptyList()));
        if (!incognito) {
            List<Entry> link = new ArrayList<>();
            for (TabNames.MenuItem name : nameItems) {
                switch (name.command) {
                    case RENAME ->
                            entries.add(
                                    Entry.item(
                                            R.id.lb_menu_rename,
                                            R.string.lb_rename_tab,
                                            name.label,
                                            name.enabled));
                    case EDIT_PINNED_LINK ->
                            link.add(
                                    Entry.item(
                                            R.id.lb_menu_edit_link,
                                            R.string.lb_edit_link,
                                            name.label,
                                            name.enabled));
                    case USE_PAGE_AS_PINNED_LINK ->
                            link.add(
                                    Entry.item(
                                            R.id.lb_menu_use_page_as_link,
                                            R.string.lb_use_page_as_link,
                                            name.label,
                                            name.enabled));
                }
            }
            if (pinned && !link.isEmpty()) {
                entries.add(
                        new Entry(
                                Kind.SUBMENU,
                                R.id.lb_menu_pinned_link,
                                R.string.lb_pinned_link,
                                "",
                                true,
                                false,
                                link));
            }
            if (!otherSpaces.isEmpty()) {
                List<Entry> spaces = new ArrayList<>();
                for (int i = 0; i < otherSpaces.size() && i < MAX_SPACES; i++) {
                    spaces.add(Entry.item(spaceId(i), 0, otherSpaces.get(i), true));
                }
                entries.add(
                        new Entry(
                                Kind.SUBMENU,
                                R.id.lb_menu_move_to_space,
                                R.string.lb_move_to_space,
                                "",
                                true,
                                false,
                                spaces));
            }
            entries.add(
                    Entry.item(R.id.lb_menu_add_to_new_group, R.string.lb_add_to_new_group, "", true));
            entries.add(
                    bookmarked
                            ? Entry.item(
                                    R.id.lb_menu_remove_bookmark, R.string.lb_remove_bookmark, "", true)
                            : Entry.item(
                                    R.id.lb_menu_add_bookmark, R.string.lb_add_bookmark, "", true));
        }
        entries.add(Entry.of(Kind.SHARE));
        entries.add(Entry.of(Kind.FIND));
        entries.add(Entry.item(R.id.lb_menu_close_tab, R.string.lb_close_tab, "", true));
        entries.add(Entry.of(Kind.DIVIDER));
        entries.add(Entry.of(Kind.DOWNLOADS));
        entries.add(Entry.of(Kind.SETTINGS));
        return entries;
    }

    /** The icon row's Pin: filled while the tab is pinned. */
    public static int pinIcon(boolean pinned) {
        return pinned ? R.drawable.lb_pin_filled : R.drawable.lb_pin;
    }

    /** The menu id of Move to Space ▸'s {@code index}th space. */
    static int spaceId(int index) {
        return switch (index) {
            case 0 -> R.id.lb_menu_space_0;
            case 1 -> R.id.lb_menu_space_1;
            case 2 -> R.id.lb_menu_space_2;
            case 3 -> R.id.lb_menu_space_3;
            case 4 -> R.id.lb_menu_space_4;
            case 5 -> R.id.lb_menu_space_5;
            case 6 -> R.id.lb_menu_space_6;
            default -> R.id.lb_menu_space_7;
        };
    }

    /** The menu id of the tablet's Spaces ▸'s {@code index}th space. */
    static int goSpaceId(int index) {
        return switch (index) {
            case 0 -> R.id.lb_menu_go_space_0;
            case 1 -> R.id.lb_menu_go_space_1;
            case 2 -> R.id.lb_menu_go_space_2;
            case 3 -> R.id.lb_menu_go_space_3;
            case 4 -> R.id.lb_menu_go_space_4;
            case 5 -> R.id.lb_menu_go_space_5;
            case 6 -> R.id.lb_menu_go_space_6;
            default -> R.id.lb_menu_go_space_7;
        };
    }

    /** Which space of Spaces ▸ menu id {@code id} is, or -1 for another id. */
    static int goSpaceIndex(int id) {
        for (int i = 0; i < MAX_SPACES; i++) {
            if (goSpaceId(i) == id) return i;
        }
        return -1;
    }

    /** Which space of Move to Space ▸ menu id {@code id} is, or -1 for another id. */
    static int spaceIndex(int id) {
        for (int i = 0; i < MAX_SPACES; i++) {
            if (spaceId(i) == id) return i;
        }
        return -1;
    }
}
