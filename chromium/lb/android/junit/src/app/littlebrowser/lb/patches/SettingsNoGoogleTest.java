// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;

import android.content.Context;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;

/**
 * Settings' "Autofill and passwords" is "Autofill": passwords are a password manager's
 * (android/patches/settings-no-google.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class SettingsNoGoogleTest {
    @Test
    public void theAutofillPageIsAutofill() {
        Context context = ContextUtils.getApplicationContext();
        int title = org.chromium.chrome.R.string.autofill_and_passwords_settings_title;
        assertEquals("Autofill", context.getString(title));
    }
}
