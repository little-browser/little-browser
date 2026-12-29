// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;

import android.Manifest;
import android.os.Build.VERSION_CODES;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.annotation.Config;

import org.chromium.base.Callback;
import org.chromium.base.FakeTimeTestRule;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.notifications.permissions.NotificationPermissionController;
import org.chromium.chrome.browser.notifications.permissions.NotificationPermissionController.RationaleUiResult;
import org.chromium.ui.permissions.AndroidPermissionDelegate;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;

/**
 * The notification question is asked once, however often a feature asks for it while it is up: a
 * download does with each update of its progress
 * (android/patches/contextual-notification-permission.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
// Android 13, where apps ask for the notification permission; before it there is nothing to ask.
@Config(sdk = VERSION_CODES.TIRAMISU)
public class NotificationPromptOnceTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();
    @Rule public FakeTimeTestRule mFakeTime = new FakeTimeTestRule();

    @Mock private AndroidPermissionDelegate mPermissions;

    // The prompts shown or queued, each by the callback that takes its answer.
    private final List<Callback<Integer>> mPrompts = new ArrayList<>();
    private NotificationPermissionController mController;

    @Before
    public void setUp() {
        // Not granted yet, and Android would let the app ask.
        doReturn(false).when(mPermissions).hasPermission(Manifest.permission.POST_NOTIFICATIONS);
        doReturn(true)
                .when(mPermissions)
                .canRequestPermission(Manifest.permission.POST_NOTIFICATIONS);
        mController = new NotificationPermissionController(mPermissions, () -> mPrompts::add);
    }

    private boolean ask() {
        return mController.requestPermissionIfNeeded(/* contextual= */ true);
    }

    @Test
    public void askingAgainWhileThePromptIsUpQueuesNoOther() {
        assertTrue(ask());
        assertFalse(ask());
        assertFalse(ask());
        assertEquals(1, mPrompts.size());
    }

    @Test
    public void continueAsksAndroidOnceAndNothingFollows() {
        ask();
        ask();
        mPrompts.get(0).onResult(RationaleUiResult.ACCEPTED);
        verify(mPermissions, times(1)).requestPermissions(any(), any());

        // The download's next updates, while Android's own question is up.
        assertFalse(ask());
        assertEquals(1, mPrompts.size());
        verify(mPermissions, times(1)).requestPermissions(any(), any());
    }

    @Test
    public void noThanksAsksNothingMore() {
        ask();
        ask();
        mPrompts.get(0).onResult(RationaleUiResult.REJECTED);

        assertFalse(ask());
        assertEquals(1, mPrompts.size());
        verify(mPermissions, never()).requestPermissions(any(), any());
    }

    // An answered prompt doesn't count as up: Chromium's second and last one still comes, a week on.
    @Test
    public void theSecondPromptStillComesAfterAWeek() {
        ask();
        mPrompts.get(0).onResult(RationaleUiResult.REJECTED);
        mFakeTime.advanceMillis(TimeUnit.DAYS.toMillis(8));

        assertTrue(ask());
        assertEquals(2, mPrompts.size());
    }
}
