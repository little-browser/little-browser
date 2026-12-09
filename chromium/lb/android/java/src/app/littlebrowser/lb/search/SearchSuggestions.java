// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.search;

import org.chromium.build.annotations.NullMarked;
import org.chromium.chrome.browser.preferences.Pref;
import org.chromium.components.prefs.PrefService;

/**
 * Search suggestions' switch on the Search engine page (android/patches/settings-no-google.patch):
 * the search engine's suggestions as you type, off by default (docs/design.md §5). Chromium has the
 * switch only on its Google services page, which Settings doesn't show.
 */
@NullMarked
public final class SearchSuggestions {
    private SearchSuggestions() {}

    /** Whether the search engine suggests as you type. */
    public static boolean isOn(PrefService prefs) {
        return prefs.getBoolean(Pref.SEARCH_SUGGEST_ENABLED);
    }

    /** Whether the switch can be turned: not while a policy sets it. */
    public static boolean canTurn(PrefService prefs) {
        return !prefs.isManagedPreference(Pref.SEARCH_SUGGEST_ENABLED);
    }

    /** Turns suggestions {@code on} or off, unless a policy sets them. */
    public static void turn(PrefService prefs, boolean on) {
        if (canTurn(prefs)) prefs.setBoolean(Pref.SEARCH_SUGGEST_ENABLED, on);
    }
}
