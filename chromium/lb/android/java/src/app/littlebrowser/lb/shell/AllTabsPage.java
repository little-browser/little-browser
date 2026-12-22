// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import org.chromium.build.annotations.NullMarked;

import app.littlebrowser.lb.tabs.PinnedGroups;

import java.util.ArrayList;
import java.util.List;

/**
 * What one space's page of the all-tabs view shows (docs/ux.md §10, Home): the Pinned section, a
 * pinned group as a header among its tabs (PinnedGroups' rows, lb-core's rule), then the Tabs
 * section, each tab group a collapsible part of it (§6.1, Phones). Within a section a line
 * divides each group from what comes before and after it. Each section shows its tabs as rows or
 * cards, as its own switch says ({@link Look}). Pure: AllTabsView draws the items.
 */
@NullMarked
public final class AllTabsPage {
    /** What an item of the page is. */
    public enum Kind {
        /** A section's heading, "Pinned" or "Tabs", with its rows / cards switch. */
        LABEL,
        /** A pinned group's header row. */
        PINNED_GROUP,
        /** A pinned tab: a row, or a card when the Pinned section shows cards. */
        PINNED_TAB,
        /** A today group's section header: name and count. */
        GROUP,
        /** A tab of the Tabs section: a card, or a row when the section shows rows. */
        CARD,
        /**
         * A space with no tabs (blank new tabs aren't saved), under its empty sections: "+ New
         * tab", which opens the space with one.
         */
        NEW_TAB,
        /** The line between a group and the group or loose tabs before or after it. */
        DIVIDER
    }

    /** How each section shows its tabs: as cards, or as rows. */
    public static final class Look {
        public final boolean pinnedCards;
        public final boolean tabCards;

        public Look(boolean pinnedCards, boolean tabCards) {
            this.pinnedCards = pinnedCards;
            this.tabCards = tabCards;
        }

        /** What a section shows before its switch is used: pinned rows, tab cards. */
        public static final Look DEFAULT = new Look(false, true);

        /** This look with {@code pinned}'s section switched over. */
        public Look switched(boolean pinned) {
            return pinned ? new Look(!pinnedCards, tabCards) : new Look(pinnedCards, !tabCards);
        }

        /** Whether section {@code pinned} shows cards. */
        public boolean cards(boolean pinned) {
            return pinned ? pinnedCards : tabCards;
        }
    }

    /** One item, in order. */
    public static final class Item {
        public final Kind kind;

        /** For a tab: its index in the page's tabs; for a group: its first tab's. */
        public final int tab;

        /** For a label: which ("Pinned" is true). */
        public final boolean pinnedLabel;

        /** A pinned tab inside a pinned group. */
        public final boolean indented;

        /** For a group: how many tabs it has, and whether it is collapsed. */
        public final int count;

        public final boolean collapsed;

        /** For a tab: whether it is drawn as a card (else a row). */
        public final boolean asCard;

        Item(Kind kind, int tab, boolean pinnedLabel, boolean indented, int count,
                boolean collapsed, boolean asCard) {
            this.kind = kind;
            this.tab = tab;
            this.pinnedLabel = pinnedLabel;
            this.indented = indented;
            this.count = count;
            this.collapsed = collapsed;
            this.asCard = asCard;
        }

        Item(Kind kind, int tab, boolean pinnedLabel, boolean indented, int count,
                boolean collapsed) {
            this(kind, tab, pinnedLabel, indented, count, collapsed, kind == Kind.CARD);
        }

        /** Whether this item is a tab, a row or a card. */
        public boolean isTab() {
            return kind == Kind.PINNED_TAB || kind == Kind.CARD;
        }

        @Override
        public String toString() {
            return kind + "@" + tab + (indented ? " indented" : "")
                    + (isTab() && asCard != (kind == Kind.CARD) ? (asCard ? " card" : " row") : "")
                    + (kind == Kind.GROUP || kind == Kind.PINNED_GROUP
                            ? " " + count + (collapsed ? " collapsed" : "")
                            : "");
        }
    }

    /**
     * The tab for the keyboard or the screen reader once the tab at {@code at} has gone: the first
     * from there on, else the last before; -1 with no tab left.
     */
    static int nearestTab(List<Item> items, int at) {
        for (int i = at; i < items.size(); i++) {
            if (items.get(i).isTab()) return i;
        }
        for (int i = Math.min(at, items.size()) - 1; i >= 0; i--) {
            if (items.get(i).isTab()) return i;
        }
        return -1;
    }

    /** Where a tab dragged on a page lands: its section, and the tab it goes after. */
    public static final class Drop {
        public final boolean pinned;

