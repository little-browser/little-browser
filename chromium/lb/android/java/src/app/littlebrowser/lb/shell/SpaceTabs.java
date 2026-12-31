// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import org.chromium.base.Token;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.SavedTab;
import app.littlebrowser.lb.tabs.TabNames;
import app.littlebrowser.lb.tabs.TabRules;

import java.util.ArrayList;
import java.util.List;

/**
 * A space's tabs between the tab model and Local State's lb.space_tabs (the desktop's format):
 * what is saved for the shown space, what a space's saved tabs become when it is shown again, and
 * which saved record a tab Chromium restored after a restart had, for its name and pinned link,
 * which Chromium's own tab state doesn't keep.
 */
@NullMarked
public final class SpaceTabs {
    private SpaceTabs() {}

    /**
     * Whether {@code tab} is saved with its space. A blank page isn't, unless sync knows its tab:
     * that went to a blank page, and is still the tab the other devices have.
     */
    public static boolean isSaved(TabInfo tab) {
        return !tab.syncId.isEmpty() || !SpaceStore.isBlankUrl(tab.url);
    }

    /** What is saved for {@code tabs}, in order. */
    public static List<SavedTab> toSaved(List<TabInfo> tabs) {
        List<SavedTab> saved = new ArrayList<>(tabs.size());
        for (TabInfo tab : tabs) {
            if (!isSaved(tab)) continue;
            SavedTab record = new SavedTab(tab.url, tab.title, tab.pinned);
            record.active = tab.active;
            record.groupId = tab.groupId;
            record.groupTitle = tab.groupTitle;
            record.groupColor = tab.groupColor;
            record.groupCollapsed = tab.groupCollapsed;
            record.name = tab.custom.name;
            record.pinnedUrl = tab.custom.pinnedUrl;
            record.wakesAtLink = tab.custom.wakesAtLink;
            record.pinnedTitle = tab.custom.pinnedTitle;
            record.syncId = tab.syncId;
            record.lastUsedMs = tab.lastUsedMs;
            saved.add(record);
        }
        return saved;
    }

    /** What a space's saved tabs are as tabs to make: all asleep, unloaded until shown. */
    public static List<TabInfo> fromSaved(List<SavedTab> saved) {
        List<TabInfo> tabs = new ArrayList<>(saved.size());
        for (SavedTab record : saved) {
            TabInfo tab = new TabInfo(-1, record.url, record.title, record.pinned);
            tab.active = record.active;
            tab.asleep = true;
            tab.groupId = record.groupId;
            tab.groupTitle = record.groupTitle;
            tab.groupColor = record.groupColor;
            tab.groupCollapsed = record.groupCollapsed;
            tab.custom =
                    new TabNames.Custom(
                            record.name, record.pinnedUrl, record.wakesAtLink, record.pinnedTitle);
            tab.syncId = record.syncId;
            tab.lastUsedMs = record.lastUsedMs;
            tabs.add(tab);
        }
        return tabs;
    }

    /** The index of the tab to show of {@code tabs}: the one saved active, else the first. */
    public static int activeIndex(List<TabInfo> tabs) {
        for (int i = 0; i < tabs.size(); i++) {
            if (tabs.get(i).active) return i;
        }
        return tabs.isEmpty() ? -1 : 0;
    }

    /**
     * Which saved record each restored tab had: for each of {@code restoredUrls} (the tab model's
     * tabs after Chromium restored them, in order), the index into {@code saved}, or -1. A tab the
     * window had as it last saved ({@code syncIds}, "" for the others; {@link
     * SpaceStore#windowTabSyncId}) is the record with its sync id, whatever page either shows; if
     * there is none, one with its address that no other tab is (sync gave it another id
     * meanwhile), or none. Chromium restores the shown space's tabs in the order they were saved
     * in; the other records are matched in that order by address, so a tab closed or added since
     * the last save shifts nothing else.
     */
    public static int[] matchRestored(
            List<SavedTab> saved, List<String> restoredUrls, List<String> syncIds) {
        int[] match = new int[restoredUrls.size()];
        boolean[] taken = new boolean[saved.size()];
        for (int i = 0; i < match.length; i++) {
            match[i] = -1;
            for (int j = 0; j < saved.size() && !syncIds.get(i).isEmpty(); j++) {
                if (!taken[j] && saved.get(j).syncId.equals(syncIds.get(i))) {
                    match[i] = j;
                    taken[j] = true;
                    break;
                }
            }
        }
        int next = 0;
        for (int i = 0; i < restoredUrls.size(); i++) {
            if (!syncIds.get(i).isEmpty()) continue;
            for (int j = next; j < saved.size(); j++) {
                if (!taken[j] && saved.get(j).url.equals(restoredUrls.get(i))) {
                    match[i] = j;
                    taken[j] = true;
                    next = j + 1;
                    break;
                }
            }
        }
        for (int i = 0; i < match.length; i++) {
            for (int j = 0; match[i] < 0 && !syncIds.get(i).isEmpty() && j < saved.size(); j++) {
                if (!taken[j] && saved.get(j).url.equals(restoredUrls.get(i))) {
                    match[i] = j;
                    taken[j] = true;
                }
            }
        }
        return match;
    }

    /**
     * Whether a window opens its space's saved tabs instead of keeping what Chromium restored:
     * the space has saved tabs ({@code savedCount}) and none of the restored tabs is one of them
     * ({@code match}, from {@link #matchRestored}), as in a new window for the space.
     */
    public static boolean opensSavedTabs(int[] match, int savedCount) {
        if (savedCount == 0) return false;
        for (int m : match) {
            if (m >= 0) return false;
        }
        return true;
    }

