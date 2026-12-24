// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.notifications;

import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.anyLong;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;

import android.content.Intent;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.mockito.verification.VerificationMode;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;
import org.robolectric.util.ReflectionHelpers.ClassParameter;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;
import app.littlebrowser.lb.shell.LockForTests;

/** A tap on a site's notification waits for the unlock (android/patches/browser-lock.patch). */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class NotificationClickLockTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private NotificationPlatformBridge.Natives mNatives;

    private FakeLock mLock;
    private NotificationPlatformBridge mBridge;

    @Before
    public void setUp() {
        mLock = LockForTests.install();
        NotificationPlatformBridgeJni.setInstanceForTesting(mNatives);
        // Only the native side makes it, and ends it.
        mBridge =
                ReflectionHelpers.callStaticMethod(
                        NotificationPlatformBridge.class,
                        "create",
                        ClassParameter.from(long.class, 1L));
    }

    @After
    public void tearDown() {
        ReflectionHelpers.callInstanceMethod(mBridge, "destroy");
        LockForTests.remove();
    }

    private void clicked(VerificationMode times) {
        verify(mNatives, times)
                .onNotificationClicked(
                        anyLong(),
                        eq("id"),
                        anyInt(),
                        any(),
                        any(),
                        any(),
                        anyBoolean(),
                        any(),
                        anyInt(),
                        any());
    }

    @Test
    public void theTapWaitsForTheUnlock() {
        Intent tap =
                new Intent(NotificationConstants.ACTION_CLICK_NOTIFICATION)
                        .putExtra(NotificationConstants.EXTRA_NOTIFICATION_ID, "id")
                        .putExtra(
                                NotificationConstants.EXTRA_NOTIFICATION_INFO_ORIGIN,
                                "https://example.com");
        mLock.lock(1);
        NotificationPlatformBridge.dispatchNotificationEvent(tap);
        clicked(never());
        LockForTests.unlock(mLock, null);
        clicked(times(1));
        NotificationPlatformBridge.dispatchNotificationEvent(tap);
        clicked(times(2));
    }
}
