// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.app.Activity;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;

import org.chromium.base.Callback;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;

import java.util.ArrayList;
import java.util.List;

/** The question before deleting: its words, and that only its action button acts. */
@RunWith(BaseRobolectricTestRunner.class)
public class ConfirmPromptTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private ModalDialogManager mDialogs;
    private final FakeLock mLock = new FakeLock();

    private Activity mActivity;
    private int mConfirmed;

    @Before
    public void setUp() {
        BrowserLock.setNativesForTesting(mLock);
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
    }

    private PropertyModel ask() {
        return ConfirmPrompt.show(
                mActivity, mDialogs, "Delete “Work”?", "Its tabs close.", "Delete", () -> mConfirmed++);
    }

    @Test
    public void itAsksWithTheActionAsAButton() {
        PropertyModel model = ask();
        verify(mDialogs).showDialog(model, ModalDialogManager.ModalDialogType.APP);
        assertEquals("Delete “Work”?", model.get(ModalDialogProperties.TITLE));
        // The action is the filled button, Cancel the outlined one beside it.
        assertEquals(
                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE,
                model.get(ModalDialogProperties.BUTTON_STYLES));
        assertEquals("Its tabs close.", model.get(ModalDialogProperties.MESSAGE_PARAGRAPH_1));
        assertEquals("Delete", model.get(ModalDialogProperties.POSITIVE_BUTTON_TEXT));
        assertEquals(
                mActivity.getString(R.string.lb_cancel),
                model.get(ModalDialogProperties.NEGATIVE_BUTTON_TEXT));
    }

    @Test
    public void onlyTheActionConfirms() {
        PropertyModel model = ask();
        ModalDialogProperties.Controller controller = model.get(ModalDialogProperties.CONTROLLER);
        controller.onClick(model, ModalDialogProperties.ButtonType.NEGATIVE);
        assertEquals(0, mConfirmed);
        verify(mDialogs).dismissDialog(model, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
        controller.onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        assertEquals(1, mConfirmed);
        verify(mDialogs).dismissDialog(model, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
    }

    @Test
    public void closingWithoutTheActionDeclines() {
        int[] declined = {0};
        PropertyModel model =
                ConfirmPrompt.show(
                        mActivity,
                        mDialogs,
                        "Add Mac to sync?",
                        "",
                        "Add",
                        () -> mConfirmed++,
                        () -> declined[0]++);
        ModalDialogProperties.Controller controller = model.get(ModalDialogProperties.CONTROLLER);
        controller.onClick(model, ModalDialogProperties.ButtonType.NEGATIVE);
        controller.onDismiss(model, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
        assertEquals(1, declined[0]);
        assertEquals(0, mConfirmed);
    }

    @Test
    public void theActionDoesNotDecline() {
        int[] declined = {0};
        PropertyModel model =
                ConfirmPrompt.show(
                        mActivity,
                        mDialogs,
                        "Add Mac to sync?",
                        "",
                        "Add",
                        () -> mConfirmed++,
                        () -> declined[0]++);
        ModalDialogProperties.Controller controller = model.get(ModalDialogProperties.CONTROLLER);
        controller.onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        controller.onDismiss(model, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        assertEquals(0, declined[0]);
        assertEquals(1, mConfirmed);
    }

    @Test
    public void theOtherButtonCanSayBackAndStillDeclines() {
        int[] declined = {0};
        PropertyModel model =
                ConfirmPrompt.show(
                        mActivity,
                        mDialogs,
                        "Replace what's on this phone?",
                        "This can't be undone.",
                        "Replace",
                        mActivity.getString(R.string.lb_back),
                        () -> mConfirmed++,
                        () -> declined[0]++);
        assertEquals(
                mActivity.getString(R.string.lb_back),
                model.get(ModalDialogProperties.NEGATIVE_BUTTON_TEXT));
        assertEquals("Replace", model.get(ModalDialogProperties.POSITIVE_BUTTON_TEXT));
        ModalDialogProperties.Controller controller = model.get(ModalDialogProperties.CONTROLLER);
        controller.onClick(model, ModalDialogProperties.ButtonType.NEGATIVE);
        controller.onDismiss(model, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
        assertEquals(1, declined[0]);
        assertEquals(0, mConfirmed);
    }

    // An action that takes the device's unlock: closed or failed, the question stays to try again.
    @Test
    public void aQuestionStaysUntilTheUnlock() {
        List<Callback<Boolean>> tries = new ArrayList<>();
        int[] declined = {0};
        PropertyModel model =
                ConfirmPrompt.showUntilUnlocked(
                        mActivity,
                        mDialogs,
                        "Add Mac to sync?",
                        "",
                        "Add",
                        tries::add,
                        () -> declined[0]++);
        ModalDialogProperties.Controller controller = model.get(ModalDialogProperties.CONTROLLER);
        controller.onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        // Pressed again while the unlock is up: it is asked for once.
        controller.onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        assertEquals(1, tries.size());
        tries.get(0).onResult(false);
        verify(mDialogs, never()).dismissDialog(any(), anyInt());
        controller.onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        assertEquals(2, tries.size());
        tries.get(1).onResult(true);
        verify(mDialogs).dismissDialog(model, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        controller.onDismiss(model, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        assertEquals(0, declined[0]);
        assertEquals(0, mLock.cancelled);
    }

    // Its code ran out, or Back closed it: the unlock that is up would be for nothing.
    @Test
    public void theUnlocksQuestionGoesWithTheDialog() {
        List<Callback<Boolean>> tries = new ArrayList<>();
        int[] declined = {0};
        ModalDialogProperties.Controller controller =
                ConfirmPrompt.untilUnlocked(mDialogs, tries::add, () -> declined[0]++);
        PropertyModel model = new PropertyModel(ModalDialogProperties.ALL_KEYS);
        controller.onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        controller.onDismiss(model, DialogDismissalCause.DISMISSED_BY_NATIVE);
        assertEquals(1, mLock.cancelled);
        assertEquals(1, declined[0]);
    }

    @Test
    public void aQuestionThatStaysCanBeDeclined() {
        int[] declined = {0};
        PropertyModel model =
                ConfirmPrompt.showUntilUnlocked(
                        mActivity,
                        mDialogs,
                        "Add Mac to sync?",
                        "",
                        "Add",
                        done -> done.onResult(false),
                        () -> declined[0]++);
        ModalDialogProperties.Controller controller = model.get(ModalDialogProperties.CONTROLLER);
        controller.onClick(model, ModalDialogProperties.ButtonType.POSITIVE);
        controller.onClick(model, ModalDialogProperties.ButtonType.NEGATIVE);
        verify(mDialogs).dismissDialog(model, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
        controller.onDismiss(model, DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
        assertEquals(1, declined[0]);
        assertEquals(0, mLock.cancelled);
    }
}