        /** The index in the page's tabs of the tab it goes after; -1: first of its section. */
        public final int after;

        Drop(boolean pinned, int after) {
            this.pinned = pinned;
            this.after = after;
        }

        @Override
        public String toString() {
            return (pinned ? "pinned" : "tabs") + " after " + after;
        }
    }

    private AllTabsPage() {}

    /**
     * Where the tab at {@code at} of {@code order} (the page's items as the drag left them) lands:
     * the section of the heading above it (above every heading: the first section's), after the
     * tab above it in that section (after a group's last tab), or first in it.
     */
    public static Drop drop(List<Item> order, int at) {
        boolean pinned = false;
        boolean labelled = false;
        for (int i = at - 1; i >= 0 && !labelled; i--) {
            if (order.get(i).kind == Kind.LABEL) {
                pinned = order.get(i).pinnedLabel;
                labelled = true;
            }
        }
        if (!labelled) {
            for (int i = at + 1; i < order.size() && !labelled; i++) {
                if (order.get(i).kind == Kind.LABEL) {
                    pinned = order.get(i).pinnedLabel;
                    labelled = true;
                }
            }
        }
        for (int i = at - 1; i >= 0; i--) {
            Item item = order.get(i);
            if (item.kind == Kind.LABEL) break;
            if (item.isTab()) return new Drop(pinned, item.tab);
            if (item.kind == Kind.GROUP || item.kind == Kind.PINNED_GROUP) {
                return new Drop(pinned, item.tab + item.count - 1);
            }
        }
        return new Drop(pinned, -1);
    }

    /**
     * The items for {@code tabs} but {@code tabs[hidden]}, indices still into {@code tabs}: a new
     * tab's own home doesn't list that tab. With nothing else, the empty space's page. Every item
     * when {@code hidden} is out of range.
     */
    public static List<Item> itemsWithout(List<TabInfo> tabs, int hidden) {
        return itemsWithout(tabs, hidden, Look.DEFAULT);
    }

    /** {@link #itemsWithout(List, int)}, each section shown as {@code look} says. */
    public static List<Item> itemsWithout(List<TabInfo> tabs, int hidden, Look look) {
        if (hidden < 0 || hidden >= tabs.size()) return items(tabs, look);
        List<TabInfo> rest = new ArrayList<>(tabs);
        rest.remove(hidden);
        List<Item> out = new ArrayList<>();
        for (Item item : items(rest, look)) {
            int tab = item.tab < hidden ? item.tab : item.tab + 1;
            out.add(
                    new Item(
                            item.kind,
                            tab,
                            item.pinnedLabel,
                            item.indented,
                            item.count,
                            item.collapsed,
                            item.asCard));
        }
        return out;
    }

    /** The items of a page for {@code tabs}, pinned first, as the tab model orders them. */
    public static List<Item> items(List<TabInfo> tabs) {
        return items(tabs, Look.DEFAULT);
    }

    /**
     * {@link #items(List)}, each section shown as {@code look} says. Both sections' headings show
     * even when a section is empty, so a tab can be dragged into either; a space with no tabs at
     * all has its "+ New tab" under them.
     */
    public static List<Item> items(List<TabInfo> tabs, Look look) {
        List<Item> items = new ArrayList<>();
        int firstToday = 0;
        while (firstToday < tabs.size() && tabs.get(firstToday).pinned) firstToday++;
        items.add(new Item(Kind.LABEL, -1, true, false, 0, false));
        if (firstToday > 0) addPinned(tabs.subList(0, firstToday), items, look.pinnedCards);
        items.add(new Item(Kind.LABEL, -1, false, false, 0, false));
        addToday(tabs, firstToday, items, look.tabCards);
        if (tabs.isEmpty()) items.add(new Item(Kind.NEW_TAB, -1, false, false, 0, false));
        return items;
    }

    /**
     * The incognito page's items: its tabs under one heading, none pinned; with none, only the
     * empty page, which has its own heading.
     */
    public static List<Item> incognitoItems(List<TabInfo> tabs, Look look) {
        List<Item> items = new ArrayList<>();
        if (tabs.isEmpty()) {
            items.add(new Item(Kind.NEW_TAB, -1, false, false, 0, false));
            return items;
        }
        items.add(new Item(Kind.LABEL, -1, false, false, 0, false));
        addToday(tabs, 0, items, look.tabCards);
        return items;
    }

    /** {@link #revealOffset}'s answer for an item in view: scroll nothing. */
    static final int IN_VIEW = -1;

