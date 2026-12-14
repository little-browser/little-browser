// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertSame;

import android.content.Context;
import android.graphics.Color;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** Home's colours: light in the light theme, dark in dark mode, incognito's own in incognito. */
@RunWith(BaseRobolectricTestRunner.class)
public class HomeColorsTest {
    private final Context mContext = ApplicationProvider.getApplicationContext();

    @Test
    public void lightThemeGetsTheLightColours() {
        assertSame(HomeColors.LIGHT, HomeColors.of(mContext, false));
    }

    @Test
    @Config(qualifiers = "night")
    public void darkModeGetsTheDarkColours() {
        assertSame(HomeColors.NIGHT, HomeColors.of(mContext, false));
    }

    @Test
    public void incognitoGetsItsOwnColours() {
        assertSame(HomeColors.INCOGNITO, HomeColors.of(mContext, true));
    }

    @Test
    @Config(qualifiers = "night")
    public void incognitoGetsItsOwnColoursInDarkModeToo() {
        assertSame(HomeColors.INCOGNITO, HomeColors.of(mContext, true));
    }

    // The text on a surface is far from it in lightness, in each.
    @Test
    public void textContrastsWithItsSurface() {
        for (HomeColors colors :
                new HomeColors[] {HomeColors.LIGHT, HomeColors.NIGHT, HomeColors.INCOGNITO}) {
            assertEquals(
                    true, Math.abs(luma(colors.ink(0xff)) - luma(colors.surface)) > 150);
            assertEquals(true, Math.abs(luma(colors.tileText) - luma(colors.tile)) > 120);
        }
    }

    @Test
    public void inkTakesTheAlpha() {
        assertEquals(0x99, Color.alpha(HomeColors.NIGHT.ink(0x99)));
        assertEquals(
                HomeColors.NIGHT.ink(0xff) & 0xffffff, HomeColors.NIGHT.ink(0x99) & 0xffffff);
    }

    private static int luma(int color) {
        return (299 * Color.red(color) + 587 * Color.green(color) + 114 * Color.blue(color))
                / 1000;
    }
}
