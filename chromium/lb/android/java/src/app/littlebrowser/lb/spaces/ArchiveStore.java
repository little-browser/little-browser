// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.spaces;

import org.chromium.base.ObserverList;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.content_public.browser.WebContents;
import org.jni_zero.CalledByNative;
import org.jni_zero.JNINamespace;
import org.jni_zero.JniType;
import org.jni_zero.NativeMethods;

import app.littlebrowser.lb.spaces.SpaceStore.SavedTab;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * Auto-archive (docs/ux.md §6): the setting and the archive in Local State
 * (lb.auto_archive, lb.archive), through the same C++ as the desktop's
 * (chromium/lb/browser/spaces/archive_store.h), whose rules are lb-core's (archive.rs). The
 * native side is chromium/lb/android/spaces/archive_store_android.cc.
 */
@NullMarked
@JNINamespace("lb")
public final class ArchiveStore {
    private ArchiveStore() {}

    private static final ObserverList<Runnable> sObservers = new ObserverList<>();

    /** The setting's values, in Settings' order: how long an unused today tab stays. */
    public static final int DAY = 0;

    public static final int WEEK = 1;
    public static final int MONTH = 2;
    public static final int NEVER = 3;

    /** A tab in the archive, and the row of the Archived tabs list it is in. */
    public static final class Entry {
        /** The tab's sync id: the archive's key for it. */
        public String id = "";

        public String url = "";
        public String title = "";

        /** The user's name for the tab; empty for none. */
        public String name = "";

        /** The title it is listed with: its name, else the page's title, else its link. */
        public String displayTitle = "";

        public String space = "";

        /** The group it was archived with; empty for none. */
        public String groupId = "";

        public String groupTitle = "";
        public int groupColor;
        public long archivedMs;

        /** Its row in the list: a tab, or a group's tabs archived together. */
        public int row;

        /** How many days before today (local time) it was archived. */
        public int daysAgo;

        public boolean inGroup() {
            return !groupId.isEmpty();
        }

    }

    /**
     * The saved tabs {@code entries} come back as (lb::RestoredTabsOf, as on the desktop): today
     * tabs, each with a new sync id, and the tabs of a group in one group again, under a new id.
     * The tab's record was deleted when it was archived, and a deleted record never comes back,
     * so its old id would make it vanish at the next sync.
     */
    public static List<SavedTab> restoredTabs(List<Entry> entries) {
        String[] groups = new String[entries.size()];
        for (int i = 0; i < groups.length; i++) groups[i] = entries.get(i).groupId;
        String[] ids = ArchiveStoreJni.get().restoredIds(groups);
        List<SavedTab> tabs = new ArrayList<>();
        for (int i = 0; i < entries.size() && 2 * i + 1 < ids.length; i++) {
            Entry entry = entries.get(i);
            SavedTab tab = new SavedTab(entry.url, entry.title, false);
            tab.syncId = ids[2 * i];
            tab.groupId = ids[2 * i + 1];
            tab.groupTitle = entry.groupTitle;
            tab.groupColor = entry.groupColor;
            tab.name = entry.name;
            tabs.add(tab);
        }
        return tabs;
    }

    /** The ids of the entries in row {@code row} of {@code archive}: what restoring it restores. */
    public static String[] rowIds(List<Entry> archive, int row) {
        List<String> ids = new ArrayList<>();
        for (Entry entry : archive) {
            if (entry.row == row) ids.add(entry.id);
        }
        return ids.toArray(new String[0]);
    }

    public static int setting() {
        return ArchiveStoreJni.get().setting();
    }

    public static void setSetting(int value) {
        ArchiveStoreJni.get().setSetting(value);
    }

    /**
     * Whether to ask "Tidy up unused tabs?" now: once per browser, by lb-core's setting_question
     * rule, so the first window after the update that brought auto-archive asks it too.
     */
    public static boolean shouldAsk() {
        return ArchiveStoreJni.get().shouldAsk();
    }

    public static void markAsked() {
        ArchiveStoreJni.get().markAsked();
    }

    /**
     * The archive, newest first, with each entry's row. Every part is read as of one moment, so
     * an entry that expires meanwhile is in all of them or none.
     */
    public static List<Entry> read() {
        return read(System.currentTimeMillis());
    }

