// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.settings;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.content.Context;

import androidx.preference.Preference;
import androidx.preference.PreferenceManager;
import androidx.preference.PreferenceScreen;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;

/**
 * Settings without Google's account, sync, services or Password Manager rows, and Delete browsing
 * data without saved passwords.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class NoGoogleSettingsTest {
    @Test
    public void googlesRowsAreNotShown() {
        for (String key :
                new String[] {
                    "account_and_google_services_section",
                    "sign_in",
                    "google_services",
                    "autofill_and_passwords_signin_promo",
                    "autofill_and_passwords_gpm",
                    "clear_passwords_checkbox"
                }) {
            assertFalse(key, NoGoogleSettings.shows(key));
        }
    }

    // The rest of Settings stays, Autofill's addresses, payment methods and autofill service too,
    // and Delete browsing data's other kinds of data.
    @Test
    public void otherRowsAreShown() {
        for (String key :
                new String[] {
                    "lb_profiles",
                    "search_engine",
                    "autofill_and_passwords",
                    "autofill_and_passwords_payments",
                    "autofill_and_passwords_addresses",
                    "autofill_and_passwords_settings",
                    "privacy",
                    "clear_history_checkbox",
                    "clear_cookies_checkbox",
                    "clear_cache_checkbox",
                    "clear_form_data_checkbox"
                }) {
            assertTrue(key, NoGoogleSettings.shows(key));
        }
    }

    @Test
    public void hideHidesOnlyGooglesRowsThatThePageHas() {
        Context context = ContextUtils.getApplicationContext();
        PreferenceScreen screen = new PreferenceManager(context).createPreferenceScreen(context);
        Preference services = row(context, "google_services");
        Preference passwords = row(context, "autofill_and_passwords_gpm");
        Preference search = row(context, "search_engine");
        screen.addPreference(services);
        screen.addPreference(passwords);
        screen.addPreference(search);
        // The page has no sign_in row: nothing to hide there.
        NoGoogleSettings.hide(screen);
        assertFalse(services.isVisible());
        assertFalse(passwords.isVisible());
        assertTrue(search.isVisible());
    }

    private static Preference row(Context context, String key) {
        Preference row = new Preference(context);
        row.setKey(key);
        return row;
    }
}
