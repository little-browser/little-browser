// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.spaces;

import org.chromium.build.annotations.NullMarked;
import org.chromium.content_public.browser.WebContents;
import org.jni_zero.JNINamespace;
import org.jni_zero.JniType;
import org.jni_zero.NativeMethods;

import app.littlebrowser.lb.spaces.SpaceStore.SavedTab;

import java.util.ArrayList;
import java.util.List;

/**
 * Auto-archive (docs/ux.md, Not built yet): the setting and the archive in Local State
 * (lb.auto_archive, lb.archive), through the same C++ as the desktop's
 * (chromium/lb/browser/spaces/archive_store.h), whose rules are lb-core's (archive.rs). The
 * native side is chromium/lb/android/spaces/archive_store_android.cc.
 */
@NullMarked
@JNINamespace("lb")
public final class ArchiveStore {
    private ArchiveStore() {}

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

        /** The saved tab it comes back as: a today tab, in its group if it had one, its id kept. */
        public SavedTab restored() {
            SavedTab tab = new SavedTab(url, title, false);
            tab.groupId = groupId;
            tab.groupTitle = groupTitle;
            tab.groupColor = groupColor;
            tab.name = name;
            tab.syncId = id;
            return tab;
        }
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

    /** The archive, newest first, with each entry's row. */
    public static List<Entry> read() {
        Natives n = ArchiveStoreJni.get();
        String[] ids = n.ids();
        String[] urls = n.urls();
        String[] titles = n.titles();
        String[] names = n.names();
        String[] displayTitles = n.displayTitles();
        String[] spaces = n.spaces();
        String[] groupIds = n.groupIds();
        String[] groupTitles = n.groupTitles();
        int[] groupColors = n.groupColors();
        long[] archived = n.archivedMs();
        int[] rows = n.rows();
        int[] daysAgo = n.daysAgo();
        List<Entry> entries = new ArrayList<>(ids.length);
        for (int i = 0; i < ids.length; i++) {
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

    /** Adds {@code tabs} of space {@code spaceId} to the top of the archive. */
    public static void add(String spaceId, List<SavedTab> tabs) {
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
                .add(spaceId, urls, titles, names, groupIds, groupTitles, groupColors, syncIds);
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

    /** Whether the page in {@code contents} is playing sound now: its tab is in use. */
    public static boolean isAudible(WebContents contents) {
        return ArchiveStoreJni.get().isAudible(contents);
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

        @JniType("std::vector<std::string>")
        String[] ids();

        @JniType("std::vector<std::string>")
        String[] urls();

        @JniType("std::vector<std::string>")
        String[] titles();

        @JniType("std::vector<std::string>")
        String[] names();

        @JniType("std::vector<std::string>")
        String[] displayTitles();

        @JniType("std::vector<std::string>")
        String[] spaces();

        @JniType("std::vector<std::string>")
        String[] groupIds();

        @JniType("std::vector<std::string>")
        String[] groupTitles();

        int[] groupColors();

        long[] archivedMs();

        int[] rows();

        int[] daysAgo();

        boolean[] toArchive(
                @JniType("std::vector<std::string>") String[] groups,
                long[] lastUsedMs,
                boolean[] inUse);

        boolean[] toArchiveNow(@JniType("std::vector<std::string>") String[] groups, boolean[] inUse);

        void add(
                @JniType("std::string") String spaceId,
                @JniType("std::vector<std::string>") String[] urls,
                @JniType("std::vector<std::string>") String[] titles,
                @JniType("std::vector<std::string>") String[] names,
                @JniType("std::vector<std::string>") String[] groupIds,
                @JniType("std::vector<std::string>") String[] groupTitles,
                int[] groupColors,
                @JniType("std::vector<std::string>") String[] syncIds);

        void remove(@JniType("std::vector<std::string>") String[] ids);

        void clear();

        int archiveSavedTabs(@JniType("std::string") String spaceId);

        boolean isAudible(WebContents contents);
    }
}
