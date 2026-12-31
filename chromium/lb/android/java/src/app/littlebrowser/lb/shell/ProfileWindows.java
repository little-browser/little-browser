// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.Context;
import android.content.SharedPreferences;

import org.chromium.base.Log;
import org.chromium.base.StrictModeContext;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.tabpersistence.TabMetadataFileManager;
import org.chromium.chrome.browser.tabpersistence.TabStateDirectory;

import java.io.File;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Each profile's browser window, as Android and Chromium see it (docs/android-ui.md,
 * Multi-profile): which Chromium window a profile last had, so a window Android closed opens
 * again with its tabs, and which window Recents lists, so the browser is one entry there.
 */
@NullMarked
public final class ProfileWindows {
    /** Chromium's "no window" id (TabWindowManager.INVALID_WINDOW_ID). */
    public static final int NONE = -1;

    /** The window each profile had last, by the profile's directory. */
    static final String KEY_PREFIX = "lb.profile_window.";

    /** The profile each window is of, by Chromium's window id. */
    static final String OWNER_PREFIX = "lb.window_profile.";

    /** In place of a window's profile: that was deleted, and the window and its tabs go too. */
    static final String DELETED = "";

    /** How long a window asked for may take to come up, before it is taken as never coming. */
    static final long OPENING_MS = 10_000;

    private static final String TAG = "LbProfileWindows";

    private ProfileWindows() {}

    /**
     * Records that Chromium's window {@code windowId}, which starts, is profile {@code dir}'s. An
     * id Chromium hands out again is this profile's now: another that had it forgets it.
     */
    static void starts(SharedPreferences prefs, String dir, int windowId) {
        if (windowId < 0) return;
        SharedPreferences.Editor editor = prefs.edit();
        for (Map.Entry<String, ?> entry : prefs.getAll().entrySet()) {
            String key = entry.getKey();
            if (key.startsWith(KEY_PREFIX)
                    && !key.equals(KEY_PREFIX + dir)
                    && Integer.valueOf(windowId).equals(entry.getValue())) {
                editor.remove(key);
            }
        }
        editor.putString(OWNER_PREFIX + windowId, dir).apply();
    }

    /** {@link #starts}, and it is the window that profile had last, to open again. */
    static void remember(SharedPreferences prefs, String dir, int windowId) {
        if (windowId < 0) return;
        starts(prefs, dir, windowId);
        prefs.edit().putInt(KEY_PREFIX + dir, windowId).apply();
    }

    /**
     * The Chromium window profile {@code dir} last had, to open again; {@link #NONE} if it never
     * had one, or if {@code takenByOthers} (the open windows of other profiles) holds it now.
     */
    static int windowOf(SharedPreferences prefs, String dir, Set<Integer> takenByOthers) {
        int id = prefs.getInt(KEY_PREFIX + dir, NONE);
        return id < 0 || takenByOthers.contains(id) ? NONE : id;
    }

    /**
     * The profile Chromium's window {@code windowId} is of, {@link #DELETED} if that is deleted,
     * or null if none is known.
     */
    static @Nullable String profileOf(SharedPreferences prefs, int windowId) {
        if (windowId < 0) return null;
        String owner = prefs.getString(OWNER_PREFIX + windowId, null);
        if (owner != null) return owner;
        // A window not opened since the app was updated has no record of its own.
        for (Map.Entry<String, ?> entry : prefs.getAll().entrySet()) {
            if (entry.getKey().startsWith(KEY_PREFIX)
                    && Integer.valueOf(windowId).equals(entry.getValue())) {
                return entry.getKey().substring(KEY_PREFIX.length());
            }
        }
        return null;
    }

    /** Profile {@code dir} is deleted: its windows are to go ({@link #deletedWindows}). */
    static void profileDeleted(SharedPreferences prefs, String dir) {
        SharedPreferences.Editor editor = prefs.edit();
        for (Map.Entry<String, ?> entry : prefs.getAll().entrySet()) {
            if (entry.getKey().startsWith(OWNER_PREFIX) && dir.equals(entry.getValue())) {
                editor.putString(entry.getKey(), DELETED);
            }
        }
        int last = prefs.getInt(KEY_PREFIX + dir, NONE);
        if (last >= 0) editor.putString(OWNER_PREFIX + last, DELETED);
        editor.remove(KEY_PREFIX + dir).apply();
    }

    /** The windows of deleted profiles, which Chromium still has with their tabs. */
    static List<Integer> deletedWindows(SharedPreferences prefs) {
        List<Integer> windows = new ArrayList<>();
        for (Map.Entry<String, ?> entry : prefs.getAll().entrySet()) {
            if (entry.getKey().startsWith(OWNER_PREFIX) && DELETED.equals(entry.getValue())) {
                windows.add(Integer.valueOf(entry.getKey().substring(OWNER_PREFIX.length())));
            }
        }
        return windows;
    }

    /**
     * Deletes the list of tabs that Chromium restores in a window that starts as window {@code
     * windowId}. Chromium deletes that of a window it forgets itself, but of several forgotten at
     * once only the last one's, and none if the app ends first. The tabs' own files go when it next
     * cleans up those no list has.
     */
    static void forgetTabs(int windowId) {
        if (windowId < 0) return;
        try (StrictModeContext ignored = StrictModeContext.allowDiskWrites()) {
            File list = tabList(windowId);
            if (list.exists() && !list.delete()) Log.e(TAG, "A window's tabs can't be deleted.");
        }
    }

    static File tabList(int windowId) {
        return new File(
                TabStateDirectory.getOrCreateTabbedModeStateDirectory(),
                TabMetadataFileManager.getMetadataFileName(Integer.toString(windowId)));
    }

    /** Chromium has no window {@code windowId} any more. */
    static void gone(SharedPreferences prefs, int windowId) {
        prefs.edit().remove(OWNER_PREFIX + windowId).apply();
    }

    /**
     * Whether a profile's window, asked for at {@code asked} (null: it wasn't), is still on its way
     * at {@code now}: a second one isn't opened meanwhile (a double tap on the profile's space).
     */
    static boolean stillOpening(@Nullable Long asked, long now) {
        return asked != null && now - asked < OPENING_MS;
    }

    /**
     * Lists {@code front}'s task in Recents and hides {@code others}' (the other profiles'
     * windows), so the browser is one entry there, the window last in front.
     */
    static void listOnlyInRecents(Activity front, List<Activity> others) {
        ActivityManager manager =
                (ActivityManager) front.getSystemService(Context.ACTIVITY_SERVICE);
        if (manager == null) return;
        Set<Integer> hidden = new HashSet<>();
        for (Activity other : others) {
            if (other != front) hidden.add(other.getTaskId());
        }
        hidden.remove(front.getTaskId());
        for (ActivityManager.AppTask task : manager.getAppTasks()) {
            try {
                int id = task.getTaskInfo().taskId;
                if (id == front.getTaskId()) {
                    task.setExcludeFromRecents(false);
                } else if (hidden.contains(id)) {
                    task.setExcludeFromRecents(true);
                }
            } catch (IllegalArgumentException e) {
                // The task went away meanwhile.
            }
        }
    }
}
