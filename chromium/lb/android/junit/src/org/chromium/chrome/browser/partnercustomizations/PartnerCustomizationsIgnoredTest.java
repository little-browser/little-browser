// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.partnercustomizations;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.pm.ApplicationInfo;
import android.content.pm.ProviderInfo;

import androidx.test.core.app.ApplicationProvider;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Shadows;
import org.robolectric.util.ReflectionHelpers;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;

/**
 * No other app sets the homepage or switches incognito off, though any can offer to, as a phone's
 * maker does (android/patches/no-partner-customizations.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PartnerCustomizationsIgnoredTest {
    private int mAppFlags;

    @Before
    public void setUp() {
        mAppFlags = ContextUtils.getApplicationContext().getApplicationInfo().flags;
        forget();
    }

    @After
    public void tearDown() {
        ContextUtils.getApplicationContext().getApplicationInfo().flags = mAppFlags;
        forget();
    }

    /** Chromium looks for the provider once, and remembers. */
    private static void forget() {
        ReflectionHelpers.setStaticField(
                CustomizationProviderDelegateUpstreamImpl.class, "sValid", null);
    }

    private static void installProvider(int flags) {
        ProviderInfo provider = new ProviderInfo();
        provider.packageName = "com.example.partner";
        provider.name = "com.example.partner.Provider";
        provider.authority = "com.android.partnerbrowsercustomizations";
        provider.applicationInfo = new ApplicationInfo();
        provider.applicationInfo.packageName = provider.packageName;
        provider.applicationInfo.flags = flags;
        Shadows.shadowOf(ApplicationProvider.getApplicationContext().getPackageManager())
                .addOrUpdateProvider(provider);
    }

    private static void assertIgnored() {
        CustomizationProviderDelegateUpstreamImpl delegate =
                new CustomizationProviderDelegateUpstreamImpl();
        assertFalse(delegate.isValid());
        assertNull(delegate.getHomepage());
        assertFalse(delegate.isIncognitoModeDisabled());
        assertFalse(delegate.isBookmarksEditingDisabled());
    }

    @Test
    public void anotherAppsAreIgnored() {
        installProvider(0);
        assertIgnored();
    }

    @Test
    public void thePhoneMakersAreIgnored() {
        installProvider(ApplicationInfo.FLAG_SYSTEM);
        assertIgnored();
    }

    // The provider above is one Chromium would take.
    @Test
    public void aBrowserThatCameWithThePhoneTakesThem() {
        installProvider(ApplicationInfo.FLAG_SYSTEM);
        ContextUtils.getApplicationContext().getApplicationInfo().flags |=
                ApplicationInfo.FLAG_SYSTEM;
        assertTrue(new CustomizationProviderDelegateUpstreamImpl().isValid());
    }
}
