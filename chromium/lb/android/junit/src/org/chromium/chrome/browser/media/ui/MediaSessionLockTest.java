// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.media.ui;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.tab.Tab;

import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;
import app.littlebrowser.lb.shell.LockForTests;

/**
 * While the browser is locked, the media controls outside it don't say what plays
 * (android/patches/browser-lock-hides.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class MediaSessionLockTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Tab mTab;

    private FakeLock mLock;

    @Before
    public void setUp() {
        mLock = LockForTests.install();
    }

    @After
    public void tearDown() {
        LockForTests.remove();
    }

    @Test
    public void itHidesWhatPlaysOnlyWhileLocked() {
        MediaSessionTabHelper helper = new MediaSessionTabHelper(mTab);
        assertFalse(helper.hidesWhatPlays(false));
        mLock.lock(1);
        assertTrue(helper.hidesWhatPlays(false));
        LockForTests.unlock(mLock, null);
        assertFalse(helper.hidesWhatPlays(false));
    }
}
