// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.search;

import android.app.Activity;
import android.content.Context;

import org.chromium.base.ContextUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import java.util.Collections;
import java.util.Set;
import java.util.WeakHashMap;

/**
 * A search for a new tab (docs/ux.md §10: the address's ＋ and home's ＋): the tab is made only
 * once the search picks something, so Cancel leaves none behind. The phone shell starts one per
 * window and ends it when the address loses focus; Chromium's omnibox opens what it loads in a new
 * tab while one is on (android/patches/new-tab-search.patch). Kept here, in the small target the
 * omnibox can depend on, so the omnibox needn't depend on the shell.
 */
@NullMarked
public final class NewTabSearch {
    private static final Set<Activity> sOn = Collections.newSetFromMap(new WeakHashMap<>());

    /** Windows made again while typing in a search for a new tab, before the typing is back. */
    private static final Set<Activity> sResuming = Collections.newSetFromMap(new WeakHashMap<>());

    private NewTabSearch() {}

    /** Starts a search for a new tab in {@code activity}'s window. */
    public static void start(Activity activity) {
        sOn.add(activity);
    }

    /** Ends {@code activity}'s search for a new tab, if one is on (picked or cancelled). */
    public static void end(Activity activity) {
        sOn.remove(activity);
    }

    /**
     * {@code activity} is its window made again (a theme change), and what was typed in a search
     * for a new tab is about to be put back: the search goes on with it.
     */
    public static void resume(Activity activity) {
        sResuming.add(activity);
    }

    /** Whether the typing beginning in {@code activity} is a search made to {@link #resume}. */
    public static boolean takeResumed(Activity activity) {
        return sResuming.remove(activity);
    }

    /** Whether the search in {@code context}'s window is for a new tab. */
    public static boolean isOn(@Nullable Context context) {
        Activity activity = context == null ? null : ContextUtils.activityFromContext(context);
        return activity != null && sOn.contains(activity);
    }

    /**
     * Whether what the search in {@code context}'s window loads opens in a new tab; a load ends the
     * search, as only one thing is picked.
     */
    public static boolean takeForLoad(@Nullable Context context) {
        Activity activity = context == null ? null : ContextUtils.activityFromContext(context);
        return activity != null && sOn.remove(activity);
    }

    /**
     * Whether {@code searched}, what Chromium keeps of the typing in the tab the search was over,
     * is left behind once the pick loads: another tab is shown, with {@code shown} of its own.
     * While the same tab is shown, Chromium ends its typing itself.
     */
    public static boolean leftBehind(Object searched, @Nullable Object shown) {
        return searched != shown;
    }
}
