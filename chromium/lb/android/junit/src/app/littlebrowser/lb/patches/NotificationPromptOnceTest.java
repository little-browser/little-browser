// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;

import android.Manifest;
import android.os.Build.VERSION_CODES;

import androidx.test.core.app.ApplicationProvider;

import org.junit.After;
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
import org.chromium.chrome.browser.notifications.permissions.NotificationPermissionRationaleDialogController;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.permissions.AndroidPermissionDelegate;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;

/**
 * The notification question is asked once, however often and in whichever window a feature asks for it
 * while it is up: a download does with each update of its progress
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
    private NotificationPermissionController mOtherWindow;

    @Before
    public void setUp() {
        // Not granted yet, and Android would let the app ask.
        doReturn(false).when(mPermissions).hasPermission(Manifest.permission.POST_NOTIFICATIONS);
        doReturn(true)
                .when(mPermissions)
                .canRequestPermission(Manifest.permission.POST_NOTIFICATIONS);
        mController = new NotificationPermissionController(mPermissions, () -> mPrompts::add);
        mOtherWindow = new NotificationPermissionController(mPermissions, () -> mPrompts::add);
    }

    @After
    public void tearDown() {
        // As their windows do on closing: a prompt left up holds back the next test's otherwise.
        NotificationPermissionController.detach(mController);
        NotificationPermissionController.detach(mOtherWindow);
    }

    private boolean ask() {
        return askIn(mController);
    }

    private static boolean askIn(NotificationPermissionController window) {
        return window.requestPermissionIfNeeded(/* contextual= */ true);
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

    // An answered prompt doesn't count as up: Chromium's second and last still comes, a week on.
    @Test
    public void theSecondPromptStillComesAfterAWeek() {
        ask();
        mPrompts.get(0).onResult(RationaleUiResult.REJECTED);
        mFakeTime.advanceMillis(TimeUnit.DAYS.toMillis(8));

        assertTrue(ask());
        assertEquals(2, mPrompts.size());
    }

    // The download goes on asking in the window focused last.
    @Test
    public void anotherWindowDoesntAskWhileThePromptIsUp() {
        assertTrue(ask());
        assertFalse(askIn(mOtherWindow));
        assertEquals(1, mPrompts.size());

        // "No thanks" counts once, for both: the second prompt is a week away, not used up.
        mPrompts.get(0).onResult(RationaleUiResult.REJECTED);
        assertFalse(askIn(mOtherWindow));
        mFakeTime.advanceMillis(TimeUnit.DAYS.toMillis(8));
        assertTrue(askIn(mOtherWindow));
        assertEquals(2, mPrompts.size());
    }

    @Test
    public void aClosedWindowsPromptHoldsBackNoOther() {
        ask();
        NotificationPermissionController.detach(mController);
        assertTrue(askIn(mOtherWindow));

        // The closed window's late answer doesn't stand for the prompt that is up now.
        mPrompts.get(0).onResult(RationaleUiResult.NOT_SHOWN);
        assertFalse(askIn(mOtherWindow));
        assertEquals(2, mPrompts.size());
    }

    @Test
    public void closingAnotherWindowKeepsThePromptUp() {
        ask();
        NotificationPermissionController.detach(mOtherWindow);
        assertFalse(ask());
        assertEquals(1, mPrompts.size());
    }

    @Test
    public void aPromptThatDidntShowIsAskedAgain() {
        ask();
        mPrompts.get(0).onResult(RationaleUiResult.NOT_SHOWN);
        assertTrue(ask());
        assertEquals(2, mPrompts.size());
    }

    // A window that is going away can't show it, and says so before the request returns.
    @Test
    public void aPromptThatFailsAtOnceIsAskedAgain() {
        int[] shown = {0};
        NotificationPermissionController window =
                new NotificationPermissionController(
                        mPermissions,
                        () ->
                                answer -> {
                                    shown[0]++;
                                    answer.onResult(RationaleUiResult.NOT_SHOWN);
                                });
        askIn(window);
        askIn(window);
        assertEquals(2, shown[0]);
        assertTrue(ask());
    }

    @Test
    public void onlyAButtonOrBackAnswersThePrompt() {
        assertEquals(
                RationaleUiResult.ACCEPTED,
                resultOf(DialogDismissalCause.POSITIVE_BUTTON_CLICKED));
        assertEquals(
                RationaleUiResult.REJECTED,
                resultOf(DialogDismissalCause.NEGATIVE_BUTTON_CLICKED));
        assertEquals(
                RationaleUiResult.REJECTED,
                resultOf(DialogDismissalCause.NAVIGATE_BACK_OR_TOUCH_OUTSIDE));
        // Its window went away with it.
        assertEquals(
                RationaleUiResult.NOT_SHOWN, resultOf(DialogDismissalCause.ACTIVITY_DESTROYED));
        assertEquals(
                RationaleUiResult.NOT_SHOWN,
                resultOf(DialogDismissalCause.NOT_ATTACHED_TO_WINDOW));
    }

    // What Chromium's dialog answers when it goes away for `cause`.
    private static int resultOf(@DialogDismissalCause int cause) {
        ModalDialogManager dialogs =
                new ModalDialogManager(mock(ModalDialogManager.Presenter.class), 0);
        List<Integer> results = new ArrayList<>();
        new NotificationPermissionRationaleDialogController(
                        ApplicationProvider.getApplicationContext(), dialogs)
                .showRationaleUi(results::add);
        dialogs.dismissDialog(dialogs.getCurrentDialogForTest(), cause);
        assertEquals(1, results.size());
        return results.get(0);
    }
}
