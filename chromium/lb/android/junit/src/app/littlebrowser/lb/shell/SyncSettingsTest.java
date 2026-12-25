// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.anyString;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.atLeastOnce;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.inOrder;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.mockingDetails;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.app.Dialog;
import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.view.View;
import android.view.WindowManager;
import android.widget.LinearLayout;
import android.widget.RadioGroup;
import android.widget.TextView;

import androidx.appcompat.app.AppCompatActivity;
import androidx.preference.PreferenceFragmentCompat;
import androidx.preference.SwitchPreferenceCompat;
import androidx.test.core.app.ApplicationProvider;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.InOrder;
import org.mockito.Mock;
import org.mockito.invocation.Invocation;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.shadows.ShadowLooper;

import org.chromium.base.Callback;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.build.annotations.Nullable;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogManagerHolder;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.sync.Sync;
import app.littlebrowser.lb.sync.Sync.Device;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;

/** Settings → Sync: device rows, joining with a typed code and what its end says. */
@RunWith(BaseRobolectricTestRunner.class)
public class SyncSettingsTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Sync.Natives mSync;

    private final Context mContext = ApplicationProvider.getApplicationContext();
    private int mChanged;
    private final Runnable mCounter = () -> mChanged++;
    private ActivityController<DialogActivity> mHost;
    @Mock private Activity mActivity;
    private boolean mRefuse;
    private @Nullable Boolean mUnlocked;

    /** A Settings activity with the modal dialog manager Settings has, a mock the test sees. */
    public static class DialogActivity extends AppCompatActivity
            implements ModalDialogManagerHolder {
        final ModalDialogManager mDialogs = mock(ModalDialogManager.class);

        @Override
        protected void onCreate(Bundle savedInstanceState) {
            // Settings' theme, made again too when the activity is.
            setTheme(org.chromium.chrome.R.style.Theme_Chromium_Settings);
            super.onCreate(savedInstanceState);
        }

        @Override
        public ModalDialogManager getModalDialogManager() {
            return mDialogs;
        }
    }

    @Before
    public void setUp() {
        Sync.setNativesForTesting(mSync);
        // The platform's name and a row's line are the shared C++'s (device_platform.h); here,
        // as it writes them for an Android device.
        doAnswer(
                        call -> {
                            String platform = call.getArgument(0);
                            return "android".equals(platform) ? "Android" : platform;
                        })
                .when(mSync)
                .platformDisplayName(anyString());
        doAnswer(call -> "Android · " + call.getArgument(1))
                .when(mSync)
                .deviceStatusLine(anyString(), anyString());
        doAnswer(call -> answerUnlock(call.getArgument(3)))
                .when(mSync)
                .joinWithCode(any(), anyString(), anyString(), any(), any());
        doAnswer(call -> answerUnlock(call.getArgument(3)))
                .when(mSync)
                .restore(any(), anyString(), anyString(), any(), any());
        // Up to date, until a test says otherwise.
        status(Sync.LOOK_UP_TO_DATE, Sync.LINE_LAST_SYNCED, Sync.BAR_NONE, false, 0, 0);
        Sync.resetObserversForTesting();
        SyncSettings.resetJoinForTesting();
        // Joining's end reaches the pages through Sync's observers; this one counts it.
        Sync.addObserver(mCounter);
    }

    private Object answerUnlock(Callback<Boolean> unlocked) {
        unlocked.onResult(!mRefuse);
        return null;
    }

    @After
    public void tearDown() {
        Sync.resetObserversForTesting();
        SyncSettings.resetJoinForTesting();
    }

    /** Shows {@code page} in an activity whose dialogs the test sees. */
    private DialogActivity host(SyncSettings page) {
        mHost = Robolectric.buildActivity(DialogActivity.class);
        DialogActivity activity = mHost.setup().get();
        activity.getSupportFragmentManager()
                .beginTransaction()
                .add(android.R.id.content, page)
                .commitNow();
        return activity;
    }

    /** Joins as the page does; the user unlocks the device, unless {@link #mRefuse}. */
    private void join(String digits) {
        SyncSettings.joinWithCode(mActivity, digits, "Pixel", unlocked -> mUnlocked = unlocked);
    }

    private void restore(String words) {
        SyncSettings.restore(mActivity, words, "Pixel", unlocked -> mUnlocked = unlocked);
    }

    /** The dialogs {@code activity} was asked to show, in order. */
    private static List<PropertyModel> shown(DialogActivity activity) {
        List<PropertyModel> models = new ArrayList<>();
        for (Invocation call : mockingDetails(activity.mDialogs).getInvocations()) {
            if (call.getMethod().getName().equals("showDialog")) {
                models.add((PropertyModel) call.getArgument(0));
            }
        }
        return models;
    }

    private static List<PropertyModel> titled(DialogActivity activity, String title) {
        List<PropertyModel> models = new ArrayList<>();
        for (PropertyModel model : shown(activity)) {
            if (title.equals(model.get(ModalDialogProperties.TITLE))) models.add(model);
        }
        return models;
    }

    private static void click(PropertyModel model, int button) {
        ModalDialogProperties.Controller controller = model.get(ModalDialogProperties.CONTROLLER);
        controller.onClick(model, button);
        // The mock manager doesn't dismiss; the real one tells the controller.
        controller.onDismiss(
                model,
                button == ModalDialogProperties.ButtonType.POSITIVE
                        ? DialogDismissalCause.POSITIVE_BUTTON_CLICKED
                        : DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
    }

    private static void leave(SyncSettings page) {
        page.getParentFragmentManager().beginTransaction().remove(page).commitNow();
    }

    private Device device(boolean thisDevice, long lastSynced, boolean inactive, boolean clock) {
        return new Device("id", "Pixel", "android", thisDevice, lastSynced, inactive, clock, "");
    }

    @Test
    public void platformsAreSaidAsEveryPlatformSaysThem() {
        assertEquals("Android", SyncSettings.platformName("android"));
        verify(mSync).platformDisplayName("android");
    }

    @Test
    public void thisDeviceIsMarked() {
        assertEquals("Pixel (this device)", SyncSettings.titleOf(mContext, device(true, 1, false, false)));
        assertEquals("Pixel", SyncSettings.titleOf(mContext, device(false, 1, false, false)));
    }

    @Test
    public void theSummarySaysWhenItSyncedAndWhatIsWrong() {
        String never = SyncSettings.summaryOf(mContext, device(false, -1, false, false), 0);
        assertEquals("Android · Not synced yet", never);
        verify(mSync).deviceStatusLine("android", "Not synced yet");
        long now = 10 * 60 * 1000;
        String recent = SyncSettings.summaryOf(mContext, device(false, now - 5 * 60 * 1000, false, false), now);
        assertTrue(recent, recent.startsWith("Android · Last synced "));
        assertFalse(recent, recent.contains("\n"));
        String wrong = SyncSettings.summaryOf(mContext, device(false, -1, true, true), 0);
        assertEquals(
                "Android · Not synced yet\n"
                        + "Hasn't synced for 90 days; it catches up when it's back.\n"
                        + "Its clock is wrong.",
                wrong);
    }

    /** What the shared service says the status card shows. */
    private void status(int look, int line, int percent, boolean first, int done, int total) {
        doReturn(new int[] {look, line, percent, first ? 1 : 0, done, total})
                .when(mSync)
                .status();
    }

    /** How many times the page called {@code method} of the native side. */
    private long calls(String method) {
        return mockingDetails(mSync).getInvocations().stream()
                .filter(call -> call.getMethod().getName().equals(method))
                .count();
    }

    @Test
    public void aStepOfACheckRedrawsTheCardAloneAndLeavingStopsIt() {
        doReturn(Sync.ON).when(mSync).state();
        doReturn(System.currentTimeMillis()).when(mSync).lastSynced();
        SyncSettings page = new SyncSettings();
        host(page);
        SyncCards.StatusPreference before = page.findPreference("status");
        assertEquals(Sync.LOOK_UP_TO_DATE, before.status().look);
        // The page asked for the phrase once as it was built; a step of a check doesn't build it.
        long built = calls("recoveryPhrase");

        status(Sync.LOOK_SYNCING, Sync.LINE_RECEIVING, 30, true, 12, 40);
        Sync.notifyProgressForTesting();
        SyncCards.StatusPreference after = page.findPreference("status");
        assertTrue(after == before);
        assertEquals(Sync.LINE_RECEIVING, after.status().line);
        assertEquals(12, after.status().done);
        assertTrue(after.status().first);
        assertTrue(
                after.text(),
                after.text().contains("Getting changes from your other devices · 12 of 40"));
        assertEquals(built, calls("recoveryPhrase"));

        // Off the screen, it hears of nothing.
        mHost.stop();
        status(Sync.LOOK_UP_TO_DATE, Sync.LINE_LAST_SYNCED, Sync.BAR_NONE, false, 0, 0);
        Sync.notifyProgressForTesting();
        assertEquals(Sync.LINE_RECEIVING, after.status().line);
    }

    @Test
    public void theWaysOutAreApartUnderThisDeviceAndEachSaysWhatItDoes() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        androidx.preference.PreferenceCategory thisDevice = page.findPreference("this_device");
        assertEquals(
                mContext.getString(R.string.lb_sync_this_device_heading), thisDevice.getTitle());
        assertEquals(2, thisDevice.getPreferenceCount());
        assertEquals("turn_off", thisDevice.getPreference(0).getKey());
        assertEquals(
                mContext.getString(R.string.lb_sync_turn_off_summary),
                thisDevice.getPreference(0).getSummary());
        assertTrue(thisDevice.getPreference(0).getIcon() != null);
        assertEquals("join_other", thisDevice.getPreference(1).getKey());
        assertTrue(thisDevice.getPreference(1).getIcon() != null);
        // The rows that open a page have icons too; the status card comes first.
        assertTrue(
                page.findPreference("section_" + SyncSettings.SECTION_DEVICES).getIcon() != null);
        assertTrue(page.findPreference("section_" + SyncSettings.SECTION_DATA).getIcon() != null);
        assertEquals("status", page.getPreferenceScreen().getPreference(0).getKey());
    }

    @Test
    public void everyEndOfJoiningButSuccessSaysSomething() {
        assertEquals(R.string.lb_sync_join_waiting, SyncSettings.joinMessage(SyncSettings.JOIN_WAITING));
        assertEquals(R.string.lb_sync_join_expired, SyncSettings.joinMessage(Sync.EXPIRED));
        assertEquals(R.string.lb_sync_join_unreachable, SyncSettings.joinMessage(Sync.UNREACHABLE));
        assertEquals(R.string.lb_sync_join_refused, SyncSettings.joinMessage(Sync.REFUSED));
        assertEquals(R.string.lb_sync_join_wrong_code, SyncSettings.joinMessage(Sync.WRONG_CODE));
        assertEquals(0, SyncSettings.joinMessage(SyncSettings.JOIN_NONE));
        assertEquals(0, SyncSettings.joinMessage(Sync.JOINED));
    }

    @Test
    public void everyEndOfAddingButSuccessSaysSomething() {
        assertEquals(R.string.lb_sync_add_wrong_code, SyncSettings.addMessage(Sync.WRONG_CODE));
        assertEquals(R.string.lb_sync_add_expired, SyncSettings.addMessage(Sync.EXPIRED));
        assertEquals(R.string.lb_sync_add_unreachable, SyncSettings.addMessage(Sync.UNREACHABLE));
        assertEquals(R.string.lb_sync_add_outdated, SyncSettings.addMessage(Sync.OUTDATED));
        assertEquals(R.string.lb_sync_add_failed, SyncSettings.addMessage(Sync.REFUSED));
        assertEquals(0, SyncSettings.addMessage(Sync.ADDED));
        assertEquals(0, SyncSettings.addMessage(SyncSettings.JOIN_NONE));
    }

    @Test
    public void withSyncOnAFailedAddIsSaid() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings.addEnded(Sync.WRONG_CODE);
        SyncSettings page = new SyncSettings();
        page.setArguments(SyncSettings.argsForSection(SyncSettings.SECTION_DEVICES));
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_add_wrong_code),
                page.findPreference("add_result").getSummary());
        assertEquals(
                mContext.getString(R.string.lb_sync_add_device_summary),
                page.findPreference("add").getSummary());
    }

    @Test
    public void openingThePageChecksForDevicesThatJoined() {
        doReturn(Sync.ON).when(mSync).state();
        new SettingsPageHost(new SyncSettings());
        verify(mSync).checkNow();
    }

    @Test
    public void withSyncOffACodeCanBeTyped() {
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_type_code),
                page.findPreference("type_code").getTitle());
    }

    @SuppressWarnings("unchecked")
    @Test
    public void typingACodeJoinsAndAWrongOneIsSaid() {
        doReturn(Sync.OFF).when(mSync).state();
        join("1234 5678");
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(any(), eq("1234 5678"), eq("Pixel"), any(), done.capture());
        assertEquals(SyncSettings.JOIN_WAITING, SyncSettings.joinState());
        // A second code while the first is joining is ignored.
        join("8765 4321");
        verify(mSync, never()).joinWithCode(any(), eq("8765 4321"), anyString(), any(), any());
        done.getValue().onResult(Sync.WRONG_CODE);
        assertEquals(Sync.WRONG_CODE, SyncSettings.joinState());
        assertEquals(1, mChanged);
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_join_wrong_code),
                page.findPreference("join").getSummary());
    }

    @SuppressWarnings("unchecked")
    @Test
    public void joiningPassesWhatHappensToThisPhonesDataThenForgetsIt() {
        doReturn(Sync.OFF).when(mSync).state();
        assertFalse(SyncSettings.replacesOwnCopy());
        SyncSettings.chooseOwnCopy(true);
        join("1234 5678");
        verify(mSync).setReplaceOnJoin(true);
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(any(), eq("1234 5678"), eq("Pixel"), any(), done.capture());
        // A code that didn't work keeps the answer for trying again.
        done.getValue().onResult(Sync.WRONG_CODE);
        assertTrue(SyncSettings.replacesOwnCopy());
        join("1234 5678");
        verify(mSync, times(2)).joinWithCode(any(), eq("1234 5678"), eq("Pixel"), any(), done.capture());
        done.getValue().onResult(Sync.JOINED);
        assertFalse(SyncSettings.replacesOwnCopy());
    }

    @Test
    public void renameHasSaveFilledAndCancelOrRemoveBesideIt() {
        ModalDialogProperties.Controller controller =
                new ModalDialogProperties.Controller() {
                    @Override
                    public void onClick(PropertyModel m, int buttonType) {}

                    @Override
                    public void onDismiss(PropertyModel m, int dismissalCause) {}
                };
        PropertyModel mine =
                SyncSettings.renameDialog(mContext, controller, new View(mContext), true);
        assertEquals(
                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE,
                mine.get(ModalDialogProperties.BUTTON_STYLES));
        assertEquals(
                mContext.getString(R.string.lb_sync_save),
                mine.get(ModalDialogProperties.POSITIVE_BUTTON_TEXT));
        assertEquals(
                mContext.getString(R.string.lb_cancel),
                mine.get(ModalDialogProperties.NEGATIVE_BUTTON_TEXT));
        PropertyModel other =
                SyncSettings.renameDialog(mContext, controller, new View(mContext), false);
        assertEquals(
                mContext.getString(R.string.lb_sync_device_remove),
                other.get(ModalDialogProperties.NEGATIVE_BUTTON_TEXT));
    }

    @SuppressWarnings("unchecked")
    @Test
    public void renamingADeviceShowsTheListAgainOnceItChanged() {
        SyncSettings.rename("d1", "My work laptop", () -> mChanged++);
        ArgumentCaptor<Callback<Boolean>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).renameDevice(eq("d1"), eq("My work laptop"), done.capture());
        done.getValue().onResult(false);
        assertEquals(0, mChanged);
        done.getValue().onResult(true);
        assertEquals(1, mChanged);
    }

    @Test
    public void withSyncOnAnotherGroupCanBeJoined() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_join_other),
                page.findPreference("join_other").getTitle());
    }

    @SuppressWarnings("unchecked")
    private Callback<Integer> joinAndCapture() {
        doReturn(Sync.OFF).when(mSync).state();
        join("1234 5678");
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(any(), eq("1234 5678"), eq("Pixel"), any(), done.capture());
        return done.getValue();
    }

    // This phone's data would go to the group: without the unlock, nothing joins.
    @Test
    public void withoutTheUnlockNothingJoinsOrRestores() {
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings.chooseOwnCopy(true);
        mRefuse = true;
        join("1234 5678");
        assertEquals(false, mUnlocked);
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.joinState());
        restore("words");
        assertEquals(false, mUnlocked);
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.restoreState());
        verify(mSync, never()).setReplaceOnJoin(anyBoolean());
        assertTrue(SyncSettings.replacesOwnCopy());
    }

    // The field stays, with what was typed, until the unlock.
    @Test
    public void theCodesFieldStaysUntilTheUnlock() {
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings page = new SyncSettings();
        DialogActivity activity = host(page);
        page.findPreference("type_code").performClick();
        PropertyModel field =
                titled(activity, mContext.getString(R.string.lb_sync_type_code)).get(0);
        ModalDialogProperties.Controller controller = field.get(ModalDialogProperties.CONTROLLER);
        mRefuse = true;
        controller.onClick(field, ModalDialogProperties.ButtonType.POSITIVE);
        verify(mSync).joinWithCode(eq(activity), anyString(), anyString(), any(), any());
        verify(activity.mDialogs, never()).dismissDialog(any(), anyInt());
        mRefuse = false;
        controller.onClick(field, ModalDialogProperties.ButtonType.POSITIVE);
        verify(activity.mDialogs)
                .dismissDialog(field, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        assertEquals(SyncSettings.JOIN_WAITING, SyncSettings.joinState());
        // And the page says it waits.
        assertEquals(
                mContext.getString(R.string.lb_sync_join_waiting),
                page.findPreference("join").getSummary());
    }

    @Test
    public void joiningWaitsThenEndsJoined() {
        Callback<Integer> done = joinAndCapture();
        assertEquals(SyncSettings.JOIN_WAITING, SyncSettings.joinState());
        done.onResult(Sync.JOINED);
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.joinState());
        assertEquals(1, mChanged);
    }

    @Test
    public void aFailedJoinIsKeptToSay() {
        joinAndCapture().onResult(Sync.EXPIRED);
        assertEquals(Sync.EXPIRED, SyncSettings.joinState());
        assertEquals(1, mChanged);
    }

    @Test
    public void aSecondCodeWhileJoiningIsIgnored() {
        joinAndCapture();
        join("8765 4321");
        verify(mSync, never()).joinWithCode(any(), eq("8765 4321"), anyString(), any(), any());
    }

    @SuppressWarnings("unchecked")
    private SyncSettings shownOnAfter(int result) {
        doReturn(Sync.ON).when(mSync).state();
        join("1234 5678");
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(any(), eq("1234 5678"), eq("Pixel"), any(), done.capture());
        done.getValue().onResult(result);
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        return page;
    }

    @Test
    public void withSyncOnACodeIsRefusedAsThisDeviceSyncs() {
        SyncSettings page = shownOnAfter(Sync.REFUSED);
        assertEquals(
                mContext.getString(R.string.lb_sync_join_on),
                page.findPreference("join").getSummary());
    }

    @Test
    public void aRemovedDeviceCanJoinAgain() {
        doReturn(Sync.REMOVED).when(mSync).state();
        join("1234 5678");
        verify(mSync).joinWithCode(any(), eq("1234 5678"), eq("Pixel"), any(), any());
    }

    @Test
    public void cancelStopsOnlyAJoinInProgress() {
        SyncSettings.cancelJoin();
        verify(mSync, never()).cancelJoin();
        joinAndCapture();
        SyncSettings.cancelJoin();
        verify(mSync).cancelJoin();
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.joinState());
    }

    @Test
    public void everyEndOfRestoringButSuccessSaysSomething() {
        assertEquals(R.string.lb_sync_restoring, SyncSettings.restoreMessage(SyncSettings.JOIN_WAITING));
        assertEquals(
                R.string.lb_sync_restore_not_a_phrase, SyncSettings.restoreMessage(Sync.NOT_A_CODE));
        assertEquals(
                R.string.lb_sync_restore_unreachable, SyncSettings.restoreMessage(Sync.UNREACHABLE));
        assertEquals(R.string.lb_sync_restore_refused, SyncSettings.restoreMessage(Sync.REFUSED));
        assertEquals(0, SyncSettings.restoreMessage(SyncSettings.JOIN_NONE));
        assertEquals(0, SyncSettings.restoreMessage(Sync.JOINED));
    }

    @SuppressWarnings("unchecked")
    private Callback<Integer> restoreAndCapture() {
        restore("words");
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).restore(any(), eq("words"), eq("Pixel"), any(), done.capture());
        return done.getValue();
    }

    @Test
    public void restoringWaitsThenEndsRestored() {
        Callback<Integer> done = restoreAndCapture();
        assertEquals(SyncSettings.JOIN_WAITING, SyncSettings.restoreState());
        done.onResult(Sync.JOINED);
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.restoreState());
        assertEquals(1, mChanged);
    }

    @Test
    public void aFailedRestoreIsKeptToSay() {
        restoreAndCapture().onResult(Sync.NOT_A_CODE);
        assertEquals(Sync.NOT_A_CODE, SyncSettings.restoreState());
        assertEquals(1, mChanged);
    }

    @Test
    public void oneRestoreOrJoinAtATime() {
        restoreAndCapture();
        restore("other");
        verify(mSync, never()).restore(any(), eq("other"), anyString(), any(), any());
        doReturn(Sync.OFF).when(mSync).state();
        join("1234 5678");
        verify(mSync, never()).joinWithCode(any(), anyString(), anyString(), any(), any());
        SyncSettings.cancelRestore();
        verify(mSync).cancelJoin();
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.restoreState());
        SyncSettings.cancelRestore();
        verify(mSync).cancelJoin();
    }

    @Test
    public void whileRestoringThePageSaysSoAndCanCancel() {
        doReturn(Sync.OFF).when(mSync).state();
        restoreAndCapture();
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_restoring),
                page.findPreference("join").getSummary());
        page.findPreference("cancel").performClick();
        verify(mSync).cancelJoin();
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.restoreState());
    }

    @Test
    public void withSyncOffThePhraseCanBeUsedAndAFailureIsSaid() {
        doReturn(Sync.OFF).when(mSync).state();
        restoreAndCapture().onResult(Sync.REFUSED);
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_restore), page.findPreference("use_phrase").getTitle());
        assertEquals(
                mContext.getString(R.string.lb_sync_restore_refused),
                page.findPreference("restore").getSummary());
    }

    @Test
    public void aPhraseIsOfferedOnceSyncIsOnAfterTurningItOnHere() {
        doReturn(Sync.OFF).when(mSync).state();
        assertFalse(SyncSettings.takePhraseOffer());
        SyncSettings.turnOn("Pixel");
        verify(mSync).turnOn("Pixel");
        assertFalse(SyncSettings.takePhraseOffer());
        doReturn(Sync.ON).when(mSync).state();
        assertTrue(SyncSettings.takePhraseOffer());
        assertFalse(SyncSettings.takePhraseOffer());
    }

    @Test
    public void theWordsAreNumberedOneALine() {
        assertEquals("1. abandon\n2. ability\n3. able", SyncSettings.phraseText(new String[] {"abandon", "ability", "able"}));
        assertEquals("", SyncSettings.phraseText(new String[0]));
    }

    @SuppressWarnings("unchecked")
    private SyncSettings shownOnWithPhrase(boolean has) {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        ArgumentCaptor<Callback<String>> answer = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, atLeastOnce()).recoveryPhrase(answer.capture());
        answer.getValue().onResult(has ? "Made on Mac, 24 December 2026" : null);
        return page;
    }

    @Test
    public void withoutAPhraseSyncOnOffersToMakeOne() {
        SyncSettings page = shownOnWithPhrase(false);
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_none),
                page.findPreference("phrase_state").getSummary());
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_none_headline),
                page.findPreference("phrase_state").getTitle());
        assertTrue(page.findPreference("phrase_state").getIcon() != null);
        // A button, filled: the thing to do here.
        SyncCards.ButtonPreference make = page.findPreference("phrase_make");
        assertTrue(make.filled());
        assertTrue(page.findPreference("phrase_remove") == null);
        make.press();
        verify(mSync).makeRecoveryPhrase(any(), any());
    }

    @Test
    @SuppressWarnings("unchecked")
    public void rightAfterTurningSyncOnThePageOffersAPhraseWithNothingToDecline() {
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings.turnOn("Pixel");
        SyncSettings page = shownOnWithPhrase(false);
        ArgumentCaptor<Callback<String>> answer = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, atLeastOnce()).recoveryPhrase(answer.capture());
        answer.getValue().onResult(null);
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_offer),
                page.findPreference("phrase_state").getSummary());
        assertTrue(page.findPreference("phrase_make") != null);
    }

    @Test
    public void withAPhraseSyncOnOffersANewOneOrRemovingIt() {
        SyncSettings page = shownOnWithPhrase(true);
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_set) + "\nMade on Mac, 24 December 2026",
                page.findPreference("phrase_state").getSummary());
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_set_headline),
                page.findPreference("phrase_state").getTitle());
        SyncCards.ButtonPreference renew = page.findPreference("phrase_new");
        SyncCards.ButtonPreference remove = page.findPreference("phrase_remove");
        // Making a new one is the button; removing it, the lesser one, is text.
        assertTrue(renew.filled());
        assertFalse(remove.filled());
        assertTrue(page.findPreference("phrase_make") == null);
    }

    @Test
    public void theLastSyncIsSaidAsLongAgo() {
        long now = 60 * 60 * 1000;
        assertEquals("Not synced yet", SyncSettings.lastSyncedText(mContext, -1, now));
        assertEquals(
                "Last synced just now", SyncSettings.lastSyncedText(mContext, now - 30 * 1000, now));
        String minutes = SyncSettings.lastSyncedText(mContext, now - 5 * 60 * 1000, now);
        assertTrue(minutes, minutes.startsWith("Last synced "));
        assertTrue(minutes, minutes.contains("5"));
    }

    @Test
    public void eachSubPageHasItsSectionsTitle() {
        assertEquals(R.string.lb_sync, SyncSettings.sectionTitle(null));
        assertEquals(
                R.string.lb_sync_devices, SyncSettings.sectionTitle(SyncSettings.SECTION_DEVICES));
        assertEquals(R.string.lb_sync_what, SyncSettings.sectionTitle(SyncSettings.SECTION_DATA));
    }

    @Test
    public void eachKindOfDataHasItsOwnSwitchTitle() {
        assertEquals(R.string.lb_sync_data_bookmarks, SyncSettings.dataTitle(Sync.DATA_BOOKMARKS));
        assertEquals(R.string.lb_sync_data_spaces, SyncSettings.dataTitle(Sync.DATA_SPACES));
        assertEquals(R.string.lb_sync_data_open_tabs, SyncSettings.dataTitle(Sync.DATA_OPEN_TABS));
        assertEquals(R.string.lb_sync_data_settings, SyncSettings.dataTitle(Sync.DATA_SETTINGS));
        assertEquals(R.string.lb_sync_data_addresses, SyncSettings.dataTitle(Sync.DATA_ADDRESSES));
        assertEquals(R.string.lb_sync_data_history, SyncSettings.dataTitle(Sync.DATA_HISTORY));
    }

    @Test
    public void withSyncOnTheSwitchesShowAndTurnEachKindOnOrOff() {
        doReturn(Sync.ON).when(mSync).state();
        doReturn(true).when(mSync).syncs(anyInt());
        doReturn(false).when(mSync).syncs(Sync.DATA_OPEN_TABS);
        doReturn(System.currentTimeMillis()).when(mSync).lastSynced();
        SyncSettings main = new SyncSettings();
        new SettingsPageHost(main);
        SyncCards.StatusPreference card = main.findPreference("status");
        assertTrue(card.text(), card.text().equals("Up to date\nLast synced just now"));
        // The page itself is sync, with the phrase, and a row for each section; not the switches
        // or the devices.
        assertEquals(
                mContext.getString(R.string.lb_sync_devices),
                main.findPreference("section_" + SyncSettings.SECTION_DEVICES).getTitle());
        assertEquals(
                mContext.getString(R.string.lb_sync_what),
                main.findPreference("section_" + SyncSettings.SECTION_DATA).getTitle());
        assertTrue(main.findPreference("phrase") != null);
        assertTrue(main.findPreference("turn_off") != null);
        assertTrue(main.findPreference("join_other") != null);
        assertTrue(main.findPreference("data_" + Sync.DATA_BOOKMARKS) == null);
        assertTrue(main.findPreference("devices") == null);
        assertTrue(main.findPreference("add") == null);
        SyncSettings page = new SyncSettings();
        page.setArguments(SyncSettings.argsForSection(SyncSettings.SECTION_DATA));
        new SettingsPageHost(page);
        assertTrue(page.findPreference("devices") == null);
        assertTrue(page.findPreference("phrase") == null);
        SwitchPreferenceCompat bookmarks = page.findPreference("data_" + Sync.DATA_BOOKMARKS);
        SwitchPreferenceCompat tabs = page.findPreference("data_" + Sync.DATA_OPEN_TABS);
        assertTrue(bookmarks.isChecked());
        assertFalse(tabs.isChecked());
        assertTrue(page.findPreference("data_" + Sync.DATA_SPACES) != null);
        assertTrue(page.findPreference("data_" + Sync.DATA_SETTINGS) != null);
        assertTrue(page.findPreference("data_" + Sync.DATA_ADDRESSES) != null);
        assertTrue(page.findPreference("data_" + Sync.DATA_HISTORY) != null);
        assertTrue(page.findPreference("data_6") == null);
        bookmarks.callChangeListener(false);
        verify(mSync).setSyncs(Sync.DATA_BOOKMARKS, false);
        tabs.callChangeListener(true);
        verify(mSync).setSyncs(Sync.DATA_OPEN_TABS, true);
    }

    @Test
    public void theDeviceIsNamedAsThePhoneNamesItElseByModel() {
        Settings.Global.putString(mContext.getContentResolver(), "device_name", "  My Pixel ");
        assertEquals("My Pixel", SyncSettings.deviceName(mContext));
        Settings.Global.putString(mContext.getContentResolver(), "device_name", " ");
        assertEquals(Build.MODEL, SyncSettings.deviceName(mContext));
    }

    @Test
    @SuppressWarnings("unchecked")
    public void rowsBuiltAgainAreGroupedIntoCardsAgain() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings fragment = new SyncSettings();
        fragment.setArguments(SyncSettings.argsForSection(SyncSettings.SECTION_DEVICES));
        List<PreferenceFragmentCompat> updates = new SettingsPageHost(fragment).updates;
        // Built when made and again when shown: each time Settings hears of it.
        int built = updates.size();
        assertTrue(built > 0);
        assertEquals(fragment, updates.get(0));

        // The devices arrive after the rest, and their rows need cards too.
        ArgumentCaptor<Callback<List<Device>>> devices = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, atLeastOnce()).devices(devices.capture());
        devices.getValue().onResult(List.of(device(true, 1, false, false)));
        assertEquals(built + 1, updates.size());
        assertEquals("Pixel (this device)", fragment.findPreference("device_id").getTitle());
    }

    @Test
    public void backFromReplacingAsksWhatToKeepAgain() {
        doReturn(Sync.OFF).when(mSync).state();
        doReturn(true).when(mSync).asksAboutOwnData();
        SyncSettings page = new SyncSettings();
        DialogActivity activity = host(page);
        page.findPreference("type_code").performClick();
        String question = mContext.getString(R.string.lb_sync_own_copy_title);
        PropertyModel ask = titled(activity, question).get(0);
        RadioGroup choice =
                (RadioGroup) ((LinearLayout) ask.get(ModalDialogProperties.CUSTOM_VIEW)).getChildAt(0);
        choice.check(choice.getChildAt(2).getId()); // Replace it with the group's
        click(ask, ModalDialogProperties.ButtonType.POSITIVE);
        PropertyModel sure =
                titled(activity, mContext.getString(R.string.lb_sync_replace_sure_title)).get(0);
        assertEquals(
                mContext.getString(R.string.lb_back),
                sure.get(ModalDialogProperties.NEGATIVE_BUTTON_TEXT));
        click(sure, ModalDialogProperties.ButtonType.NEGATIVE);
        assertEquals(2, titled(activity, question).size());
        assertFalse(SyncSettings.replacesOwnCopy());
        // Cancel there ends it: no field for the code.
        click(titled(activity, question).get(1), ModalDialogProperties.ButtonType.NEGATIVE);
        assertEquals(0, titled(activity, mContext.getString(R.string.lb_sync_type_code)).size());
    }

    // A4: joining's end shows on the page showing then, not the one that started it.
    @SuppressWarnings("unchecked")
    @Test
    public void aJoinsEndShowsOnThePageShowingThen() {
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings first = new SyncSettings();
        new SettingsPageHost(first);
        join("1234 5678");
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(any(), eq("1234 5678"), eq("Pixel"), any(), done.capture());
        leave(first);
        SyncSettings second = new SyncSettings();
        new SettingsPageHost(second);
        assertEquals(
                mContext.getString(R.string.lb_sync_join_waiting),
                second.findPreference("join").getSummary());
        done.getValue().onResult(Sync.EXPIRED);
        assertEquals(
                mContext.getString(R.string.lb_sync_join_expired),
                second.findPreference("join").getSummary());
    }

    // A6: what joining ended with is said once, not on every later visit.
    @Test
    public void aFinishedJoinIsForgottenOnceThePageIsLeft() {
        joinAndCapture().onResult(Sync.EXPIRED);
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_join_expired),
                page.findPreference("join").getSummary());
        leave(page);
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.joinState());
    }

    @Test
    public void aJoinUnderWayOutlivesThePage() {
        joinAndCapture();
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        leave(page);
        assertEquals(SyncSettings.JOIN_WAITING, SyncSettings.joinState());
    }

    @Test
    public void joiningForgetsAFailedRestore() {
        restoreAndCapture().onResult(Sync.NOT_A_CODE);
        joinAndCapture();
        assertEquals(SyncSettings.JOIN_NONE, SyncSettings.restoreState());
    }

    // A7: typed digits that aren't a code are a code typed wrong.
    @SuppressWarnings("unchecked")
    @Test
    public void typedDigitsThatArentACodeAreAWrongCode() {
        doReturn(Sync.OFF).when(mSync).state();
        join("12");
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(any(), eq("12"), eq("Pixel"), any(), done.capture());
        done.getValue().onResult(Sync.NOT_A_CODE);
        assertEquals(Sync.WRONG_CODE, SyncSettings.joinState());
    }

    // A3: Add a device.
    private SyncSettings devicesPage() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings page = new SyncSettings();
        page.setArguments(SyncSettings.argsForSection(SyncSettings.SECTION_DEVICES));
        return page;
    }

    @SuppressWarnings("unchecked")
    private List<Callback<String>> digitsCallbacks(int times) {
        ArgumentCaptor<Callback<String>> digits = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, times(times)).startAddingDevice(digits.capture(), any(), any());
        return digits.getAllValues();
    }

    /** The digits Add a device's dialog {@code dialog} shows. */
    private static String digitsShown(PropertyModel dialog) {
        LinearLayout body = (LinearLayout) dialog.get(ModalDialogProperties.CUSTOM_VIEW);
        LinearLayout row = (LinearLayout) body.getChildAt(1);
        return ((TextView) row.getChildAt(0)).getText().toString();
    }

    @Test
    public void addingShowsItsCodeAtOnceAndOneAtATime() {
        SyncSettings page = devicesPage();
        DialogActivity activity = host(page);
        page.findPreference("add").performClick();
        String title = mContext.getString(R.string.lb_sync_add_device);
        assertEquals(1, titled(activity, title).size());
        page.findPreference("add").performClick();
        assertEquals(1, titled(activity, title).size());
        digitsCallbacks(1);
    }

    @Test
    public void aCancelledAttemptsCodeIsIgnored() {
        SyncSettings page = devicesPage();
        DialogActivity activity = host(page);
        page.findPreference("add").performClick();
        String title = mContext.getString(R.string.lb_sync_add_device);
        click(titled(activity, title).get(0), ModalDialogProperties.ButtonType.NEGATIVE);
        verify(mSync).cancelAddingDevice();
        page.findPreference("add").performClick();
        PropertyModel second = titled(activity, title).get(1);
        List<Callback<String>> digits = digitsCallbacks(2);
        digits.get(0).onResult("1111 1111");
        assertEquals(mContext.getString(R.string.lb_sync_making_code), digitsShown(second));
        digits.get(1).onResult("2222 2222");
        assertEquals("2222 2222", digitsShown(second));
    }

    @SuppressWarnings("unchecked")
    @Test
    public void leavingThePageStopsAdding() {
        SyncSettings page = devicesPage();
        host(page);
        page.findPreference("add").performClick();
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).startAddingDevice(any(), any(), done.capture());
        leave(page);
        verify(mSync).cancelAddingDevice();
        // A late end touches no page.
        done.getValue().onResult(Sync.EXPIRED);
    }

    // B6: Turn on, on a removed device, forgets the group it was removed from first.
    @Test
    public void aRemovedDeviceForgetsItsGroupBeforeTurningOn() {
        doReturn(Sync.REMOVED).when(mSync).state();
        SyncSettings.turnOn("Pixel");
        InOrder order = inOrder(mSync);
        order.verify(mSync).turnOff();
        order.verify(mSync).turnOn("Pixel");
    }

    // A device whose group went while it was away for over a year says so, and Turn on forgets
    // that group first, as on a removed device.
    @Test
    public void aDeviceWhoseGroupIsGoneSaysSoAndForgetsItBeforeTurningOn() {
        doReturn(Sync.GROUP_GONE).when(mSync).state();
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        assertEquals(
                mContext.getString(R.string.lb_sync_group_gone),
                page.findPreference("group_gone").getSummary());
        assertNull(page.findPreference("removed"));
        SyncSettings.turnOn("Pixel");
        InOrder order = inOrder(mSync);
        order.verify(mSync).turnOff();
        order.verify(mSync).turnOn("Pixel");
    }

    @Test
    public void turningOnFromOffLeavesNothing() {
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings.turnOn("Pixel");
        verify(mSync, never()).turnOff();
    }

    // B7: restoring never replaces this phone's data, whatever a join was told.
    @Test
    public void restoringKeepsThisPhonesData() {
        SyncSettings.chooseOwnCopy(true);
        restore("words");
        InOrder order = inOrder(mSync);
        // As the unlock says yes, which is before the restore begins (sync_android.cc).
        order.verify(mSync).restore(any(), eq("words"), eq("Pixel"), any(), any());
        order.verify(mSync).setReplaceOnJoin(false);
    }

    // B8: making a phrase.
    @SuppressWarnings("unchecked")
    @Test
    public void aPhraseBeingMadeSaysSoAndOneIsMadeAtATime() {
        SyncSettings.makePhrase(mActivity);
        SyncSettings.makePhrase(mActivity);
        ArgumentCaptor<Callback<String[]>> made = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, times(1)).makeRecoveryPhrase(any(), made.capture());
        SyncSettings page = shownOnWithPhrase(false);
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_making),
                page.findPreference("phrase_state").getSummary());
        assertTrue(page.findPreference("phrase_make") == null);
        made.getValue().onResult(new String[0]);
        assertFalse(SyncSettings.makingPhrase());
    }

    /** Makes a phrase, as the page's button does; what is made of it goes to the callback. */
    @SuppressWarnings("unchecked")
    private Callback<String[]> making() {
        SyncSettings.makePhrase(mActivity);
        ArgumentCaptor<Callback<String[]>> made = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).makeRecoveryPhrase(any(), made.capture());
        return made.getValue();
    }

    private int wordsShown(DialogActivity activity) {
        return titled(activity, mContext.getString(R.string.lb_sync_phrase)).size();
    }

    @Test
    public void theWordsShowOnThePageThatShows() {
        doReturn(Sync.ON).when(mSync).state();
        DialogActivity activity = host(new SyncSettings());
        making().onResult(new String[] {"abandon", "ability"});
        assertEquals(1, wordsShown(activity));
        verify(mSync).recoveryPhraseShown();
        // Shown once.
        assertEquals(null, SyncSettings.takePhraseWords());
    }

    // The unlock closed or failed: nothing was made, and nothing is said.
    @Test
    public void withoutTheUnlockThePageIsAsItWas() {
        doReturn(Sync.ON).when(mSync).state();
        DialogActivity activity = host(new SyncSettings());
        making().onResult(null);
        assertFalse(SyncSettings.makingPhrase());
        assertEquals(0, wordsShown(activity));
        verify(mSync, never()).recoveryPhraseShown();
    }

    // The phone's own PIN screen took the page off the screen, and it is back in a moment.
    @Test
    public void wordsWaitAMomentForThePageToComeBack() {
        doReturn(Sync.ON).when(mSync).state();
        DialogActivity activity = host(new SyncSettings());
        Callback<String[]> made = making();
        mHost.pause().stop();
        made.onResult(new String[] {"abandon", "ability"});
        assertEquals(0, wordsShown(activity));
        mHost.start().resume();
        assertEquals(1, wordsShown(activity));
    }

    // With no page for longer, they are behind an unlock of their own.
    @Test
    public void wordsMadeWithNoPageAskForTheUnlockAgain() {
        doReturn(Sync.ON).when(mSync).state();
        DialogActivity activity = host(new SyncSettings());
        Callback<String[]> made = making();
        mHost.pause().stop();
        made.onResult(new String[] {"abandon", "ability"});
        ShadowLooper.idleMainLooper(LockCover.BACK_WITHIN_MS, TimeUnit.MILLISECONDS);
        doReturn(true).when(mSync).hasPendingRecoveryPhrase();
        mHost.start().resume();
        assertEquals(0, wordsShown(activity));
        verify(mSync, never()).recoveryPhraseShown();
    }

    @SuppressWarnings("unchecked")
    @Test
    public void showTheWordsTakesTheUnlock() {
        doReturn(Sync.ON).when(mSync).state();
        doReturn(true).when(mSync).hasPendingRecoveryPhrase();
        SyncSettings page = new SyncSettings();
        DialogActivity activity = host(page);
        answerHasPhrase();
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_ready_headline),
                page.findPreference("phrase_state").getTitle());
        // Its words come first: no new one until they were seen. Removing it needs none of them.
        assertNull(page.findPreference("phrase_new"));
        assertNotNull(page.findPreference("phrase_remove"));
        SyncCards.ButtonPreference show = page.findPreference("phrase_show");
        show.press();
        show.press(); // once at a time
        ArgumentCaptor<Callback<String[]>> words = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).showRecoveryPhrase(eq(activity), words.capture());
        words.getValue().onResult(null);
        assertEquals(0, wordsShown(activity));
        verify(mSync, never()).recoveryPhraseShown();
        show.press();
        verify(mSync, times(2)).showRecoveryPhrase(eq(activity), words.capture());
        words.getValue().onResult(new String[] {"abandon", "ability"});
        assertEquals(1, wordsShown(activity));
        verify(mSync).recoveryPhraseShown();
    }

    // It ended meanwhile, as a device was removed: there are no words to show.
    @SuppressWarnings("unchecked")
    @Test
    public void theWordsOfAPhraseThatEndedArentShown() {
        doReturn(Sync.ON).when(mSync).state();
        doReturn(true).when(mSync).hasPendingRecoveryPhrase();
        SyncSettings page = new SyncSettings();
        DialogActivity activity = host(page);
        answerHasPhrase();
        ((SyncCards.ButtonPreference) page.findPreference("phrase_show")).press();
        ArgumentCaptor<Callback<String[]>> words = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).showRecoveryPhrase(any(), words.capture());
        words.getValue().onResult(new String[0]);
        assertEquals(0, wordsShown(activity));
        verify(mSync, never()).recoveryPhraseShown();
    }

    /** The service answers every page that asked about the group's phrase: it has one. */
    @SuppressWarnings("unchecked")
    private void answerHasPhrase() {
        ArgumentCaptor<Callback<String>> answer = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, atLeastOnce()).recoveryPhrase(answer.capture());
        for (Callback<String> done : answer.getAllValues()) done.onResult("");
    }

    @Test
    public void aDeviceSaysWhereAndWhenItWasAdded() {
        Device other =
                new Device("b", "Pixel", "android", false, -1, false, false, "Added on Mac, 24 May");
        assertEquals(
                "Android · Not synced yet\nAdded on Mac, 24 May",
                SyncSettings.summaryOf(mContext, other, 0));
        Device self =
                new Device("a", "Mac", "android", true, -1, false, false, "Added on Pixel, 1 May");
        assertEquals(
                "Android · Not synced yet\nAdded on Pixel, 1 May",
                SyncSettings.summaryOf(mContext, self, 0));
    }

    @Test
    public void whatANoticeRemovedIsSaidAboveTheDevices() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings page = new SyncSettings();
        page.setArguments(SyncSettings.argsForDevices("The phrase is removed."));
        host(page);
        assertEquals("The phrase is removed.", page.findPreference("note").getSummary());
        SyncSettings plain = devicesPage();
        host(plain);
        assertNull(plain.findPreference("note"));
    }

    // It is about the last removal: the next thing done there takes it away.
    @Test
    public void theNoteGoesOnceADeviceIsAdded() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings page = new SyncSettings();
        page.setArguments(SyncSettings.argsForDevices("The phrase is removed."));
        host(page);
        page.findPreference("add").performClick();
        assertNull(page.findPreference("note"));
    }

    // Whoever sees a picture of the words has them.
    @Test
    public void theWordsAreInNoScreenshot() {
        DialogActivity activity = Robolectric.buildActivity(DialogActivity.class).setup().get();
        View body = new View(activity);
        SyncSettings.keepOffScreenshots(body);
        Dialog dialog = new Dialog(activity);
        dialog.setContentView(body);
        dialog.show();
        ShadowLooper.idleMainLooper(); // which attaches the dialog's views
        WindowManager.LayoutParams settings =
                (WindowManager.LayoutParams) body.getRootView().getLayoutParams();
        assertTrue((settings.flags & WindowManager.LayoutParams.FLAG_SECURE) != 0);
    }

    // Add lets the device in once this one was unlocked: until then the question stays, and goes
    // with its code.
    @SuppressWarnings("unchecked")
    @Test
    public void addStaysUntilTheUnlockOrTheCodesEnd() {
        SyncSettings page = devicesPage();
        DialogActivity activity = host(page);
        page.findPreference("add").performClick();
        ArgumentCaptor<Callback<String[]>> hello = ArgumentCaptor.forClass(Callback.class);
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).startAddingDevice(any(), hello.capture(), done.capture());
        hello.getValue().onResult(new String[] {"Mac", "macos"});
        PropertyModel question =
                titled(activity, mContext.getString(R.string.lb_sync_add_title, "Mac")).get(0);
        question.get(ModalDialogProperties.CONTROLLER)
                .onClick(question, ModalDialogProperties.ButtonType.POSITIVE);
        ArgumentCaptor<Callback<Boolean>> unlocked = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).approveAddingDevice(eq(activity), unlocked.capture());
        unlocked.getValue().onResult(false);
        verify(activity.mDialogs, never())
                .dismissDialog(question, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        verify(mSync, never()).cancelAddingDevice();
        done.getValue().onResult(Sync.EXPIRED);
        verify(activity.mDialogs)
                .dismissDialog(question, DialogDismissalCause.DISMISSED_BY_NATIVE);
        assertEquals(
                mContext.getString(R.string.lb_sync_add_expired),
                page.findPreference("add_result").getSummary());
    }

    @SuppressWarnings("unchecked")
    @Test
    public void aFailedPhraseIsSaidAndTheServiceHasNothingToForget() {
        SyncSettings.makePhrase(mActivity);
        ArgumentCaptor<Callback<String[]>> made = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).makeRecoveryPhrase(any(), made.capture());
        made.getValue().onResult(new String[0]);
        assertEquals(0, SyncSettings.takePhraseWords().length);
        verify(mSync, never()).recoveryPhraseShown();
        // Said once.
        assertEquals(null, SyncSettings.takePhraseWords());
    }

    @SuppressWarnings("unchecked")
    @Test
    public void aPageSaysThatMakingAPhraseFailed() {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings.makePhrase(mActivity);
        ArgumentCaptor<Callback<String[]>> made = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).makeRecoveryPhrase(any(), made.capture());
        made.getValue().onResult(new String[0]);
        DialogActivity activity = host(new SyncSettings());
        answerHasPhrase();
        assertEquals(1, titled(activity, mContext.getString(R.string.lb_sync_phrase)).size());
    }
}
