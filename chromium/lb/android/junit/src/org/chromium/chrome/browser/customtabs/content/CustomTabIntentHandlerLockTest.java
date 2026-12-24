// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.customtabs.content;

import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.clearInvocations;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.when;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;

import androidx.browser.customtabs.CustomTabsSessionToken;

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

import org.chromium.base.ContextUtils;
import org.chromium.base.IntentUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.browserservices.intents.BrowserServicesIntentDataProvider;
import org.chromium.chrome.browser.browserservices.intents.SessionHolder;
import org.chromium.chrome.browser.customtabs.features.minimizedcustomtab.CustomTabMinimizationManagerHolder;
import org.chromium.chrome.browser.tab.Tab;

import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;
import app.littlebrowser.lb.shell.LockForTests;

/** A link for a Custom Tab that is open waits for the unlock (android/patches/browser-lock.patch). */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class CustomTabIntentHandlerLockTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private CustomTabActivityTabProvider mTabs;
    @Mock private BrowserServicesIntentDataProvider mFirst;
    @Mock private BrowserServicesIntentDataProvider mNext;
    @Mock private CustomTabIntentHandlingStrategy mStrategy;
    @Mock private CustomTabMinimizationManagerHolder mMinimized;
    @Mock private Tab mTab;

    private FakeLock mLock;

    @Before
    public void setUp() {
        mLock = LockForTests.install();
        when(mTabs.getTab()).thenReturn(mTab);
        SessionHolder session =
                SessionHolder.of(CustomTabsSessionToken.createMockSessionTokenForTesting());
        doReturn(session).when(mFirst).getSession();
        doReturn(session).when(mNext).getSession();
        Intent link =
                new Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com/"))
                        .setPackage(ContextUtils.getApplicationContext().getPackageName());
        // Another app's is checked by the native side, which these tests haven't.
        IntentUtils.addTrustedIntentExtras(link);
        when(mNext.getIntent()).thenReturn(link);
    }

    @After
    public void tearDown() {
        LockForTests.remove();
    }

    @Test
    public void aNewLinkWaitsForTheUnlock() {
        Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        CustomTabIntentHandler handler =
                new CustomTabIntentHandler(mTabs, mFirst, mStrategy, activity, mMinimized);
        handler.onNewIntent(mNext);
        verify(mStrategy).handleNewIntent(mNext);
        clearInvocations(mStrategy);
        mLock.lock(1);
        handler.onNewIntent(mNext);
        verify(mStrategy, never()).handleNewIntent(any());
        LockForTests.unlock(mLock, activity);
        verify(mStrategy).handleNewIntent(mNext);
    }
}
