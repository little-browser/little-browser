// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.customtabs.content;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.when;

import android.content.Intent;
import android.net.Uri;

import androidx.appcompat.app.AppCompatActivity;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;
import org.robolectric.annotation.Config;

import org.chromium.base.supplier.OneshotSupplierImpl;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.browserservices.intents.BrowserServicesIntentDataProvider;
import org.chromium.chrome.browser.customtabs.CustomTabsConnection;
import org.chromium.chrome.browser.lifecycle.ActivityLifecycleDispatcher;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tabmodel.TabModelInitializer;

import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;
import app.littlebrowser.lb.shell.LockCover;
import app.littlebrowser.lb.shell.LockForTests;

/**
 * A Custom Tab that opens while the browser is locked has no tab before the unlock, which would
 * load its link under the lock screen (android/patches/browser-lock.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class CustomTabStartLockTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private BrowserServicesIntentDataProvider mIntentData;
    @Mock private CustomTabActivityTabProvider mTabs;
    @Mock private TabModelInitializer mTabModels;
    @Mock private ActivityLifecycleDispatcher mLifecycle;
    @Mock private CustomTabsConnection mConnection;
    @Mock private Tab mSpeculated;

    private FakeLock mLock;
    private AppCompatActivity mActivity;

    @Before
    public void setUp() {
        mLock = LockForTests.install();
        Intent link = new Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com/"));
        mActivity = Robolectric.buildActivity(AppCompatActivity.class, link).get();
        when(mIntentData.getIntent()).thenReturn(link);
        // As in a browser that runs already.
        when(mConnection.hasWarmUpBeenFinished()).thenReturn(true);
        CustomTabsConnection.setInstanceForTesting(mConnection);
    }

    @After
    public void tearDown() {
        LockForTests.remove();
    }

    private CustomTabActivityTabController controller() {
        return new CustomTabActivityTabController(
                mActivity,
                new OneshotSupplierImpl<>(),
                null,
                mIntentData,
                null,
                () -> null,
                null,
                null,
                null,
                null,
                null,
                mTabs,
                () -> null,
                null,
                mTabModels,
                null,
                mLifecycle,
                null);
    }

    @Test
    public void itsTabWaitsForTheUnlock() {
        mLock.lock(1);
        assertTrue(LockCover.delaysStart(mActivity, null, () -> {}));
        controller().setUpInitialTab(null);
        controller().setUpInitialTab(mSpeculated);
        verify(mTabModels, never()).initializeTabModels();
        // Unlocked, it is made at once again.
        LockForTests.unlock(mLock, mActivity);
        assertFalse(LockCover.holdsStart(mActivity));
        try {
            controller().setUpInitialTab(null);
        } catch (NullPointerException | AssertionError e) {
            // The tab itself needs all that is null here.
        }
        verify(mTabModels).initializeTabModels();
    }
}