    /**
     * The archive a window of profile {@code profile} (a directory name) lists, as {@link #read}:
     * its own profile's tabs, also those of its deleted spaces, which restore into the shown
     * space, and those whose profile nothing tells (lb::ArchiveOfProfile, as on the desktop).
     * Another profile's are its own.
     */
    public static List<Entry> readForProfile(String profile) {
        long now = System.currentTimeMillis();
        Set<String> listed =
                new HashSet<>(Arrays.asList(ArchiveStoreJni.get().idsOfProfile(now, profile)));
        List<Entry> entries = read(now);
        entries.removeIf(entry -> !listed.contains(entry.id));
        return entries;
    }

    private static List<Entry> read(long now) {
        Natives n = ArchiveStoreJni.get();
        String[] ids = n.ids(now);
        String[] urls = n.urls(now);
        String[] titles = n.titles(now);
        String[] names = n.names(now);
        String[] displayTitles = n.displayTitles(now);
        String[] spaces = n.spaces(now);
        String[] groupIds = n.groupIds(now);
        String[] groupTitles = n.groupTitles(now);
        int[] groupColors = n.groupColors(now);
        long[] archived = n.archivedMs(now);
        int[] rows = n.rows(now);
        int[] daysAgo = n.daysAgo(now);
        int count =
                shortest(
                        ids.length,
                        urls.length,
                        titles.length,
                        names.length,
                        displayTitles.length,
                        spaces.length,
                        groupIds.length,
                        groupTitles.length,
                        groupColors.length,
                        archived.length,
                        rows.length,
                        daysAgo.length);
        List<Entry> entries = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            Entry entry = new Entry();
            entry.id = ids[i];
            entry.url = urls[i];
            entry.title = titles[i];
            entry.name = names[i];
            entry.displayTitle = displayTitles[i];
            entry.space = spaces[i];
            entry.groupId = groupIds[i];
            entry.groupTitle = groupTitles[i];
            entry.groupColor = groupColors[i];
            entry.archivedMs = archived[i];
            entry.row = rows[i];
            entry.daysAgo = daysAgo[i];
            entries.add(entry);
        }
        return entries;
    }

    private static int shortest(int... lengths) {
        int shortest = Integer.MAX_VALUE;
        for (int length : lengths) shortest = Math.min(shortest, length);
        return shortest;
    }

    /**
     * Which of a space's today tabs go now, by the setting: their groups (empty for none), last
     * uses (0 if not known) and whether each is in use (shown, or playing audio).
     */
    public static boolean[] toArchive(String[] groups, long[] lastUsedMs, boolean[] inUse) {
        return ArchiveStoreJni.get().toArchive(groups, lastUsedMs, inUse);
    }

    /** Archive Now: every today tab not in use goes, a group only whole. */
    public static boolean[] toArchiveNow(String[] groups, boolean[] inUse) {
        return ArchiveStoreJni.get().toArchiveNow(groups, inUse);
    }

    /**
     * Adds {@code tabs} of space {@code spaceId} to the top of the archive, for a window of profile
     * {@code profile} (a directory name): whose they are if the space is gone.
     */
    public static void add(String spaceId, String profile, List<SavedTab> tabs) {
        int n = tabs.size();
        String[] urls = new String[n];
        String[] titles = new String[n];
        String[] names = new String[n];
        String[] groupIds = new String[n];
        String[] groupTitles = new String[n];
        int[] groupColors = new int[n];
        String[] syncIds = new String[n];
        for (int i = 0; i < n; i++) {
            SavedTab tab = tabs.get(i);
            urls[i] = tab.url;
            titles[i] = tab.title;
            names[i] = tab.name;
            groupIds[i] = tab.groupId;
            groupTitles[i] = tab.groupTitle;
            groupColors[i] = tab.groupColor;
            syncIds[i] = tab.syncId;
        }
        ArchiveStoreJni.get()
                .add(
                        spaceId,
                        profile,
                        urls,
                        titles,
                        names,
                        groupIds,
                        groupTitles,
                        groupColors,
                        syncIds);
    }

    /** Removes the tabs with {@code ids} (restored, or removed from the list). */
    public static void remove(String[] ids) {
        ArchiveStoreJni.get().remove(ids);
    }

    public static void clear() {
        ArchiveStoreJni.get().clear();
    }

    /**
     * Archives what is due of the saved tabs of space {@code spaceId}, which no window shows;
     * returns how many went.
     */
    public static int archiveSavedTabs(String spaceId) {
        return ArchiveStoreJni.get().archiveSavedTabs(spaceId);
    }

    /** Archive Now for space {@code spaceId}, which no window shows; returns how many went. */
    public static int archiveSavedTabsNow(String spaceId) {
        return ArchiveStoreJni.get().archiveSavedTabsNow(spaceId);
    }

    /**
     * Whether auto-archive leaves a today tab alone, by the shared rule (lb::TodayTabInUse, as on
     * the desktop): {@code shown}, or its page in {@code contents} (null while it has none) plays
     * sound or may ask "Leave site?" before it goes.
     */
    public static boolean todayTabInUse(@Nullable WebContents contents, boolean shown) {
        return ArchiveStoreJni.get().todayTabInUse(contents, shown);
    }

    /**
     * Calls {@code changed} whenever the archive changes: an archive pass, a restore, a removal,
     * or sync bringing another device's.
     */
    public static void addObserver(Runnable changed) {
        ArchiveStoreJni.get().observe();
        sObservers.addObserver(changed);
    }

    public static void removeObserver(Runnable changed) {
        sObservers.removeObserver(changed);
    }

    /** The archive changed (Local State's lb.archive); public for the shell's tests. */
    @CalledByNative
    public static void onChanged() {
        for (Runnable changed : sObservers) changed.run();
    }

    /** Replaces the native side, for tests in other packages (the shell's). */
    public static void setNativesForTesting(Natives natives) {
        ArchiveStoreJni.setInstanceForTesting(natives);
    }

    @NativeMethods
    public interface Natives {
        int setting();

        void setSetting(int value);

        boolean shouldAsk();

        void markAsked();

        /** Starts telling {@link #onChanged} of changes; once is enough, more do nothing. */
        void observe();

        @JniType("std::vector<std::string>")
        String[] ids(long nowMs);

        @JniType("std::vector<std::string>")
        String[] urls(long nowMs);

        @JniType("std::vector<std::string>")
        String[] titles(long nowMs);

        @JniType("std::vector<std::string>")
        String[] names(long nowMs);

        @JniType("std::vector<std::string>")
        String[] displayTitles(long nowMs);

        @JniType("std::vector<std::string>")
        String[] spaces(long nowMs);

        @JniType("std::vector<std::string>")
        String[] groupIds(long nowMs);

        @JniType("std::vector<std::string>")
        String[] groupTitles(long nowMs);

        int[] groupColors(long nowMs);

        long[] archivedMs(long nowMs);

        int[] rows(long nowMs);

        int[] daysAgo(long nowMs);

        /** The ids of the archived tabs a window of {@code profile} lists (ArchiveOfProfile). */
        @JniType("std::vector<std::string>")
        String[] idsOfProfile(long nowMs, @JniType("std::string") String profile);

        boolean[] toArchive(
                @JniType("std::vector<std::string>") String[] groups,
                long[] lastUsedMs,
                boolean[] inUse);

        boolean[] toArchiveNow(@JniType("std::vector<std::string>") String[] groups, boolean[] inUse);

        void add(
                @JniType("std::string") String spaceId,
                @JniType("std::string") String profile,
                @JniType("std::vector<std::string>") String[] urls,
                @JniType("std::vector<std::string>") String[] titles,
                @JniType("std::vector<std::string>") String[] names,
                @JniType("std::vector<std::string>") String[] groupIds,
                @JniType("std::vector<std::string>") String[] groupTitles,
                int[] groupColors,
                @JniType("std::vector<std::string>") String[] syncIds);

        /** For each of {@code groupIds}, in order: a new sync id, then a new group id or "". */
        @JniType("std::vector<std::string>")
        String[] restoredIds(@JniType("std::vector<std::string>") String[] groupIds);

        void remove(@JniType("std::vector<std::string>") String[] ids);

        void clear();

        int archiveSavedTabs(@JniType("std::string") String spaceId);

        int archiveSavedTabsNow(@JniType("std::string") String spaceId);

        boolean todayTabInUse(@Nullable WebContents contents, boolean shown);
    }
}