    /**
     * Whether the tabs Chromium restored are out of date: a window saved the space since ({@code
     * hasWindowTabs}) and none of them was among its tabs then ({@code syncIds}, from {@link
     * SpaceStore#windowTabSyncId}). They are what an older window had, in this space or another
     * one, which has saved them.
     */
    public static boolean areOutOfDate(List<String> syncIds, boolean hasWindowTabs) {
        if (!hasWindowTabs || syncIds.isEmpty()) return false;
        for (String syncId : syncIds) {
            if (!syncId.isEmpty()) return false;
        }
        return true;
    }

    /**
     * Where a space's tab that was at {@code index} with address {@code url} is in {@code tabs}
     * now: at that index if the address is still there, else the first tab with it; -1 if none.
     */
    public static int indexOfTab(List<TabInfo> tabs, int index, String url) {
        if (index >= 0 && index < tabs.size() && tabs.get(index).url.equals(url)) return index;
        for (int i = 0; i < tabs.size(); i++) {
            if (tabs.get(i).url.equals(url)) return i;
        }
        return -1;
    }

    /**
     * Where a space's tab listed as {@code tab} at {@code index} is in {@code tabs} now, to act on
     * it and on no other: the open tab it was, or the one with its sync id. A saved tab without
     * one (a pinned tab sync hasn't met) is the one with its address, pinned as it was, at that
     * index if it is still there, else the first. -1 if it has gone.
     */
    public static int indexOfTab(List<TabInfo> tabs, int index, TabInfo tab) {
        for (int i = 0; tab.id >= 0 && i < tabs.size(); i++) {
            if (tabs.get(i).id == tab.id) return i;
        }
        if (!tab.syncId.isEmpty()) {
            for (int i = 0; i < tabs.size(); i++) {
                if (tabs.get(i).syncId.equals(tab.syncId)) return i;
            }
            return -1;
        }
        // It was open, and is gone: another tab with its address is another tab.
        if (tab.id >= 0) return -1;
        if (index >= 0 && index < tabs.size() && isSamePage(tabs.get(index), tab)) return index;
        for (int i = 0; i < tabs.size(); i++) {
            if (isSamePage(tabs.get(i), tab)) return i;
        }
        return -1;
    }

    private static boolean isSamePage(TabInfo a, TabInfo b) {
        return a.syncId.isEmpty() && a.pinned == b.pinned && a.url.equals(b.url);
    }

    /**
     * Whether a pinned tab listed as awake, {@code was}, has gone to sleep since, as {@code is}:
     * what its ✕ was to do is done, and would now remove it.
     */
    public static boolean sleptSince(TabInfo was, TabInfo is) {
        return was.pinned && !was.asleep && is.asleep;
    }

    /**
     * Where the {@code index}th of the tabs that are saved ({@link #isSaved}) is among all of
     * {@code tabs}; -1 if there are fewer.
     */
    public static int indexAmongAll(List<TabInfo> tabs, int index) {
        int saved = 0;
        for (int i = 0; i < tabs.size(); i++) {
            if (isSaved(tabs.get(i)) && saved++ == index) return i;
        }
        return -1;
    }

    /**
     * A space's saved tabs once the one at {@code index} is closed. If that was the space's shown
     * tab, another is, by the rule for a shown tab that goes to sleep (lb-core's
     * choose_tab_to_show): the one used last, a today tab before a pinned one, which would have to
     * wake, and none out of a collapsed group if there is another.
     */
    public static List<SavedTab> without(List<SavedTab> saved, int index) {
        List<SavedTab> kept = new ArrayList<>(saved);
        SavedTab closed = kept.remove(index);
        if (!closed.active || kept.isEmpty()) return kept;
        List<TabRules.Candidate> others = new ArrayList<>(kept.size());
        for (SavedTab tab : kept) {
            boolean hidden = !tab.groupId.isEmpty() && tab.groupCollapsed;
            others.add(new TabRules.Candidate(tab.pinned, tab.lastUsedMs, hidden));
        }
        kept.get(Math.max(0, TabRules.chooseTabToShow(others))).active = true;
        return kept;
    }

    /** The link a pinned tab is synced by: its pinned link, else its address. */
    public static String pinnedLink(String url, TabNames.Custom custom) {
        return custom.pinnedUrl.isEmpty() ? url : custom.pinnedUrl;
    }

    /** {@link #pinnedLink} of a saved tab. */
    public static String pinnedLink(SavedTab tab) {
        return tab.pinnedUrl.isEmpty() ? tab.url : tab.pinnedUrl;
    }

    /**
     * The tab group id {@code id} names (Chromium's token as 32 hex digits, as {@link
     * Token#toString} and the desktop write it), or null for anything else: a today group keeps
     * its id on every device and across restarts, as sync knows it by it.
     */
    public static @Nullable Token groupToken(String id) {
        if (id.length() != 32) return null;
        try {
            return new Token(
                    Long.parseUnsignedLong(id.substring(0, 16), 16),
                    Long.parseUnsignedLong(id.substring(16), 16));
        } catch (NumberFormatException e) {
            return null;
        }
    }

    /**
     * Which of a window's {@code liveCount} pinned or today tabs close when sync's arrive: those
     * none of them is ({@code match}, for each synced tab the index of the live tab it is or -1,
     * from lb-core's tabs::matching), in order.
     */
    public static List<Integer> closedBySync(int liveCount, int[] match) {
        boolean[] kept = new boolean[liveCount];
        for (int m : match) {
            if (m >= 0 && m < liveCount) kept[m] = true;
        }
        List<Integer> closed = new ArrayList<>();
        for (int i = 0; i < liveCount; i++) {
            if (!kept[i]) closed.add(i);
        }
        return closed;
    }
}