    /**
     * Where home, opened over a page, scrolls the item of that page's tab: how far below the top of
     * the list's room ({@code room} high: what shows clear of ＋), or {@link #IN_VIEW}. {@code top}
     * (from the room's top) and {@code height} are the item's, margins included; {@code height} is
     * 0 while it isn't laid out. A quarter down, so tabs above it show too, or less where it would
     * end under ＋.
     */
    static int revealOffset(int room, int top, int height) {
        if (height <= 0) return room / 4;
        if (top >= 0 && top + height <= room) return IN_VIEW;
        return Math.max(0, Math.min(room / 4, room - height));
    }

    /**
     * Where the shown tab of {@code tabs} is among {@code items}, for home to open on: its own
     * item, or the header of the collapsed group it is in. -1 when it isn't listed.
     */
    public static int itemOfShownTab(List<Item> items, List<TabInfo> tabs) {
        int header = -1;
        for (int i = 0; i < items.size(); i++) {
            Item item = items.get(i);
            if (item.isTab()) {
                if (tabs.get(item.tab).active) return i;
            } else if (item.kind == Kind.GROUP || item.kind == Kind.PINNED_GROUP) {
                for (int t = item.tab; t < item.tab + item.count && t < tabs.size(); t++) {
                    if (tabs.get(t).active) header = i;
                }
            }
        }
        return header;
    }

    private static Item divider() {
        return new Item(Kind.DIVIDER, -1, false, false, 0, false);
    }

    private static void addPinned(List<TabInfo> pinned, List<Item> items, boolean cards) {
        String[] saved = new String[pinned.size()];
        boolean[] active = new boolean[pinned.size()];
        for (int i = 0; i < pinned.size(); i++) {
            saved[i] = pinned.get(i).groupId;
            active[i] = pinned.get(i).active;
        }
        // Rows need whole groups: a split group (a saved list from before) is one group per run.
        String[] itemGroups = PinnedGroups.normalize(saved);
        List<String> groupIds = new ArrayList<>();
        List<Boolean> collapsed = new ArrayList<>();
        for (int i = 0; i < pinned.size(); i++) {
            if (!itemGroups[i].isEmpty() && !groupIds.contains(itemGroups[i])) {
                groupIds.add(itemGroups[i]);
                collapsed.add(pinned.get(i).groupCollapsed);
            }
        }
        boolean[] collapsedArray = new boolean[collapsed.size()];
        for (int i = 0; i < collapsedArray.length; i++) collapsedArray[i] = collapsed.get(i);
        List<PinnedGroups.Row> rows =
                PinnedGroups.rows(
                        itemGroups, active, groupIds.toArray(new String[0]), collapsedArray);
        boolean any = false;
        boolean inGroup = false;
        for (int r = 0; r < rows.size(); r++) {
            PinnedGroups.Row row = rows.get(r);
            if (row.isHeader()) {
                if (any) items.add(divider());
                any = true;
                inGroup = true;
                String id = groupIds.get(row.header);
                // The header comes right before its group's first tab.
                int first = r + 1 < rows.size() ? rows.get(r + 1).item : 0;
                items.add(
                        new Item(
                                Kind.PINNED_GROUP,
                                first,
                                false,
                                false,
                                count(itemGroups, id),
                                collapsedArray[row.header]));
            } else if (row.shown) {
                if (inGroup && !row.indented) {
                    items.add(divider());
                    inGroup = false;
                }
                any = true;
                items.add(
                        new Item(Kind.PINNED_TAB, row.item, false, row.indented, 0, false, cards));
            }
        }
    }

    private static void addToday(List<TabInfo> tabs, int start, List<Item> items, boolean cards) {
        int i = start;
        boolean afterGroup = false;
        while (i < tabs.size()) {
            TabInfo tab = tabs.get(i);
            if (!tab.inGroup()) {
                if (afterGroup) items.add(divider());
                afterGroup = false;
                items.add(new Item(Kind.CARD, i, false, false, 0, false, cards));
                i++;
                continue;
            }
            if (i > start) items.add(divider());
            afterGroup = true;
            int end = i;
            while (end < tabs.size() && tabs.get(end).groupId.equals(tab.groupId)) end++;
            items.add(new Item(Kind.GROUP, i, false, false, end - i, tab.groupCollapsed));
            if (!tab.groupCollapsed) {
                for (int j = i; j < end; j++) {
                    items.add(new Item(Kind.CARD, j, false, true, 0, false, cards));
                }
            }
            i = end;
        }
    }

    private static int count(String[] groups, String id) {
        int n = 0;
        for (String group : groups) {
            if (group.equals(id)) n++;
        }
        return n;
    }
}
