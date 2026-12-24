// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.sync;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.clearInvocations;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;

import android.app.Activity;

import org.junit.After;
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

import app.littlebrowser.lb.sync.Sync.Device;

import java.util.ArrayList;
import java.util.List;

/** Sync's Java side: the devices from native arrays, observers, the calls through. */
@RunWith(BaseRobolectricTestRunner.class)
public class SyncTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Sync.Natives mNatives;

    private final List<String> mCalls = new ArrayList<>();
    private final Runnable mFirst = () -> mCalls.add("first");
    private final Runnable mSecond = () -> mCalls.add("second");

    @Before
    public void setUp() {
        Sync.setNativesForTesting(mNatives);
        Sync.resetObserversForTesting();
    }

    @After
    public void tearDown() {
        Sync.resetObserversForTesting();
    }

    // Send to device: the other devices come as id and name pairs; only web pages go.
    @Test
    public void sendTargetsComeInPairsAndOnlyWebPagesGo() {
        List<Sync.SendTarget> targets =
                Sync.sendTargetsOf(new String[] {"a", "Mac", "b", "Pixel", "half"});
        assertEquals(2, targets.size());
        assertEquals("a", targets.get(0).id);
        assertEquals("Mac", targets.get(0).name);
        assertEquals("Pixel", targets.get(1).name);
        assertTrue(Sync.sendTargetsOf(null).isEmpty());
        doReturn(new String[] {"b", "Pixel"}).when(mNatives).sendTargets();
        assertEquals("b", Sync.sendTargets().get(0).id);

        // Only a mirror showing the sent page is its tab.
        assertTrue(Sync.sentPageHasItsTab("https://example.com/a", "https://example.com/a"));
        assertFalse(Sync.sentPageHasItsTab("https://example.org/", "https://example.com/a"));
        assertFalse(Sync.sentPageHasItsTab(null, "https://example.com/a"));

        assertTrue(Sync.canSend("https://example.com/a"));
        assertTrue(Sync.canSend("http://10.0.0.2:8080/"));
        assertFalse(Sync.canSend("chrome-native://newtab/"));
        assertFalse(Sync.canSend("about:blank"));
        assertFalse(Sync.canSend(""));

        Sync.sendTab("b", "https://example.com/a", "A", "s1", "t1");
        Sync.sendTab("b", "chrome://history/", "History", "s1", "");
        verify(mNatives).sendTab("b", "https://example.com/a", "A", "s1", "t1");
        verify(mNatives, times(1)).sendTab(any(), any(), any(), any(), any());
    }

    // The shell that opens sent pages connects the native side once, and lets go of it again,
    // so pages wait on the store while no window can open them.
    @Test
    public void theSentTabsShellConnectsAndOpensWhatArrives() {
        List<String> opened = new ArrayList<>();
        Sync.SentTabsShell shell =
                (from, url, title, spaceId, tabSyncId) ->
                        opened.add(from + " " + url + " " + title + " " + spaceId + " " + tabSyncId);
        // Another test's shell may still be set.
        Sync.setSentTabsShell(null);
        clearInvocations(mNatives);
        Sync.setSentTabsShell(shell);
        Sync.setSentTabsShell(shell);
        verify(mNatives, times(1)).connectSentTabs(true);
        Sync.openSentTab("Mac", "https://a/", "A", "s1", "t1");
        assertEquals(List.of("Mac https://a/ A s1 t1"), opened);
        Sync.setSentTabsShell(null);
        verify(mNatives).connectSentTabs(false);
        Sync.openSentTab("Mac", "https://b/", "B", "s1", "");
        assertEquals(1, opened.size());
    }

    @Test
    public void devicesComeFromTheParallelArrays() {
        List<Device> devices =
                Sync.devicesOf(
                        new String[] {"a", "b"},
                        new String[] {"Mac", "Pixel"},
                        new String[] {"macos", "android"},
                        new long[] {1000, -1},
                        new int[] {1, 2 | 4},
                        new String[] {"", "Added on Mac, 24 December 2026"});
        assertEquals(2, devices.size());
        Device mac = devices.get(0);
        assertEquals("a", mac.id);
        assertEquals("Mac", mac.name);
        assertEquals("macos", mac.platform);
        assertEquals(1000, mac.lastSynced);
        assertTrue(mac.thisDevice);
        assertFalse(mac.inactive);
        assertFalse(mac.wrongClock);
        Device pixel = devices.get(1);
        assertEquals(-1, pixel.lastSynced);
        assertFalse(pixel.thisDevice);
        assertTrue(pixel.inactive);
        assertTrue(pixel.wrongClock);
        assertEquals("", mac.added);
        assertEquals("Added on Mac, 24 December 2026", pixel.added);
    }

    @Test
    public void onDevicesHandsThemToTheCallback() {
        List<List<Device>> got = new ArrayList<>();
        Callback<List<Device>> done = got::add;
        Sync.onDevices(
                done,
                new String[] {"a"},
                new String[] {"Mac"},
                new String[] {"macos"},
                new long[] {5},
                new int[] {0},
                new String[] {""});
        assertEquals(1, got.size());
        assertEquals("Mac", got.get(0).get(0).name);
    }

    @Test
    public void observersHearChangesUntilRemoved() {
        Sync.addObserver(mFirst);
        Sync.addObserver(mSecond);
        Sync.onChanged();
        assertEquals(List.of("first", "second"), mCalls);
        Sync.removeObserver(mFirst);
        Sync.onChanged();
        assertEquals(List.of("first", "second", "second"), mCalls);
        // The native side is asked to observe once, by the first observer ever.
        verify(mNatives, times(1)).observe();
    }

    @Test
    public void progressObserversHearEachStepApartFromChanges() {
        Sync.addProgressObserver(mFirst);
        Sync.addObserver(mSecond);
        Sync.onProgress();
        // A step of a check isn't a change: the page isn't built again for it.
        assertEquals(List.of("first"), mCalls);
        Sync.onChanged();
        assertEquals(List.of("first", "second"), mCalls);
        Sync.removeProgressObserver(mFirst);
        Sync.onProgress();
        assertEquals(List.of("first", "second"), mCalls);
        verify(mNatives, times(1)).observe();
    }

    @Test
    public void observersHearWhatTheShellSays() {
        Sync.addObserver(mFirst);
        Sync.notifyObservers();
        assertEquals(List.of("first"), mCalls);
    }

    @Test
    public void callsGoThroughToNative() {
        Sync.turnOn("Pixel");
        verify(mNatives).turnOn("Pixel");
        Sync.turnOff();
        verify(mNatives).turnOff();
        Sync.removeDevice("b");
        verify(mNatives).removeDevice("b");
        Callback<Boolean> renamed = r -> {};
        Sync.renameDevice("b", "My work laptop", renamed);
        verify(mNatives).renameDevice("b", "My work laptop", renamed);
        Callback<Integer> done = result -> {};
        Sync.cancelJoin();
        verify(mNatives).cancelJoin();
        Sync.checkNow();
        verify(mNatives).checkNow();
        doReturn(true).when(mNatives).asksAboutOwnData();
        assertTrue(Sync.asksAboutOwnData());
        Sync.setReplaceOnJoin(true);
        verify(mNatives).setReplaceOnJoin(true);
        Sync.cancelAddingDevice();
        verify(mNatives).cancelAddingDevice();
        Activity activity = Robolectric.buildActivity(Activity.class).get();
        Callback<Boolean> unlocked = ok -> {};
        Sync.approveAddingDevice(activity, unlocked);
        verify(mNatives).approveAddingDevice(activity, unlocked);
        Sync.startAddingDevice(digits -> {}, hello -> {}, result -> {});
        verify(mNatives).startAddingDevice(any(), any(), any());
        Sync.joinWithCode(activity, "1234 5678", "Pixel", unlocked, done);
        verify(mNatives).joinWithCode(activity, "1234 5678", "Pixel", unlocked, done);
        Callback<List<Device>> devices = list -> {};
        Sync.devices(devices);
        verify(mNatives).devices(devices);
        Sync.state();
        verify(mNatives).state();
        doReturn(new int[] {Sync.LOOK_SYNCING, Sync.LINE_RECEIVING, 30, 1, 12, 40})
                .when(mNatives)
                .status();
        Sync.Status status = Sync.status();
        assertEquals(Sync.LOOK_SYNCING, status.look);
        assertEquals(Sync.LINE_RECEIVING, status.line);
        assertEquals(30, status.percent);
        assertTrue(status.first);
        assertEquals(12, status.done);
        assertEquals(40, status.total);
        Sync.restore(activity, "words", "Pixel", unlocked, done);
        verify(mNatives).restore(activity, "words", "Pixel", unlocked, done);
        Callback<String> phrase = p -> {};
        Sync.recoveryPhrase(phrase);
        verify(mNatives).recoveryPhrase(phrase);
        Callback<String[]> words = w -> {};
        Sync.makeRecoveryPhrase(activity, words);
        verify(mNatives).makeRecoveryPhrase(activity, words);
        Sync.showRecoveryPhrase(activity, words);
        verify(mNatives).showRecoveryPhrase(activity, words);
        doReturn(true).when(mNatives).hasPendingRecoveryPhrase();
        assertTrue(Sync.hasPendingRecoveryPhrase());
        Sync.removeRecoveryPhrase();
        verify(mNatives).removeRecoveryPhrase();
        Sync.recoveryPhraseShown();
        verify(mNatives).recoveryPhraseShown();
        doReturn("macOS").when(mNatives).platformDisplayName("macos");
        assertEquals("macOS", Sync.platformDisplayName("macos"));
        doReturn("macOS · Never").when(mNatives).deviceStatusLine("macos", "Never");
        assertEquals("macOS · Never", Sync.deviceStatusLine("macos", "Never"));
        Callback<Sync.Notice> notice = n -> {};
        Sync.nextNotice(notice);
        verify(mNatives).nextNotice(notice);
        Sync.noticeAnswered();
        verify(mNatives).noticeAnswered();
        Sync.noticePutOff();
        verify(mNatives).noticePutOff();
        Callback<Boolean> answer = yes -> {};
        Sync.isNoticeDue(answer);
        verify(mNatives).isNoticeDue(answer);
        Sync.noticeRemove(answer);
        verify(mNatives).noticeRemove(answer);
        Sync.syncs(Sync.DATA_OPEN_TABS);
        verify(mNatives).syncs(Sync.DATA_OPEN_TABS);
        Sync.setSyncs(Sync.DATA_SETTINGS, false);
        verify(mNatives).setSyncs(Sync.DATA_SETTINGS, false);
        Sync.lastSynced();
        verify(mNatives).lastSynced();
        String[] liveIds = {"t1", ""};
        String[] liveLinks = {"https://a/", "https://b/"};
        String[] wantedIds = {"t1", "t2"};
        String[] wantedLinks = {"https://a/", "https://b/"};
        Sync.matchSyncedTabs(liveIds, liveLinks, wantedIds, wantedLinks);
        verify(mNatives).matchSyncedTabs(liveIds, liveLinks, wantedIds, wantedLinks);
        Sync.sentNoticeTabs("t1", "s1", null, "https://a/");
        verify(mNatives).sentNoticeTabs("t1", "s1", "", "https://a/");
        Sync.sentNoticeTabs("t1", "s1", "https://a/", "https://a/");
        verify(mNatives).sentNoticeTabs("t1", "s1", "https://a/", "https://a/");
        // A group new here has no state here; one known here passes its own.
        Sync.syncedGroupCollapsed(null, false);
        verify(mNatives).syncedGroupCollapsed(false, false, false);
        Sync.syncedGroupCollapsed(true, true);
        verify(mNatives).syncedGroupCollapsed(true, true, true);
    }

    @Test
    public void theKindsOfDataAreTheServicesInItsOrder() {
        // lb/browser/sync/sync_data.h's SyncData.
        assertEquals(0, Sync.DATA_BOOKMARKS);
        assertEquals(1, Sync.DATA_SPACES);
        assertEquals(2, Sync.DATA_OPEN_TABS);
        assertEquals(3, Sync.DATA_SETTINGS);
        assertEquals(4, Sync.DATA_ADDRESSES);
        assertEquals(5, Sync.DATA_HISTORY);
        // The extensions list (6) is desktop only.
        assertEquals(6, Sync.DATA.length);
        for (int i = 0; i < Sync.DATA.length; i++) assertEquals(i, Sync.DATA[i]);
    }

    @Test
    public void pinnedTabSyncReachesTheShellAndConnectsOnce() {
        List<String> calls = new ArrayList<>();
        Sync.PinnedTabsShell shell =
                new Sync.PinnedTabsShell() {
                    @Override
                    public void saveShownSpaces() {
                        calls.add("save");
                    }

                    @Override
                    public void showSyncedTabs(String spaceId) {
                        calls.add("show " + spaceId);
                    }

                    @Override
                    public void followSpace(String spaceId, String newId) {
                        calls.add("follow " + spaceId + " " + newId);
                    }
                };
        Sync.setPinnedTabsShell(null);
        Sync.saveShownSpaces();  // no shell: nothing
        Sync.followSpace("s0", "g0");
        Sync.setPinnedTabsShell(shell);
        Sync.setPinnedTabsShell(shell);
        verify(mNatives, times(1)).connectPinnedTabs();
        Sync.saveShownSpaces();
        Sync.showSyncedTabs("s1");
        Sync.followSpace("s1", "g1");
        assertEquals(List.of("save", "show s1", "follow s1 g1"), calls);
        Sync.setPinnedTabsShell(null);
        Sync.showSyncedTabs("s2");
        assertEquals(3, calls.size());
    }

    @Test
    public void profileSyncReachesTheShellAndConnectsOnce() {
        List<String> calls = new ArrayList<>();
        Sync.ProfilesShell shell =
                new Sync.ProfilesShell() {
                    @Override
                    public String createProfile(String name) {
                        calls.add("create " + name);
                        return "Profile 3";
                    }

                    @Override
                    public boolean deleteProfile(String dir) {
                        calls.add("delete " + dir);
                        return true;
                    }
                };
        Sync.setProfilesShell(null);
        assertEquals("", Sync.createProfile("Work")); // no shell: nothing
        assertFalse(Sync.deleteProfile("Profile 1"));
        Sync.setProfilesShell(shell);
        Sync.setProfilesShell(shell);
        verify(mNatives, times(1)).connectProfiles();
        assertEquals("Profile 3", Sync.createProfile("Work"));
        assertTrue(Sync.deleteProfile("Profile 1"));
        assertEquals(List.of("create Work", "delete Profile 1"), calls);
        Sync.setProfilesShell(null);
    }

    @Test
    public void aNoticeComesWithItsWordsAndNoneAsNull() {
        List<Sync.Notice> notices = new ArrayList<>();
        Sync.onNotice(notices::add, Sync.NOTICE_NONE, "", "", "", new String[0], "");
        assertNull(notices.get(0));
        Sync.onNotice(
                notices::add,
                Sync.NOTICE_DEVICE,
                "Pixel",
                "Pixel was added to sync",
                "It gets everything you sync.",
                new String[0],
                "Pixel is removed.");
        Sync.Notice notice = notices.get(1);
        assertEquals(Sync.NOTICE_DEVICE, notice.kind);
        assertEquals("Pixel", notice.name);
        assertEquals("Pixel was added to sync", notice.title);
        assertEquals("It gets everything you sync.", notice.text);
        assertEquals("Pixel is removed.", notice.removed);
    }
}
