// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.anyString;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.atLeastOnce;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.view.View;

import androidx.preference.PreferenceFragmentCompat;
import androidx.preference.SwitchPreferenceCompat;
import androidx.test.core.app.ApplicationProvider;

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
import org.robolectric.Shadows;

import org.chromium.base.Callback;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.base.test.util.Features.DisableFeatures;
import org.chromium.chrome.browser.flags.ChromeFeatureList;
import org.chromium.chrome.browser.settings.SettingsIntentUtil;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.sync.Sync;
import app.littlebrowser.lb.sync.Sync.Device;

import java.util.List;

/** Settings → Sync: device rows, joining from a scanned code and what its end says. */
@RunWith(BaseRobolectricTestRunner.class)
public class SyncSettingsTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Sync.Natives mSync;

    private final Context mContext = ApplicationProvider.getApplicationContext();
    private int mChanged;

    @Before
    public void setUp() {
        Sync.setNativesForTesting(mSync);
        SyncSettings.resetJoinForTesting();
    }

    @After
    public void tearDown() {
        SyncSettings.resetJoinForTesting();
    }

    private Device device(boolean thisDevice, long lastSynced, boolean inactive, boolean clock) {
        return new Device("id", "Pixel", "android", thisDevice, lastSynced, inactive, clock);
    }

    @Test
    public void platformsAreSaidAsPeopleSayThem() {
        assertEquals("macOS", SyncSettings.platformName("macos"));
        assertEquals("Android", SyncSettings.platformName("android"));
        assertEquals("Windows", SyncSettings.platformName("windows"));
        assertEquals("Linux", SyncSettings.platformName("linux"));
        assertEquals("plan9", SyncSettings.platformName("plan9"));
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

    @Test
    public void everyEndOfJoiningButSuccessSaysSomething() {
        assertEquals(R.string.lb_sync_join_waiting, SyncSettings.joinMessage(SyncSettings.JOIN_WAITING));
        assertEquals(R.string.lb_sync_join_not_a_code, SyncSettings.joinMessage(Sync.NOT_A_CODE));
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
    public void withSyncOffACodeCanBeTypedInsteadOfScanned() {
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
        SyncSettings.joinWithCode("1234 5678", "Pixel", () -> mChanged++);
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(eq("1234 5678"), eq("Pixel"), done.capture());
        assertEquals(SyncSettings.JOIN_WAITING, SyncSettings.joinState());
        // A second code while the first is joining is ignored.
        SyncSettings.joinWithCode("8765 4321", "Pixel", () -> mChanged++);
        verify(mSync, never()).joinWithCode(eq("8765 4321"), anyString(), any());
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
        SyncSettings.joinWithCode("1234 5678", "Pixel", () -> mChanged++);
        verify(mSync).setReplaceOnJoin(true);
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).joinWithCode(eq("1234 5678"), eq("Pixel"), done.capture());
        // A code that didn't work keeps the answer for trying again.
        done.getValue().onResult(Sync.WRONG_CODE);
        assertTrue(SyncSettings.replacesOwnCopy());
        SyncSettings.join("link", "Pixel", () -> mChanged++);
        verify(mSync).join(eq("link"), eq("Pixel"), done.capture());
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
        SyncSettings.join("link", "Pixel", () -> mChanged++);
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).join(eq("link"), eq("Pixel"), done.capture());
        return done.getValue();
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
        SyncSettings.join("other", "Pixel", () -> mChanged++);
        verify(mSync, never()).join(eq("other"), anyString(), any());
    }

    @Test
    public void aDeviceStillLoadingDoesNotUseTheCode() {
        doReturn(Sync.LOADING).when(mSync).state();
        SyncSettings.join("link", "Pixel", () -> mChanged++);
        verify(mSync, never()).join(anyString(), anyString(), any());
        assertEquals(Sync.REFUSED, SyncSettings.joinState());
    }

    @SuppressWarnings("unchecked")
    private SyncSettings shownOnAfter(int result) {
        doReturn(Sync.ON).when(mSync).state();
        SyncSettings.join("link", "Pixel", () -> {});
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).join(eq("link"), eq("Pixel"), done.capture());
        done.getValue().onResult(result);
        SyncSettings page = new SyncSettings();
        new SettingsPageHost(page);
        return page;
    }

    @Test
    public void withSyncOnAScannedCodeIsRefusedAsThisDeviceSyncs() {
        SyncSettings page = shownOnAfter(Sync.REFUSED);
        assertEquals(
                mContext.getString(R.string.lb_sync_join_on),
                page.findPreference("join").getSummary());
    }

    @Test
    public void aRemovedDeviceCanJoinAgain() {
        doReturn(Sync.REMOVED).when(mSync).state();
        SyncSettings.join("link", "Pixel", () -> mChanged++);
        verify(mSync).join(eq("link"), eq("Pixel"), any());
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
        SyncSettings.restore("words", "Pixel", () -> mChanged++);
        ArgumentCaptor<Callback<Integer>> done = ArgumentCaptor.forClass(Callback.class);
        verify(mSync).restore(eq("words"), eq("Pixel"), done.capture());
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
        SyncSettings.restore("other", "Pixel", () -> {});
        verify(mSync, never()).restore(eq("other"), anyString(), any());
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings.join("link", "Pixel", () -> {});
        verify(mSync, never()).join(anyString(), anyString(), any());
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
        ArgumentCaptor<Callback<Boolean>> answer = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, atLeastOnce()).hasRecoveryPhrase(answer.capture());
        answer.getValue().onResult(has);
        return page;
    }

    @Test
    public void withoutAPhraseSyncOnOffersToMakeOne() {
        SyncSettings page = shownOnWithPhrase(false);
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_none),
                page.findPreference("phrase_state").getSummary());
        assertTrue(page.findPreference("phrase_make") != null);
        assertTrue(page.findPreference("phrase_remove") == null);
        page.findPreference("phrase_make").performClick();
        verify(mSync).makeRecoveryPhrase(any());
    }

    @Test
    @SuppressWarnings("unchecked")
    public void rightAfterTurningSyncOnThePageOffersAPhraseWithNothingToDecline() {
        doReturn(Sync.OFF).when(mSync).state();
        SyncSettings.turnOn("Pixel");
        SyncSettings page = shownOnWithPhrase(false);
        ArgumentCaptor<Callback<Boolean>> answer = ArgumentCaptor.forClass(Callback.class);
        verify(mSync, atLeastOnce()).hasRecoveryPhrase(answer.capture());
        answer.getValue().onResult(false);
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_offer),
                page.findPreference("phrase_state").getSummary());
        assertTrue(page.findPreference("phrase_make") != null);
    }

    @Test
    public void withAPhraseSyncOnOffersANewOneOrRemovingIt() {
        SyncSettings page = shownOnWithPhrase(true);
        assertEquals(
                mContext.getString(R.string.lb_sync_phrase_set),
                page.findPreference("phrase_state").getSummary());
        assertTrue(page.findPreference("phrase_new") != null);
        assertTrue(page.findPreference("phrase_remove") != null);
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
        assertEquals("Last synced just now", main.findPreference("last_synced").getSummary());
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
    public void theLinkTravelsInTheArguments() {
        assertEquals("link", SyncSettings.argsFor("link").getString(SyncSettings.EXTRA_LINK));
    }

    @Test
    public void theDeviceIsNamedAsThePhoneNamesItElseByModel() {
        Settings.Global.putString(mContext.getContentResolver(), "device_name", "  My Pixel ");
        assertEquals("My Pixel", SyncSettings.deviceName(mContext));
        Settings.Global.putString(mContext.getContentResolver(), "device_name", " ");
        assertEquals(Build.MODEL, SyncSettings.deviceName(mContext));
    }

    @Test
    @DisableFeatures(ChromeFeatureList.SETTINGS_IN_TAB)
    public void aPairingLinkOpensSyncSettingsWithIt() {
        Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        SyncSettings.openToJoin(activity, Sync.PAIRING_LINK + "code");
        Intent started = Shadows.shadowOf(activity).getNextStartedActivity();
        assertEquals(
                SyncSettings.class.getName(),
                started.getStringExtra(SettingsIntentUtil.EXTRA_SHOW_FRAGMENT));
        Bundle args = started.getBundleExtra(SettingsIntentUtil.EXTRA_SHOW_FRAGMENT_ARGUMENTS);
        assertEquals(Sync.PAIRING_LINK + "code", args.getString(SyncSettings.EXTRA_LINK));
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
}
