// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.settings;

import androidx.preference.Preference;
import androidx.preference.PreferenceGroup;

import org.chromium.build.annotations.NullMarked;

import java.util.Set;

/**
 * Settings without Google's account, sync, services or Password Manager (docs/design.md §7.8):
 * Settings has no "You and Google" section, so no sign-in or Google services row, its "Autofill"
 * page has no sign-in promo or Password Manager card, and Delete browsing data has no "Saved
 * passwords". Chromium's pages ask which of their rows show
 * (android/patches/settings-no-google.patch).
 */
@NullMarked
public final class NoGoogleSettings {
    /**
     * The rows Settings doesn't show, by key, on the main page, on the Autofill page and in Delete
     * browsing data.
     */
    static final Set<String> HIDDEN =
            Set.of(
                    "account_and_google_services_section",
                    "sign_in",
                    "google_services",
                    "autofill_and_passwords_signin_promo",
                    "autofill_and_passwords_gpm",
                    "clear_passwords_checkbox");

    private NoGoogleSettings() {}

    /** Whether Settings shows the row with {@code key}. */
    public static boolean shows(String key) {
        return !HIDDEN.contains(key);
    }

    /** Hides those of {@code screen}'s rows that Settings doesn't show. */
    public static void hide(PreferenceGroup screen) {
        for (String key : HIDDEN) {
            Preference row = screen.findPreference(key);
            if (row != null) row.setVisible(false);
        }
    }
}
