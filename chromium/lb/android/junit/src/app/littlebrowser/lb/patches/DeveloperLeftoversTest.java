// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.endsWith;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.verify;

import android.os.StrictMode;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.ChromeStrictMode;
import org.chromium.chrome.browser.base.DexFixer;
import org.chromium.chrome.browser.tracing.settings.DeveloperSettings;
import org.chromium.components.browser_ui.settings.search.SettingsIndexData;

/**
 * What Chromium keeps on, or leaves out, for its own developers isn't so in our builds
 * (android/patches/developer-options-hidden.patch, dex-repair.patch, no-strict-mode.patch). That
 * calls to Android's services aren't timed is checked in the finished app:
 * android/scripts/check_apk.py.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class DeveloperLeftoversTest {
    private StrictMode.VmPolicy mVmPolicy;

    @Before
    public void setUp() {
        mVmPolicy = StrictMode.getVmPolicy();
        forgetStrictMode();
    }

    @After
    public void tearDown() {
        StrictMode.setVmPolicy(mVmPolicy);
        forgetStrictMode();
    }

    /** Chromium sets StrictMode up once a process, which other tests share. */
    private static void forgetStrictMode() {
        ReflectionHelpers.setStaticField(
                ChromeStrictMode.class, "sIsStrictModeAlreadyConfigured", false);
    }

    @Test
    public void developerOptionsAreHiddenUntilTurnedOn() {
        assertFalse(DeveloperSettings.shouldShowDeveloperSettings());

        // What tapping the version in About seven times does.
        DeveloperSettings.setDeveloperSettingsEnabled();
        assertTrue(DeveloperSettings.shouldShowDeveloperSettings());
    }

    // Chromium's hint on that page says how to turn it on, which it is by then.
    @Test
    public void developerOptionsDontSayHowToTurnThemOn() {
        SettingsIndexData index = mock(SettingsIndexData.class);
        DeveloperSettings.SEARCH_INDEX_DATA_PROVIDER.updateDynamicPreferences(
                ContextUtils.getApplicationContext(), index);
        verify(index).removeEntry(endsWith("beta_stable_hint"));
    }

    // Holds for args/android.gn's builds: a debug build does run it.
    @Test
    public void strictModeIsLeftAlone() {
        StrictMode.setVmPolicy(StrictMode.VmPolicy.LAX);
        ChromeStrictMode.configureStrictMode();
        assertEquals(StrictMode.VmPolicy.LAX.toString(), StrictMode.getVmPolicy().toString());
    }

    @Test
    @Config(sdk = 29)
    public void android10sUnreadableCodeIsMadeAgain() {
        boolean skipped = ReflectionHelpers.callStaticMethod(DexFixer.class, "shouldSkipDexFix");
        assertFalse(skipped);
    }
}
