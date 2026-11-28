// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;

import android.content.Context;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** Little Blue: the light accent in the light theme, the lighter one in dark mode and incognito. */
@RunWith(BaseRobolectricTestRunner.class)
public class AccentTest {
    private final Context mContext = ApplicationProvider.getApplicationContext();

    @Test
    public void lightThemeGetsTheDeepBlue() {
        assertEquals(Accent.LIGHT, Accent.of(mContext, false));
    }

    @Test
    public void incognitoGetsTheLighterBlue() {
        assertEquals(Accent.DARK, Accent.of(mContext, true));
    }

    @Test
    @Config(qualifiers = "night")
    public void darkModeGetsTheLighterBlue() {
        assertEquals(Accent.DARK, Accent.of(mContext, false));
    }
}
