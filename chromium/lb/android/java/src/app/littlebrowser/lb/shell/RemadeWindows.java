// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.profiles.Profiles;

import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;

/**
 * What each browser window that is being made again had (docs/android-ui.md, Multi-profile). When
 * light or dark mode, the text size or the display size changes, Chromium makes the open windows
 * again, those behind another too, and gives each its own tabs back, alive. The old window leaves
 * its space and what the shell keeps of its tabs here, and the new one, which is in the same task,
 * takes them as soon as its tabs are back. The windows come back one after the other, so the first
 * may find the others still to come.
 */
@NullMarked
final class RemadeWindows {
    /** What a window had. */
    static final class Kept {
        final String mProfile;
        String mSpaceId;
        /** By Chromium's tab id: every tab of the window, with what the shell keeps of it. */
        final Map<Integer, LbPhoneShell.TabExtra> mTabs;

        Kept(String profile, String spaceId, Map<Integer, LbPhoneShell.TabExtra> tabs) {
            mProfile = profile;
            mSpaceId = spaceId;
            mTabs = tabs;
        }

        boolean has(int tabId) {
            return mTabs.containsKey(tabId);
        }
    }

    private static final Map<Integer, Kept> sKept = new HashMap<>();

    private RemadeWindows() {}

    /** Keeps what {@code old}, which is being made again, had. */
    static void keep(Activity old, Kept kept) {
        sKept.put(old.getTaskId(), kept);
    }

    /** What {@code window}, of {@code profile}, had before it was made again; null if it wasn't. */
    static @Nullable Kept of(Activity window, String profile) {
        Kept kept = sKept.get(window.getTaskId());
        return kept != null && kept.mProfile.equals(profile) ? kept : null;
    }

    /** {@link #of}, for good: the window has its tabs back. */
    static @Nullable Kept take(Activity window, String profile) {
        Kept kept = of(window, profile);
        sKept.remove(window.getTaskId());
        return kept;
    }

    /** The spaces of the windows still to come back, but {@code window}'s own. */
    static Set<String> spacesComing(Activity window) {
        Set<String> spaces = new HashSet<>();
        for (Map.Entry<Integer, Kept> entry : sKept.entrySet()) {
            int task = entry.getKey();
            if (task != window.getTaskId() && isOpen(task)) spaces.add(entry.getValue().mSpaceId);
        }
        return spaces;
    }

    /** Space {@code id} took the id {@code newId} (it met another device's space). */
    static void followSpace(String id, String newId) {
        for (Kept kept : sKept.values()) {
            if (kept.mSpaceId.equals(id)) kept.mSpaceId = newId;
        }
    }

    /** Whether Chromium's tab {@code tabId} slept as its window was left to be made again. */
    static boolean sleeps(int tabId) {
        for (Kept kept : sKept.values()) {
            LbPhoneShell.TabExtra tab = kept.mTabs.get(tabId);
            if (tab != null) return tab.asleep;
        }
        return false;
    }

    /** A window that was closed before it came back isn't waited for. */
    private static boolean isOpen(int task) {
        for (Activity window : Profiles.openWindows().keySet()) {
            if (window.getTaskId() == task) return true;
        }
        return false;
    }

    static void clearForTesting() {
        sKept.clear();
    }
}
