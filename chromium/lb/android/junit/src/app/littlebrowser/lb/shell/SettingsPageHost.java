// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import androidx.appcompat.app.AppCompatActivity;
import androidx.preference.PreferenceFragmentCompat;

import org.robolectric.Robolectric;
import org.robolectric.android.controller.ActivityController;

import org.chromium.chrome.browser.settings.ChromeBaseSettingsFragment;

import java.util.ArrayList;
import java.util.List;

/**
 * For tests of our Settings pages: shows a page in an activity with Settings' theme, and records
 * each time it tells Settings its rows changed (Settings then groups them into cards again).
 */
final class SettingsPageHost {
    /** Every "rows changed" the page has sent, in order. */
    final List<PreferenceFragmentCompat> updates = new ArrayList<>();

    SettingsPageHost(ChromeBaseSettingsFragment page) {
        ActivityController<AppCompatActivity> controller =
                Robolectric.buildActivity(AppCompatActivity.class);
        controller.get().setTheme(org.chromium.chrome.R.style.Theme_Chromium_Settings);
        AppCompatActivity activity = controller.setup().get();
        page.setPreferenceUpdateObserver(updates::add);
        activity.getSupportFragmentManager()
                .beginTransaction()
                .add(android.R.id.content, page)
                .commitNow();
    }
}
