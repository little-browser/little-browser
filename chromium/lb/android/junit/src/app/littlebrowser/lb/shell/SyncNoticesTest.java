// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.os.Bundle;
import android.view.ViewGroup;
import android.widget.TextView;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;
import org.robolectric.annotation.Config;

import org.chromium.base.Callback;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.settings.SettingsNavigationFactory;
import org.chromium.components.browser_ui.settings.SettingsNavigation;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;
import app.littlebrowser.lb.sync.Sync;

import java.util.ArrayList;
import java.util.List;

/** Sync's notices: when one shows, and what each of its buttons does. */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class SyncNoticesTest {
    private static final int POSITIVE = ModalDialogProperties.ButtonType.POSITIVE;
    private static final int NEGATIVE = ModalDialogProperties.ButtonType.NEGATIVE;

    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Sync.Natives mSync;
    @Mock private ModalDialogManager mDialogs;
    @Mock private SettingsNavigation mSettings;

    private final FakeLock mLock = new FakeLock();
    private final List<PropertyModel> mShown = new ArrayList<>();
    private Activity mActivity;
    private boolean mCanShow = true;
    /** What the last notice is about is still there, and removing it removes something. */
    private boolean mStillThere = true;
    private Sync.Notice mDue;
    private SyncNotices mNotices;

    @Before
    public void setUp() {
        Sync.setNativesForTesting(mSync);
        Sync.resetObserversForTesting();
        BrowserLock.setNativesForTesting(mLock);
        BrowserLock.resetObserversForTesting();
        SyncNotices.resetForTesting();
        SettingsNavigationFactory.setInstanceForTesting(mSettings);
        doReturn(Sync.ON).when(mSync).state();
        doAnswer(
                        call -> {
                            Callback<Sync.Notice> done = call.getArgument(0);
                            done.onResult(mDue);
                            return null;
                        })
                .when(mSync)
                .nextNotice(any());
        doAnswer(call -> answer(call.getArgument(0))).when(mSync).isNoticeDue(any());
        doAnswer(call -> answer(call.getArgument(0))).when(mSync).noticeRemove(any());
        doAnswer(call -> mShown.add(call.getArgument(0))).when(mDialogs).showDialog(any(), anyInt());
        // As the real one does, dismissing tells the dialog.
        doAnswer(
                        call -> {
                            PropertyModel model = call.getArgument(0);
                            int cause = call.getArgument(1);
                            model.get(ModalDialogProperties.CONTROLLER).onDismiss(model, cause);
                            return null;
                        })
                .when(mDialogs)
                .dismissDialog(any(), anyInt());
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        mNotices = new SyncNotices(mActivity, mDialogs, () -> mCanShow);
    }

    @After
    public void tearDown() {
        mNotices.stop();
        SyncNotices.resetForTesting();
        Sync.resetObserversForTesting();
        BrowserLock.resetObserversForTesting();
    }

    private Object answer(Callback<Boolean> done) {
        done.onResult(mStillThere);
        return null;
    }

    private static Sync.Notice notice(int kind, String... rows) {
        return new Sync.Notice(kind, "Pixel", "title", "text", rows, "It is removed.");
    }

    private void press(PropertyModel model, int button) {
        model.get(ModalDialogProperties.CONTROLLER).onClick(model, button);
    }

    private String devicesNote() {
        ArgumentCaptor<Bundle> args = ArgumentCaptor.forClass(Bundle.class);
        verify(mSettings).startSettings(any(), eq(SyncSettings.class), args.capture());
        assertEquals(
                SyncSettings.SECTION_DEVICES,
                args.getValue().getString(SyncSettings.EXTRA_SECTION));
        return args.getValue().getString(SyncSettings.EXTRA_NOTE);
    }

    @Test
    public void itWasMeAnswersItForGoodAndTheNextComes() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.start();
        assertEquals("title", mShown.get(0).get(ModalDialogProperties.TITLE));
        assertEquals("text", mShown.get(0).get(ModalDialogProperties.MESSAGE_PARAGRAPH_1));
        assertEquals(
                "Remove the phrase", mShown.get(0).get(ModalDialogProperties.NEGATIVE_BUTTON_TEXT));
        // One at a time.
        Sync.notifyObservers();
        assertEquals(1, mShown.size());
        mDue = notice(Sync.NOTICE_DEVICE);
        press(mShown.get(0), POSITIVE);
        verify(mSync).noticeAnswered();
        verify(mSync, never()).noticePutOff();
        assertEquals(2, mShown.size());
    }

    @Test
    public void removingThePhraseAsksNothingMoreAndShowsTheDevices() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.start();
        press(mShown.get(0), NEGATIVE);
        verify(mSync).noticeRemove(any());
        assertEquals(1, mShown.size());
        assertEquals("It is removed.", devicesNote());
    }

    // Replaced or removed meanwhile: nothing was removed, so nothing says it was.
    @Test
    public void aPhraseAlreadyGoneIsntSaidToBeRemoved() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.start();
        mStillThere = false;
        press(mShown.get(0), NEGATIVE);
        verify(mSync).noticeRemove(any());
        assertEquals("", devicesNote());
    }

    // While it shows, another device answered for it: it goes, and isn't put off, since the next
    // may be about something else.
    @Test
    public void aNoticeClosesOnceItIsOutdated() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.start();
        Sync.notifyObservers();
        verify(mDialogs, never()).dismissDialog(any(), anyInt());
        mStillThere = false;
        mDue = null;
        Sync.notifyObservers();
        verify(mDialogs)
                .dismissDialog(mShown.get(0), DialogDismissalCause.DISMISSED_BY_NATIVE);
        verify(mSync, never()).noticePutOff();
        verify(mSync, never()).noticeAnswered();
        assertEquals(1, mShown.size());
        mStillThere = true;
        mDue = notice(Sync.NOTICE_DEVICE);
        Sync.notifyObservers();
        assertEquals(2, mShown.size());
    }

    @Test
    public void removingADeviceAsksFirstAndCancelGoesBackToTheNotice() {
        mDue = notice(Sync.NOTICE_DEVICE);
        mNotices.start();
        press(mShown.get(0), NEGATIVE);
        verify(mSync, never()).noticeRemove(any());
        assertEquals("Remove Pixel?", mShown.get(1).get(ModalDialogProperties.TITLE));
        press(mShown.get(1), NEGATIVE);
        verify(mSync, never()).noticeRemove(any());
        assertEquals("title", mShown.get(2).get(ModalDialogProperties.TITLE));
        press(mShown.get(2), NEGATIVE);
        press(mShown.get(3), POSITIVE);
        verify(mSync).noticeRemove(any());
        assertEquals("It is removed.", devicesNote());
    }

    @Test
    public void severalDevicesAreListedAndLookingAtThemIsNoAnswer() {
        mDue = notice(Sync.NOTICE_DEVICES, "Pixel", "Added on Mac, 24 May", "Fold", "");
        mNotices.start();
        ViewGroup rows = (ViewGroup) mShown.get(0).get(ModalDialogProperties.CUSTOM_VIEW);
        // What isn't known of the second is left out.
        assertEquals(3, rows.getChildCount());
        assertEquals("Added on Mac, 24 May", ((TextView) rows.getChildAt(1)).getText().toString());
        press(mShown.get(0), NEGATIVE);
        verify(mSync, never()).noticeAnswered();
        verify(mSync, never()).noticeRemove(any());
        verify(mSync).noticePutOff();
        assertEquals("", devicesNote());
    }

    @Test
    public void backPutsItOffUntilTheNextStart() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.start();
        mDialogs.dismissDialog(mShown.get(0), DialogDismissalCause.NAVIGATE_BACK);
        verify(mSync).noticePutOff();
        verify(mSync, never()).noticeAnswered();
    }

    // Turned, or gone dark, the window is made again: the notice is still due in the new one.
    @Test
    public void aWindowMadeAgainDoesntPutItOff() {
        Activity turning = mock(Activity.class);
        doReturn(true).when(turning).isChangingConfigurations();
        doReturn("").when(turning).getString(anyInt());
        SyncNotices notices = new SyncNotices(turning, mDialogs, () -> true);
        mDue = notice(Sync.NOTICE_PHRASE);
        notices.start();
        mDialogs.dismissDialog(mShown.get(0), DialogDismissalCause.ACTIVITY_DESTROYED);
        verify(mSync, never()).noticePutOff();
        notices.stop();
    }

    // The window closes before its dialogs do: that is no answer either.
    @Test
    public void aWindowThatClosesPutsItOff() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.start();
        mNotices.stop();
        verify(mSync).noticePutOff();
        verify(mSync, never()).noticeAnswered();
    }

    @Test
    public void itShowsOnlyInARegularWindowInFrontWithNothingOverIt() {
        assertTrue(SyncNotices.canShowIn(false, true, false, false));
        assertFalse(SyncNotices.canShowIn(true, true, false, false));
        assertFalse(SyncNotices.canShowIn(false, false, false, false));
        assertFalse(SyncNotices.canShowIn(false, true, true, false));
        assertFalse(SyncNotices.canShowIn(false, true, false, true));
    }

    @Test
    public void noneShowsBehindOrOverIncognitoAndTheNextLookBringsIt() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mCanShow = false;
        mNotices.start();
        assertTrue(mShown.isEmpty());
        mCanShow = true;
        mNotices.look();
        assertEquals(1, mShown.size());
    }

    @Test
    public void itWaitsForTheUnlock() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mLock.locked = true;
        mNotices.start();
        assertTrue(mShown.isEmpty());
        mLock.unlock(mActivity, unlocked -> {});
        mLock.answer(true);
        assertEquals(1, mShown.size());
    }

    @Test
    public void notBeforeTheFirstRunQuestionsNorWithSyncOff() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.look();
        assertTrue(mShown.isEmpty());
        doReturn(Sync.OFF).when(mSync).state();
        mNotices.start();
        assertTrue(mShown.isEmpty());
    }

    // Another window may show the notice once the one that did is gone.
    @Test
    public void aWindowThatGoesLeavesTheNoticeToAnother() {
        mDue = notice(Sync.NOTICE_PHRASE);
        mNotices.start();
        mNotices.stop();
        SyncNotices other = new SyncNotices(mActivity, mDialogs, () -> true);
        other.start();
        assertEquals(2, mShown.size());
        other.stop();
    }
}
