// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.toolbar;

import android.view.View;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import java.util.Map;
import java.util.WeakHashMap;

/**
 * The phone bar's address hint where the shell gives its own (docs/ux.md §10): "Search or address"
 * on home, "New tab in ‹space›" in a new tab's search. Chromium's address binder sets its hint
 * again whenever its model changes, on its own schedule (the search engine loading, a tab
 * restored at start); it asks here first (home-bar-address.patch), so the shell's hint stays.
 */
@NullMarked
public final class AddressHint {
    private static final Map<View, CharSequence> sHints = new WeakHashMap<>();

    private AddressHint() {}

    /** The shell's hint for {@code address}, or null to leave the address Chromium's own. */
    public static void set(View address, @Nullable CharSequence hint) {
        if (hint == null) {
            sHints.remove(address);
        } else {
            sHints.put(address, hint);
        }
    }

    /** The hint {@code address} shows: the shell's, if it gives one, else {@code chromium}. */
    public static @Nullable CharSequence shown(View address, @Nullable CharSequence chromium) {
        CharSequence own = sHints.get(address);
        return own != null ? own : chromium;
    }
}
