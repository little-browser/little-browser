// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.ArgumentMatchers.isNull;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;

import static app.littlebrowser.lb.shell.PinnedPages.observersOf;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Bitmap;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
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
import org.robolectric.shadows.ShadowSystemClock;

import org.chromium.base.ActivityState;
import org.chromium.base.ApplicationStatus;
import org.chromium.base.Callback;
import org.chromium.base.ContextUtils;
import org.chromium.base.IntentUtils;
import org.chromium.base.Token;
import org.chromium.base.TokenJni;
import org.chromium.base.supplier.ObservableSuppliers;
import org.chromium.base.supplier.SettableMonotonicObservableSupplier;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.base.test.RobolectricUtil;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.browsing_data.BrowsingDataType;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.chrome.browser.profiles.ProfileManagerUtils;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabObscuringHandler;
import org.chromium.chrome.browser.tab.TabLaunchType;
import org.chromium.chrome.browser.tab.TabObserver;
import org.chromium.chrome.browser.tab.TabSelectionType;
import org.chromium.chrome.browser.tab_ui.TabContentManager;
import org.chromium.chrome.browser.tabmodel.TabClosureParams;
import org.chromium.chrome.browser.tabmodel.TabCreator;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabModelObserver;
import org.chromium.chrome.browser.tabmodel.TabModelSelector;
import org.chromium.chrome.browser.tabmodel.TabModelSelectorObserver;
import org.chromium.chrome.browser.tabmodel.TabRemover;
import org.chromium.chrome.browser.tabmodel.TabUngrouper;
import org.chromium.chrome.browser.ui.messages.snackbar.Snackbar;
import org.chromium.chrome.browser.ui.messages.snackbar.SnackbarManager;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetController;
import org.chromium.content_public.browser.LoadUrlParams;
import org.chromium.content_public.browser.NavigationHandle;
import org.chromium.content_public.browser.WebContents;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.url.GURL;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest;
import app.littlebrowser.lb.media.AutoPip;
import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.search.Matching;
import app.littlebrowser.lb.search.TabSuggestions;
import app.littlebrowser.lb.spaces.ArchiveStore;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.sync.Sync;
import app.littlebrowser.lb.tabs.PinnedGroups;
import app.littlebrowser.lb.tabs.TabNames;
import app.littlebrowser.lb.tabs.TabPreviews;
import app.littlebrowser.lb.tabs.TabRules;
import app.littlebrowser.lb.tabs.TabRules.CloseOutcome;

import java.io.File;
import java.io.IOException;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;

/**
 * The shell's hooks from Chromium: where no shell runs they leave Chromium alone; with one, the
 * tab switcher becomes the all-tabs view and only the shell's own tab model is intercepted. Then
 * whole windows over fakes: spaces across windows, switching, closing, pinned groups, names.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class LbPhoneShellTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private TabModelSelector mSelector;
    // The page panel's lock asks Chromium's native security state, which tests don't have.
    @Mock private org.chromium.components.security_state.SecurityStateModel.Natives mSecurity;
    @Mock private TabModel mRegular;
    @Mock private TabModel mOther;
    @Mock private TabModel mIncognito;
    @Mock private BottomSheetController mSheets;
    @Mock private ModalDialogManager mDialogs;
    @Mock private Tab mTab;
    @Mock private SpaceStore.Natives mStore;
    @Mock private TabContentManager mThumbnails;
    private Sync.Natives mSync;

    private Activity mActivity;
    // The tasks the shell brought to the front, in order.
    private List<Integer> mMoves;

    // Which tabs each space had by Chromium's ids (SpaceStore.writeWindowTabs) when last flushed.
    private @Nullable Map<String, Map<Integer, String>> mOnDisk;

    @Before
    public void setUp() {
        org.chromium.components.security_state.SecurityStateModelJni.setInstanceForTesting(
                mSecurity);
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        doReturn(mRegular).when(mSelector).getModel(false);
        doReturn(mIncognito).when(mSelector).getModel(true);
        // Chromium hasn't restored its tabs yet: the shell waits for it.
        doReturn(false).when(mSelector).isTabStateInitialized();
        // No spaces saved yet.
        SpaceStore.setNativesForTesting(mStore);
        doReturn(new String[0]).when(mStore).ids();
        doReturn(new String[0]).when(mStore).names();
        doReturn(new String[0]).when(mStore).spaceIcons();
        doReturn(new int[0]).when(mStore).hues();
        doReturn(new String[0]).when(mStore).profiles();
        mProfileNatives = org.mockito.Mockito.mock(Profiles.Natives.class);
        Profiles.setNativesForTesting(mProfileNatives);
        app.littlebrowser.lb.tabs.LoadProgressJni.setInstanceForTesting(
                new LoadProgressLineTest.Rules());
        ProfileManagerUtils.setFlushPersistentDataCallbackForTesting(
                () -> mOnDisk = mFakeStore == null ? null : new HashMap<>(mFakeStore.windowTabs));
        TabPreviews.restartForTesting();
        RemadeWindows.clearForTesting();
        PinnedSleeper.clearForTesting();
        mMoves = new ArrayList<>();
        LbPhoneShell.setWindowMoverForTesting((from, taskId) -> mMoves.add(taskId));
        Sync.Natives sync = mock(Sync.Natives.class);
        mSync = sync;
        // lb-core's tabs::matching: the first free live tab with the id, else the first free one
        // with the link.
        doAnswer(
                        call -> {
                            String[] liveIds = call.getArgument(0);
                            String[] liveLinks = call.getArgument(1);
                            String[] wantedIds = call.getArgument(2);
                            String[] wantedLinks = call.getArgument(3);
                            boolean[] used = new boolean[liveIds.length];
                            int[] match = new int[wantedIds.length];
                            for (int i = 0; i < wantedIds.length; i++) {
                                match[i] = -1;
                                for (int j = 0; j < liveIds.length; j++) {
                                    if (!used[j]
                                            && !wantedIds[i].isEmpty()
                                            && liveIds[j].equals(wantedIds[i])) {
                                        used[j] = true;
                                        match[i] = j;
                                        break;
                                    }
                                }
                            }
                            for (int i = 0; i < wantedIds.length; i++) {
                                for (int j = 0; match[i] < 0 && j < liveIds.length; j++) {
                                    if (!used[j] && liveLinks[j].equals(wantedLinks[i])) {
                                        used[j] = true;
                                        match[i] = j;
                                    }
                                }
                            }
                            return match;
                        })
                .when(sync)
                .matchSyncedTabs(any(), any(), any(), any());
        // lb::SyncedGroupCollapsed: as it is here, or collapsed when new here; never while it
        // holds the shown tab.
        doAnswer(
                        call ->
                                !(boolean) call.getArgument(2)
                                        && (!(boolean) call.getArgument(0)
                                                || (boolean) call.getArgument(1)))
                .when(sync)
                .syncedGroupCollapsed(anyBoolean(), anyBoolean(), anyBoolean());
        // lb::SentTabSpace: the space sent from if here, else the shown one, else the first
        // profile's first space, else the first.
        doAnswer(
                        call -> {
                            String sent = call.getArgument(0);
                            String shown = call.getArgument(1);
                            if (SpaceStore.find(sent) != null) return sent;
                            if (!shown.isEmpty()) return shown;
                            List<SpaceStore.Space> all = SpaceStore.spaces();
                            for (SpaceStore.Space space : all) {
                                if (space.profile.equals("Default")) return space.id;
                            }
                            return all.isEmpty() ? "" : all.get(0).id;
                        })
                .when(sync)
                .sentTabSpace(any(), any());
        // lb::SentNoticeTabs: the tab the page opened in, then the sender's if it shows the page.
        doAnswer(
                        call -> {
                            String openedIn = call.getArgument(0);
                            String sender = call.getArgument(1);
                            String mirror = call.getArgument(2);
                            String url = call.getArgument(3);
                            return !sender.isEmpty()
                                            && !sender.equals(openedIn)
                                            && mirror.equals(url)
                                    ? new String[] {openedIn, sender}
                                    : new String[] {openedIn};
                        })
                .when(sync)
                .sentNoticeTabs(any(), any(), any(), any());
        Sync.setNativesForTesting(sync);
        mArchive = new FakeArchive();
        // The shell's tests give tabs small timestamps to order them: the archive tests turn
        // auto-archive on.
        mArchive.setting = ArchiveStore.NEVER;
        // "Tidy up unused tabs?" was answered: auto-archive runs (the question's tests unask it).
        mArchive.asked = true;
        ArchiveStore.setNativesForTesting(mArchive);
        // Chromium makes random tokens natively; here they count up.
        long[] nextToken = {1};
        TokenJni.setInstanceForTesting(() -> new Token(0x7a, nextToken[0]++));
    }

    private FakeArchive mArchive;

    // The load progress line shows the shown tab's load: a new document's, as far as it has got,
    // and a tab switch shows the new tab's straight away.
    @Test
    public void theLoadProgressLineFollowsTheShownTab() {
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        Tab tab = mock(Tab.class);
        org.chromium.content_public.browser.WebContents contents =
                mock(org.chromium.content_public.browser.WebContents.class);
        doReturn(contents).when(tab).getWebContents();
        doReturn(true).when(contents).shouldShowLoadingUI();
        doReturn(0.4f).when(contents).getLoadProgress();
        doReturn(tab).when(mSelector).getCurrentTab();
        shell.updateLoadProgress(/* shownTabChanged= */ true);
        assertEquals(0.4f, LoadProgressLine.fractionOf(mActivity), 0.001f);

        // A change within the page shows no load.
        doReturn(false).when(contents).shouldShowLoadingUI();
        shell.updateLoadProgress(/* shownTabChanged= */ true);
        assertEquals(0, LoadProgressLine.fractionOf(mActivity), 0);

        // No tab shown: nothing.
        doReturn(null).when(mSelector).getCurrentTab();
        shell.updateLoadProgress(/* shownTabChanged= */ true);
        assertEquals(0, LoadProgressLine.fractionOf(mActivity), 0);

        shell.destroy();
        assertEquals(null, LoadProgressLine.of(mActivity));
    }

    private Profiles.Natives mProfileNatives;

    // Deleting a profile (Settings › Profiles) removes its spaces, and only its, then the profile.
    @Test
    public void deletingAProfileRemovesItsSpacesThenIt() {
        doReturn(new String[] {"a", "b"}).when(mStore).ids();
        doReturn(new String[] {"Personal", "Clients"}).when(mStore).names();
        doReturn(new String[] {"🏠", "📁"}).when(mStore).spaceIcons();
        doReturn(new int[] {220, 30}).when(mStore).hues();
        doReturn(new String[] {"Default", "Profile 1"}).when(mStore).profiles();
        doReturn(true).when(mProfileNatives).canDelete("Profile 1");
        assertTrue(LbPhoneShell.deleteProfile("Profile 1"));
        // The spaces first (the shared rule: lb::RemoveSpacesOfProfile), then the profile.
        org.mockito.InOrder order = org.mockito.Mockito.inOrder(mStore, mProfileNatives);
        order.verify(mStore).removeOfProfile("Profile 1");
        order.verify(mProfileNatives).delete("Profile 1");
    }

    // A profile the rule keeps (the first, or the one whose spaces are all there are) stays.
    @Test
    public void aProfileThatCantBeDeletedStays() {
        assertFalse(LbPhoneShell.deleteProfile("Default"));
        verify(mStore, never()).remove(any());
        verify(mStore, never()).removeOfProfile(any());
        verify(mProfileNatives, never()).delete(any());
    }

    // Profile sync makes a profile as New profile does, and deletes one as Settings does: the
    // first profile, which Android always loads, stays.
    @Test
    public void profileSyncMakesAndDeletesProfiles() {
        doReturn("Profile 2").when(mProfileNatives).create(eq("Work"), any());
        assertEquals("Profile 2", LbPhoneShell.PROFILES_SHELL.createProfile("Work"));
        doReturn(true).when(mProfileNatives).canDelete("Profile 2");
        assertTrue(LbPhoneShell.PROFILES_SHELL.deleteProfile("Profile 2"));
        verify(mStore).removeOfProfile("Profile 2");
        verify(mProfileNatives).delete("Profile 2");
        assertFalse(LbPhoneShell.PROFILES_SHELL.deleteProfile("Default"));
        verify(mProfileNatives, never()).delete("Default");
    }

    // The first window wipes what profiles deleted while loaded left behind.
    @Test
    public void theFirstWindowCleansUpDeletedProfiles() {
        Profiles.resetCleanUpForTesting();
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        verify(mProfileNatives).cleanUpDeleted();
        if (shell != null) shell.destroy();
    }

    // The shell watches the bottom sheet, so home steps aside while one is open, and stops with
    // the window.
    @Test
    public void theShellWatchesTheBottomSheet() {
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        org.mockito.ArgumentCaptor<
                        org.chromium.components.browser_ui.bottomsheet.BottomSheetObserver>
                observer =
                        org.mockito.ArgumentCaptor.forClass(
                                org.chromium.components.browser_ui.bottomsheet.BottomSheetObserver
                                        .class);
        verify(mSheets).addObserver(observer.capture());
        // Opening and closing a sheet without home up is harmless.
        observer.getValue().onSheetOpened(0);
        observer.getValue().onSheetClosed(0);
        shell.destroy();
        verify(mSheets).removeObserver(observer.getValue());
    }

    // A home made while a sheet is already open shows under it and leaves Back to it: the sheet's
    // listener only tells a home that exists when the sheet opens.
    @Test
    public void aHomeMadeUnderAnOpenSheetLeavesItBack() {
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        org.mockito.ArgumentCaptor<
                        org.chromium.components.browser_ui.bottomsheet.BottomSheetObserver>
                observer =
                        org.mockito.ArgumentCaptor.forClass(
                                org.chromium.components.browser_ui.bottomsheet.BottomSheetObserver
                                        .class);
        verify(mSheets).addObserver(observer.capture());
        doReturn(true).when(mSheets).isSheetOpen();
        assertTrue(LbPhoneShell.showAllTabs(mActivity));
        AllTabsView home = shell.homeForTesting();
        assertNotNull(home);
        assertEquals(View.VISIBLE, home.viewForTesting().getVisibility());
        assertFalse(home.takesBackForTesting());
        observer.getValue().onSheetClosed(0);
        assertTrue(home.takesBackForTesting());
        shell.destroy();
    }

    // The spaces sheet's Incognito tabs row shows their page of home, even with none open: it
    // says nothing is saved and offers a new incognito tab.
    @Test
    public void theIncognitoRowShowsTheirPageEvenEmpty() {
        doReturn(0).when(mIncognito).getCount();
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        shell.openIncognitoTabs();
        AllTabsView home = shell.homeForTesting();
        assertNotNull(home);
        assertTrue(home.isShown());
        assertTrue(home.isIncognito());
        // No new incognito tab: the page offers one.
        verify(mIncognito, never()).getTabCreator();
        // A space picked from the sheet, even the one already shown: home shows its page.
        shell.showSpace("a");
        verify(mSelector, org.mockito.Mockito.atLeastOnce()).selectModel(false);
        assertTrue(home.isShown());
        assertFalse(home.isIncognito());
        home.dismiss();
        shell.destroy();
    }

    // Home for a new tab hides Chromium's new tab page under it, and shows it again after.
    @Test
    public void theNewTabPageUnderHomeIsHidden() {
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        Tab tab = org.mockito.Mockito.mock(Tab.class);
        org.chromium.chrome.browser.ui.native_page.NativePage page =
                org.mockito.Mockito.mock(org.chromium.chrome.browser.ui.native_page.NativePage.class);
        View view = new View(mActivity);
        doReturn(view).when(page).getView();
        doReturn(page).when(tab).getNativePage();
        doReturn(tab).when(mSelector).getCurrentTab();
        shell.setNewTabPageHidden(true);
        assertEquals(View.INVISIBLE, view.getVisibility());
        shell.setNewTabPageHidden(false);
        assertEquals(View.VISIBLE, view.getVisibility());
        // A page, not Chromium's: nothing to hide.
        doReturn(null).when(tab).getNativePage();
        shell.setNewTabPageHidden(true);
        shell.destroy();
    }

    // Home's pages are the spaces in order: a reorder (the sheet, Settings) shows there at once.
    @Test
    public void homeFollowsTheSpacesOrder() {
        doReturn(new String[] {"a", "b"}).when(mStore).ids();
        doReturn(new String[] {"Personal", "Work"}).when(mStore).names();
        doReturn(new String[] {"🏠", "💼"}).when(mStore).spaceIcons();
        doReturn(new int[] {220, 30}).when(mStore).hues();
        doReturn(new String[] {"Default", "Default"}).when(mStore).profiles();
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        assertTrue(LbPhoneShell.showAllTabs(mActivity));
        AllTabsView home = shell.homeForTesting();
        assertEquals(Arrays.asList("a", "b"), home.spaceIdsForTesting());
        doReturn(new String[] {"b", "a"}).when(mStore).ids();
        doReturn(new String[] {"Work", "Personal"}).when(mStore).names();
        doReturn(new String[] {"💼", "🏠"}).when(mStore).spaceIcons();
        doReturn(new int[] {30, 220}).when(mStore).hues();
        LbPhoneShell.changedEverywhere();
        assertEquals(Arrays.asList("b", "a"), home.spaceIdsForTesting());
        shell.destroy();
    }

    // Settings act through their profile's window, or another one open; none when none is.
    @Test
    public void settingsFindTheirProfilesWindow() {
        assertEquals(null, LbPhoneShell.forProfile("Default"));
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        assertEquals(shell, LbPhoneShell.forProfile(shell.windowProfile()));
        assertEquals(shell, LbPhoneShell.forProfile("Profile 9"));
        shell.destroy();
        assertEquals(null, LbPhoneShell.forProfile("Default"));
    }

    @Test
    public void withoutAShellChromiumKeepsItsOwnBehaviour() {
        Activity other = Robolectric.buildActivity(Activity.class).setup().get();
        assertFalse(LbPhoneShell.showAllTabs(other));
        assertFalse(LbPhoneShell.showAllTabs(null));
        assertFalse(LbPhoneShell.onSpaceButton(other));
        assertFalse(
                LbPhoneShell.interceptClose(
                        mOther, TabClosureParams.closeTab(mTab).build(), true));
    }

    @Test
    public void aShellObservesItsTabModelAndShowsAllTabs() {
        LbPhoneShell shell = LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        assertNotNull(shell);
        verify(mRegular).addObserver(any());
        verify(mSelector).addObserver(any());
        assertTrue(LbPhoneShell.showAllTabs(mActivity));
        // Before Chromium restored its tabs, the space button does nothing yet.
        assertFalse(LbPhoneShell.onSpaceButton(mActivity));
        // Another model's closes (incognito) are Chromium's.
        assertFalse(
                LbPhoneShell.interceptClose(
                        mOther, TabClosureParams.closeTab(mTab).build(), true));
        shell.destroy();
        assertFalse(LbPhoneShell.showAllTabs(mActivity));
    }

    // Closes that aren't the user closing these tabs are Chromium's: close all, or no dialog
    // allowed (the browser closing tabs itself).
    @Test
    public void onlyTabsTheUserClosesAreIntercepted() {
        LbPhoneShell shell = LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        assertFalse(
                LbPhoneShell.interceptClose(
                        mRegular, TabClosureParams.closeTab(mTab).build(), false));
        assertFalse(
                LbPhoneShell.interceptClose(
                        mRegular, TabClosureParams.closeAllTabs().build(), true));
        shell.destroy();
    }

    // The shell takes its menu's items only where it runs; Pin pins the shown tab.
    @Test
    public void menuItemsActOnTheShownTab() {
        Activity other = Robolectric.buildActivity(Activity.class).setup().get();
        assertFalse(LbPhoneShell.onMenuItem(other, R.id.lb_menu_pin));
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        // Chromium's own items stay Chromium's.
        assertFalse(LbPhoneShell.onMenuItem(mActivity, android.R.id.home));
        doReturn(mTab).when(mSelector).getCurrentTab();
        doReturn(7).when(mTab).getId();
        doReturn(mTab).when(mRegular).getTabById(7);
        assertTrue(LbPhoneShell.onMenuItem(mActivity, R.id.lb_menu_pin));
        verify(mRegular).pinTab(7, false);
        doReturn(true).when(mTab).getIsPinned();
        assertTrue(LbPhoneShell.onMenuItem(mActivity, R.id.lb_menu_pin));
        verify(mRegular).unpinTab(7);
        shell.destroy();
    }

    // ------------------------------------------------------------------ windows over fakes
    //
    // The tests below drive whole shells: each Window is a browser window with a tab model kept
    // in a list, its spaces and saved tabs in FakeStore, and lb-core's rules faked as far as the
    // shell's decisions need them.

    /**
     * Local State's archive and auto-archive setting, in memory, with lb-core's rules as far as
     * the shell's tests need them: a week's setting, groups whole.
     */
    static final class FakeArchive implements ArchiveStore.Natives {
        static final long DAY_MS = 24L * 60 * 60 * 1000;
        // Newest first.
        final List<ArchiveStore.Entry> entries = new ArrayList<>();
        final List<String> savedSpacesArchived = new ArrayList<>();
        final List<String> savedSpacesArchivedNow = new ArrayList<>();
        final Set<WebContents> audible = new HashSet<>();
        final Set<WebContents> asksBeforeLeaving = new HashSet<>();
        // Each space's profile, for ArchiveOfProfile; a space not here is no longer there.
        final Map<String, String> spaceProfiles = new HashMap<>();
        // The profile an entry was kept with, by its id, where one is known.
        final Map<String, String> keptWith = new HashMap<>();
        int setting = ArchiveStore.WEEK;
        boolean asked;
        private int mNextRow = 100;
        private int mNextId;

        ArchiveStore.Entry put(String id, String url, String space, String group, int row) {
            ArchiveStore.Entry entry = new ArchiveStore.Entry();
            entry.id = id;
            entry.url = url;
            entry.title = "Title " + url;
            entry.displayTitle = entry.title;
            entry.space = space;
            entry.groupId = group;
            entry.groupTitle = group.isEmpty() ? "" : "Trip";
            entry.row = row;
            entries.add(entry);
            return entry;
        }

        List<String> archivedUrls() {
            List<String> urls = new ArrayList<>();
            for (ArchiveStore.Entry entry : entries) urls.add(entry.url);
            return urls;
        }

        private static boolean[] wholeGroups(String[] groups, boolean[] goes) {
            boolean[] out = new boolean[groups.length];
            for (int i = 0; i < groups.length; i++) {
                out[i] = goes[i];
                if (groups[i].isEmpty()) continue;
                for (int j = 0; j < groups.length; j++) {
                    if (groups[j].equals(groups[i]) && !goes[j]) out[i] = false;
                }
            }
            return out;
        }

        private String[] strings(java.util.function.Function<ArchiveStore.Entry, String> f) {
            String[] out = new String[entries.size()];
            for (int i = 0; i < out.length; i++) out[i] = f.apply(entries.get(i));
            return out;
        }

        private int[] ints(java.util.function.ToIntFunction<ArchiveStore.Entry> f) {
            int[] out = new int[entries.size()];
            for (int i = 0; i < out.length; i++) out[i] = f.applyAsInt(entries.get(i));
            return out;
        }

        @Override public int setting() { return setting; }
        @Override public void setSetting(int value) { setting = value; }
        @Override public boolean shouldAsk() { return !asked; }
        @Override public void markAsked() { asked = true; }
        @Override public void observe() {}
        @Override public String[] ids(long nowMs) { return strings(e -> e.id); }
        @Override public String[] urls(long nowMs) { return strings(e -> e.url); }
        @Override public String[] titles(long nowMs) { return strings(e -> e.title); }
        @Override public String[] names(long nowMs) { return strings(e -> e.name); }
        @Override public String[] displayTitles(long nowMs) { return strings(e -> e.displayTitle); }
        @Override public String[] spaces(long nowMs) { return strings(e -> e.space); }
        @Override public String[] groupIds(long nowMs) { return strings(e -> e.groupId); }
        @Override public String[] groupTitles(long nowMs) { return strings(e -> e.groupTitle); }
        @Override public int[] groupColors(long nowMs) { return ints(e -> e.groupColor); }
        @Override public int[] rows(long nowMs) { return ints(e -> e.row); }
        @Override public int[] daysAgo(long nowMs) { return ints(e -> e.daysAgo); }

        // lb::ArchiveOfProfile: by its space's profile, or the one it was kept with once the space
        // is gone; one of neither is listed in every profile.
        @Override
        public String[] idsOfProfile(long nowMs, String profile) {
            List<String> ids = new ArrayList<>();
            for (ArchiveStore.Entry entry : entries) {
                String owner =
                        spaceProfiles.getOrDefault(entry.space, keptWith.get(entry.id));
                if (owner == null || owner.equals(profile)) ids.add(entry.id);
            }
            return ids.toArray(new String[0]);
        }

        @Override
        public long[] archivedMs(long nowMs) {
            long[] out = new long[entries.size()];
            for (int i = 0; i < out.length; i++) out[i] = entries.get(i).archivedMs;
            return out;
        }

        @Override
        public boolean[] toArchive(String[] groups, long[] lastUsedMs, boolean[] inUse) {
            long now = System.currentTimeMillis();
            boolean[] goes = new boolean[groups.length];
            for (int i = 0; i < goes.length; i++) {
                goes[i] =
                        setting != ArchiveStore.NEVER
                                && !inUse[i]
                                && lastUsedMs[i] != 0
                                && now - lastUsedMs[i] > 7 * DAY_MS;
            }
            return wholeGroups(groups, goes);
        }

        @Override
        public boolean[] toArchiveNow(String[] groups, boolean[] inUse) {
            boolean[] goes = new boolean[groups.length];
            for (int i = 0; i < goes.length; i++) goes[i] = !inUse[i];
            return wholeGroups(groups, goes);
        }

        @Override
        public void add(
                String spaceId,
                String profile,
                String[] urls,
                String[] titles,
                String[] names,
                String[] groupIds,
                String[] groupTitles,
                int[] groupColors,
                String[] syncIds) {
            Map<String, Integer> groupRows = new HashMap<>();
            List<ArchiveStore.Entry> added = new ArrayList<>();
            for (int i = 0; i < urls.length; i++) {
                ArchiveStore.Entry entry = new ArchiveStore.Entry();
                entry.id = syncIds[i].isEmpty() ? "arc" + mNextId++ : syncIds[i];
                entry.url = urls[i];
                entry.title = titles[i];
                entry.name = names[i];
                entry.displayTitle = names[i].isEmpty() ? titles[i] : names[i];
                entry.space = spaceId;
                entry.groupId = groupIds[i];
                entry.groupTitle = groupTitles[i];
                entry.groupColor = groupColors[i];
                entry.row =
                        groupIds[i].isEmpty()
                                ? mNextRow++
                                : groupRows.computeIfAbsent(groupIds[i], k -> mNextRow++);
                keptWith.put(entry.id, profile);
                added.add(entry);
            }
            entries.addAll(0, added);
            ArchiveStore.onChanged();
        }

        // As Local State's observer does: each edit tells whoever watches the archive.
        // lb::RestoredTabsOf: a new sync id each, one new group id for each group.
        @Override
        public String[] restoredIds(String[] groupIds) {
            Map<String, String> groups = new HashMap<>();
            String[] ids = new String[groupIds.length * 2];
            for (int i = 0; i < groupIds.length; i++) {
                // A sync id, as lb::RestoredTabsOf makes one: a random lower-case UUID.
                ids[2 * i] = new UUID(0x5e5e, mNextId++).toString();
                ids[2 * i + 1] =
                        groupIds[i].isEmpty()
                                ? ""
                                : groups.computeIfAbsent(
                                        groupIds[i], k -> new Token(0x6e6e, mNextId++).toString());
            }
            return ids;
        }

        @Override
        public void remove(String[] ids) {
            List<String> gone = Arrays.asList(ids);
            entries.removeIf(e -> gone.contains(e.id));
            ArchiveStore.onChanged();
        }

        @Override
        public void clear() {
            entries.clear();
            ArchiveStore.onChanged();
        }

        // How many of a space's saved tabs go; none unless a test says.
        java.util.function.ToIntFunction<String> archiveSaved = id -> 0;

        @Override
        public int archiveSavedTabs(String spaceId) {
            savedSpacesArchived.add(spaceId);
            return archiveSaved.applyAsInt(spaceId);
        }

        @Override
        public int archiveSavedTabsNow(String spaceId) {
            savedSpacesArchivedNow.add(spaceId);
            return archiveSaved.applyAsInt(spaceId);
        }

        // lb::TodayTabInUse: shown, playing audio, or a page that may ask before it is left.
        @Override
        public boolean todayTabInUse(WebContents contents, boolean shown) {
            if (shown) return true;
            return contents != null
                    && (audible.contains(contents) || asksBeforeLeaving.contains(contents));
        }
    }

    /** Local State's spaces and their saved tabs, in memory. */
    static final class FakeStore implements SpaceStore.Natives {
        final List<SpaceStore.Space> spaces = new ArrayList<>();
        final Map<String, List<SpaceStore.SavedTab>> tabs = new HashMap<>();
        int created;

        @Override
        public void observe() {}

        void add(String id, String profile) {
            spaces.add(new SpaceStore.Space(id, id.toUpperCase(), "•", 0, profile));
        }

        List<SpaceStore.SavedTab> of(String id) {
            return tabs.computeIfAbsent(id, k -> new ArrayList<>());
        }

        List<String> urls(String id) {
            List<String> urls = new ArrayList<>();
            for (SpaceStore.SavedTab tab : of(id)) urls.add(tab.url);
            return urls;
        }

        boolean has(String id) {
            for (SpaceStore.Space space : spaces) {
                if (space.id.equals(id)) return true;
            }
            return false;
        }

        private String[] strings(java.util.function.Function<SpaceStore.Space, String> f) {
            String[] out = new String[spaces.size()];
            for (int i = 0; i < out.length; i++) out[i] = f.apply(spaces.get(i));
            return out;
        }

        private String[] tabStrings(
                String id, java.util.function.Function<SpaceStore.SavedTab, String> f) {
            List<SpaceStore.SavedTab> list = of(id);
            String[] out = new String[list.size()];
            for (int i = 0; i < out.length; i++) out[i] = f.apply(list.get(i));
            return out;
        }

        private boolean[] tabFlags(
                String id, java.util.function.Predicate<SpaceStore.SavedTab> f) {
            List<SpaceStore.SavedTab> list = of(id);
            boolean[] out = new boolean[list.size()];
            for (int i = 0; i < out.length; i++) out[i] = f.test(list.get(i));
            return out;
        }

        private void replace(String id, java.util.function.Function<SpaceStore.Space, SpaceStore.Space> f) {
            for (int i = 0; i < spaces.size(); i++) {
                if (spaces.get(i).id.equals(id)) spaces.set(i, f.apply(spaces.get(i)));
            }
        }

        @Override public String[] ids() { return strings(s -> s.id); }
        @Override public String[] names() { return strings(s -> s.name); }
        @Override public String[] spaceIcons() { return strings(s -> s.icon); }
        @Override public String[] profiles() { return strings(s -> s.profile); }

        @Override
        public int[] hues() {
            int[] out = new int[spaces.size()];
            for (int i = 0; i < out.length; i++) out[i] = spaces.get(i).hue;
            return out;
        }

        @Override
        public String create(String name, String icon, int hue, String profile) {
            String id = "new" + (++created);
            spaces.add(new SpaceStore.Space(id, name, icon, hue, profile));
            return id;
        }

        @Override
        public void setName(String id, String name) {
            replace(id, s -> new SpaceStore.Space(s.id, name, s.icon, s.hue, s.profile));
        }

        @Override
        public void setIcon(String id, String icon) {
            replace(id, s -> new SpaceStore.Space(s.id, s.name, icon, s.hue, s.profile));
        }

        @Override
        public void setHue(String id, int hue) {
            replace(id, s -> new SpaceStore.Space(s.id, s.name, s.icon, hue, s.profile));
        }

        @Override
        public void setProfile(String id, String profile) {
            replace(id, s -> new SpaceStore.Space(s.id, s.name, s.icon, s.hue, profile));
        }

        @Override
        public void remove(String id) {
            spaces.removeIf(s -> s.id.equals(id));
            tabs.remove(id);
        }

        @Override
        public void removeOfProfile(String dir) {
            for (SpaceStore.Space space : new ArrayList<>(spaces)) {
                if (space.profile.equals(dir)) remove(space.id);
            }
        }

        @Override
        public void move(String id, int index) {
            for (int i = 0; i < spaces.size(); i++) {
                if (spaces.get(i).id.equals(id)) {
                    SpaceStore.Space space = spaces.remove(i);
                    spaces.add(Math.min(index, spaces.size()), space);
                    return;
                }
            }
        }

        @Override
        public int dropIndex(int[] centres, int from, int pointer) {
            int index = 0;
            for (int i = 0; i < centres.length; i++) {
                if (i != from && centres[i] < pointer) index++;
            }
            return index;
        }

        @Override public String[] tabUrls(String id) { return tabStrings(id, t -> t.url); }
        @Override public String[] tabTitles(String id) { return tabStrings(id, t -> t.title); }
        @Override public boolean[] tabPinned(String id) { return tabFlags(id, t -> t.pinned); }
        @Override public boolean[] tabActive(String id) { return tabFlags(id, t -> t.active); }
        @Override public String[] tabGroupIds(String id) { return tabStrings(id, t -> t.groupId); }

        @Override
        public String[] tabGroupTitles(String id) {
            return tabStrings(id, t -> t.groupTitle);
        }

        @Override
        public int[] tabGroupColors(String id) {
            List<SpaceStore.SavedTab> list = of(id);
            int[] out = new int[list.size()];
            for (int i = 0; i < out.length; i++) out[i] = list.get(i).groupColor;
            return out;
        }

        @Override
        public boolean[] tabGroupCollapsed(String id) {
            return tabFlags(id, t -> t.groupCollapsed);
        }

        @Override public String[] tabNames(String id) { return tabStrings(id, t -> t.name); }

        @Override
        public String[] tabPinnedUrls(String id) {
            return tabStrings(id, t -> t.pinnedUrl);
        }

        @Override
        public boolean[] tabWakesAtLink(String id) {
            return tabFlags(id, t -> t.wakesAtLink);
        }

        @Override
        public String[] tabPinnedTitles(String id) {
            return tabStrings(id, t -> t.pinnedTitle);
        }

        @Override
        public String[] tabSyncIds(String id) {
            return tabStrings(id, t -> t.syncId);
        }

        @Override
        public long[] tabLastUsed(String id) {
            List<SpaceStore.SavedTab> list = of(id);
            long[] out = new long[list.size()];
            for (int i = 0; i < out.length; i++) out[i] = list.get(i).lastUsedMs;
            return out;
        }

        // lb-core's today::needs_new_ids: none, or an earlier tab's.
        @Override
        public boolean[] needsNewSyncIds(String[] ids) {
            boolean[] needs = new boolean[ids.length];
            Set<String> seen = new HashSet<>();
            for (int i = 0; i < ids.length; i++) needs[i] = ids[i].isEmpty() || !seen.add(ids[i]);
            return needs;
        }

        @Override
        public void writeTabs(
                String id,
                String[] urls,
                String[] titles,
                boolean[] pinned,
                boolean[] active,
                String[] groupIds,
                String[] groupTitles,
                int[] groupColors,
                boolean[] groupCollapsed,
                String[] names,
                String[] pinnedUrls,
                boolean[] wakesAtLink,
                String[] pinnedTitles,
                String[] syncIds,
                long[] lastUsed) {
            List<SpaceStore.SavedTab> list = new ArrayList<>();
            for (int i = 0; i < urls.length; i++) {
                SpaceStore.SavedTab tab = new SpaceStore.SavedTab(urls[i], titles[i], pinned[i]);
                tab.active = active[i];
                tab.groupId = groupIds[i];
                tab.groupTitle = groupTitles[i];
                tab.groupColor = groupColors[i];
                tab.groupCollapsed = groupCollapsed[i];
                tab.name = names[i];
                tab.pinnedUrl = pinnedUrls[i];
                tab.wakesAtLink = wakesAtLink[i];
                tab.pinnedTitle = pinnedTitles[i];
                tab.syncId = syncIds[i];
                tab.lastUsedMs = lastUsed[i];
                list.add(tab);
            }
            tabs.put(id, list);
        }

        // lb::MoveIntoSavedTabs: each after the tabs of its kind, the first the space's shown tab.
        @Override
        public void moveTabsIn(
                String id,
                String[] urls,
                String[] titles,
                boolean[] pinned,
                boolean[] active,
                String[] groupIds,
                String[] groupTitles,
                int[] groupColors,
                boolean[] groupCollapsed,
                String[] names,
                String[] pinnedUrls,
                boolean[] wakesAtLink,
                String[] pinnedTitles,
                String[] syncIds,
                long[] lastUsed) {
            List<SpaceStore.SavedTab> existing = tabs.get(id);
            writeTabs(id, urls, titles, pinned, active, groupIds, groupTitles, groupColors,
                    groupCollapsed, names, pinnedUrls, wakesAtLink, pinnedTitles, syncIds,
                    lastUsed);
            List<SpaceStore.SavedTab> added = tabs.get(id);
            List<SpaceStore.SavedTab> list =
                    new ArrayList<>(existing == null ? new ArrayList<>() : existing);
            if (!added.isEmpty()) {
                for (SpaceStore.SavedTab tab : list) tab.active = false;
            }
            for (int i = 0; i < added.size(); i++) {
                SpaceStore.SavedTab tab = added.get(i);
                tab.active = i == 0;
                int at = list.size();
                if (tab.pinned) {
                    at = 0;
                    while (at < list.size() && list.get(at).pinned) at++;
                }
                list.add(at, tab);
            }
            tabs.put(id, list);
        }

        final Map<String, Map<Integer, String>> windowTabs = new HashMap<>();

        @Override
        public void writeWindowTabs(String id, int[] tabIds, String[] syncIds) {
            Map<Integer, String> tabs = new HashMap<>();
            for (int i = 0; i < tabIds.length; i++) tabs.put(tabIds[i], syncIds[i]);
            windowTabs.put(id, tabs);
        }

        @Override
        public String windowTabSyncId(String id, int tabId) {
            return windowTabs.getOrDefault(id, Map.of()).getOrDefault(tabId, "");
        }

        @Override
        public boolean hasWindowTabs(String id) {
            return !windowTabs.getOrDefault(id, Map.of()).isEmpty();
        }

        @Override
        public boolean isBlankUrl(String url) {
            return url.startsWith("chrome-native://newtab");
        }

        @Override public String nextName() { return "Space"; }
        @Override public String nextProfileName(String[] names) { return "Profile"; }
        @Override public String nextIcon() { return "•"; }
        @Override public int nextHue() { return 0; }
        @Override public String[] offeredIcons() { return new String[0]; }
        @Override public String[] colourNames() { return new String[0]; }
        @Override public int[] colourHues() { return new int[0]; }
        @Override public int nearestColour(int hue) { return 0; }
        @Override public int tint(int hue) { return 0; }
    }

    /** lb-core's tab names, as far as the shell's tests need them. */
    static final class FakeTabNames implements TabNames.Natives {
        @Override
        public String titleToShow(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle,
                String pageTitle, boolean asleep) {
            if (!name.isEmpty()) return name;
            return pinnedTitle.isEmpty() ? pageTitle : pinnedTitle;
        }

        @Override
        public boolean hasOwnTitle(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle,
                boolean asleep) {
            return !name.isEmpty() || !pinnedTitle.isEmpty();
        }

        @Override
        public String nameFromInput(String typed, String pageTitle) {
            String name = typed.trim();
            return name.equals(pageTitle) ? "" : name;
        }

        @Override
        public boolean hasLeftPinnedUrl(String pinnedUrl, String currentUrl) {
            return !pinnedUrl.isEmpty() && !pinnedUrl.equals(currentUrl);
        }

        @Override
        public TabNames.Custom settle(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle,
                boolean pinned, String committedUrl) {
            return new TabNames.Custom(name, pinnedUrl, wakesAtLink, pinnedTitle);
        }

        @Override
        public TabNames.Custom restored(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle,
                boolean pinned, String committedUrl, boolean shown) {
            return new TabNames.Custom(name, pinnedUrl, wakesAtLink, pinnedTitle);
        }

        @Override
        public TabNames.Custom takePinnedTitle(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle,
                String committedUrl, String pageTitle) {
            return new TabNames.Custom(name, pinnedUrl, wakesAtLink, pinnedTitle);
        }

        @Override
        public TabNames.Custom withPinnedUrl(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle,
                String url) {
            return new TabNames.Custom(name, url, false, "");
        }

        @Override
        public TabNames.Custom afterPinnedSleep(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle,
                String currentUrl) {
            if (pinnedUrl.isEmpty()) {
                return new TabNames.Custom(name, pinnedUrl, wakesAtLink, pinnedTitle);
            }
            return new TabNames.Custom(name, pinnedUrl, !pinnedUrl.equals(currentUrl), pinnedTitle);
        }

        @Override
        public boolean loadsLinkWhenShown(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle) {
            return wakesAtLink && !pinnedUrl.isEmpty();
        }

        @Override
        public TabNames.Custom shown(
                String name, String pinnedUrl, boolean wakesAtLink, String pinnedTitle) {
            return new TabNames.Custom(name, pinnedUrl, false, pinnedTitle);
        }

        @Override public String pinnedUrlFromInput(String typed) { return typed; }
        @Override public int[] menuCommands(boolean pinned, boolean left) { return new int[0]; }
        @Override public String[] menuLabels(boolean pinned, boolean left) { return new String[0]; }
        @Override public boolean[] menuEnabled(boolean pinned, boolean left) { return new boolean[0]; }
    }

    /** A window's activity, in a task of its own (Robolectric's are all in task 0). */
    public static class TaskActivity extends Activity {
        private static int sNextTask = 1;
        int mTask = sNextTask++;
        // Chromium makes the window again: this one goes, for another in its task.
        boolean mGoes;

        @Override
        public int getTaskId() {
            return mTask;
        }

        @Override
        public boolean isChangingConfigurations() {
            return mGoes;
        }

        @Override
        public boolean isDestroyed() {
            return mGoes || super.isDestroyed();
        }
    }

    /** A test activity whose notices go to a SnackbarManager the test sees. */
    /** A window whose Back goes through the dispatcher, as Chromium's activities' does. */
    public static class BackActivity extends androidx.activity.ComponentActivity {}

    public static class NoticeActivity extends Activity
            implements SnackbarManager.SnackbarManageable {
        final SnackbarManager mManager = mock(SnackbarManager.class);

        @Override
        public SnackbarManager getSnackbarManager() {
            return mManager;
        }
    }

    private FakeStore mFakeStore;
    private int mNextTabId = 100;
    private final List<Window> mWindows = new ArrayList<>();

    /** A browser window: its activity, its tab model over a list, and its shell. */
    private final class Window {
        final Activity activity;
        final TabModelSelector selector = mock(TabModelSelector.class);
        final TabModel model = mock(TabModel.class);
        final TabModel incognito = mock(TabModel.class);
        final TabCreator creator = mock(TabCreator.class);
        final TabRemover remover = mock(TabRemover.class);
        final List<Tab> tabs = new ArrayList<>();
        final List<TabModelObserver> observers = new ArrayList<>();
        final List<TabModelObserver> incognitoObservers = new ArrayList<>();
        // The incognito tabs, for switchesModels.
        final List<Tab> secret = new ArrayList<>();
        final List<TabModelSelectorObserver> selectorObservers = new ArrayList<>();
        int index = -1;
        // What captures its pages for previews, set before start; null: nothing does.
        @Nullable TabContentManager captures;
        LbPhoneShell shell;

        Window(Activity activity) {
            this.activity = activity;
            // The one its intent names, unless it has started (LbPhoneShell.startWindow).
            if (!Profiles.openWindows().containsKey(activity)) {
                String dir = activity.getIntent().getStringExtra(Profiles.WINDOW_EXTRA);
                Profiles.setWindowProfile(activity, dir == null ? "Default" : dir);
            }
            doReturn(model).when(selector).getModel(false);
            doReturn(incognito).when(selector).getModel(true);
            doReturn(true).when(selector).isTabStateInitialized();
            doAnswer(i -> shown()).when(selector).getCurrentTab();
            doAnswer(i -> observers.add(i.getArgument(0))).when(model).addObserver(any());
            doAnswer(i -> incognitoObservers.add(i.getArgument(0)))
                    .when(incognito)
                    .addObserver(any());
            doAnswer(i -> selectorObservers.add(i.getArgument(0)))
                    .when(selector)
                    .addObserver(any());
            doAnswer(i -> tabs.size()).when(model).getCount();
            doAnswer(i -> index).when(model).index();
            doAnswer(
                            i -> {
                                int at = i.getArgument(0);
                                return at >= 0 && at < tabs.size() ? tabs.get(at) : null;
                            })
                    .when(model)
                    .getTabAt(anyInt());
            doAnswer(i -> tabs.indexOf(i.getArgument(0))).when(model).indexOf(any());
            doAnswer(
                            i -> {
                                for (Tab tab : tabs) {
                                    if (tab.getId() == (int) i.getArgument(0)) return tab;
                                }
                                return null;
                            })
                    .when(model)
                    .getTabById(anyInt());
            doAnswer(
                            i -> {
                                showRegularTabs();
                                select(i.getArgument(0));
                                return null;
                            })
                    .when(model)
                    .setIndex(anyInt(), anyInt());
            doReturn(creator).when(model).getTabCreator();
            doReturn(remover).when(model).getTabRemover();
            doAnswer(
                            i -> {
                                Tab tab = tab(((LoadUrlParams) i.getArgument(0)).getUrl(), false);
                                doReturn(i.getArgument(1)).when(tab).getTitle();
                                doReturn(i.getArgument(2)).when(tab).getLaunchType();
                                add(tab);
                                return tab;
                            })
                    .when(creator)
                    .createNewTab(any(), any(), anyInt(), any(), anyInt());
            doAnswer(
                            i -> {
                                Tab tab = tab(((LoadUrlParams) i.getArgument(0)).getUrl(), false);
                                add(tab);
                                return tab;
                            })
                    .when(creator)
                    .createNewTab(any(), anyInt(), any());
            doAnswer(
                            i -> {
                                TabClosureParams params = i.getArgument(0);
                                close(params.tabs);
                                return null;
                            })
                    .when(remover)
                    .forceCloseTabs(any());
            doAnswer(
                            i -> {
                                Tab tab = byId(i.getArgument(0));
                                pinned.add(tab);
                                // Chromium moves a pinned tab to the end of the pinned tabs.
                                tabs.remove(tab);
                                int at = 0;
                                while (at < tabs.size() && pinned.contains(tabs.get(at))) at++;
                                tabs.add(at, tab);
                                return null;
                            })
                    .when(model)
                    .pinTab(anyInt(), anyBoolean());
            doAnswer(
                            i -> {
                                Tab tab = byId(i.getArgument(0));
                                pinned.remove(tab);
                                // Chromium moves an unpinned tab to just after the pinned ones.
                                tabs.remove(tab);
                                int at = 0;
                                while (at < tabs.size() && pinned.contains(tabs.get(at))) at++;
                                tabs.add(at, tab);
                                return null;
                            })
                    .when(model)
                    .unpinTab(anyInt());
            doAnswer(
                            i -> {
                                // Chromium's moveTab: before index newIndex, counted with the tab.
                                Tab tab = byId(i.getArgument(0));
                                int to = i.getArgument(1);
                                int from = tabs.indexOf(tab);
                                if (from == to || from + 1 == to) return null;
                                tabs.remove(tab);
                                if (from < to) to--;
                                tabs.add(to, tab);
                                for (TabModelObserver o : new ArrayList<>(observers)) {
                                    o.didMoveTab(tab, to, from);
                                }
                                return null;
                            })
                    .when(model)
                    .moveTab(anyInt(), anyInt());
            // Tab groups: a group's tabs side by side, the joining ones after those in it.
            doAnswer(i -> new HashSet<>(groupOf.values())).when(model).getAllTabGroupIds();
            doAnswer(
                            i -> {
                                group(i.getArgument(0), i.getArgument(1));
                                return null;
                            })
                    .when(model)
                    .createTabGroupForTabGroupSync(any(), any());
            doAnswer(
                            i -> {
                                group(i.getArgument(0), i.getArgument(1));
                                return null;
                            })
                    .when(model)
                    .mergeListOfTabsToExistingGroup(any(), any(), any(), anyInt());
            doAnswer(
                            i -> {
                                groupTitles.put(i.getArgument(0), i.getArgument(1));
                                return null;
                            })
                    .when(model)
                    .setTabGroupTitle(any(), any());
            // Chromium's moveGroupToIndex: the group's tabs, together, from index newIndex.
            doAnswer(
                            i -> {
                                Token id = i.getArgument(0);
                                int to = i.getArgument(1);
                                List<Tab> members = new ArrayList<>();
                                for (Tab tab : tabs) {
                                    if (id.equals(groupOf.get(tab))) members.add(tab);
                                }
                                tabs.removeAll(members);
                                tabs.addAll(Math.min(to, tabs.size()), members);
                                return null;
                            })
                    .when(model)
                    .moveGroupToIndex(any(), anyInt());
            // Ungrouping a tab puts it after its group (trailing).
            doReturn(ungrouper).when(model).getTabUngrouper();
            doAnswer(
                            i -> {
                                List<Tab> leaving = new ArrayList<>(i.getArgument(0));
                                for (Tab tab : leaving) {
                                    Token id = groupOf.remove(tab);
                                    int last = -1;
                                    for (int k = 0; k < tabs.size(); k++) {
                                        if (id != null && id.equals(groupOf.get(tabs.get(k)))) {
                                            last = k;
                                        }
                                    }
                                    if (last >= 0 && last > tabs.indexOf(tab)) {
                                        tabs.remove(tab);
                                        tabs.add(last, tab);
                                    }
                                }
                                return null;
                            })
                    .when(ungrouper)
                    .ungroupTabs(any(), anyBoolean(), anyBoolean());
        }

        final TabUngrouper ungrouper = mock(TabUngrouper.class);

        final Map<Tab, Token> groupOf = new HashMap<>();
        final Map<Token, String> groupTitles = new HashMap<>();

        void group(List<Tab> joining, Token id) {
            List<Tab> members = new ArrayList<>();
            for (Tab tab : tabs) {
                if (id.equals(groupOf.get(tab)) && !joining.contains(tab)) members.add(tab);
            }
            members.addAll(joining);
            int at = tabs.size();
            for (Tab tab : members) at = Math.min(at, tabs.indexOf(tab));
            tabs.removeAll(members);
            tabs.addAll(Math.min(at, tabs.size()), members);
            for (Tab tab : members) groupOf.put(tab, id);
        }

        Window(String profile) {
            this(
                    Robolectric.buildActivity(TaskActivity.class, intent(profile, null))
                            .setup()
                            .get());
        }

        Tab byId(int id) {
            for (Tab tab : tabs) {
                if (tab.getId() == id) return tab;
            }
            return null;
        }

        final Set<Tab> pinned = new HashSet<>();

        /** A tab of this window: pinned ones answer from {@link #pinned}. */
        Tab tab(String url, boolean isPinned) {
            Tab tab = mock(Tab.class);
            int id = mNextTabId++;
            GURL gurl = mock(GURL.class);
            doReturn(url).when(gurl).getSpec();
            doReturn(id).when(tab).getId();
            doReturn(gurl).when(tab).getUrl();
            doReturn("Title " + url).when(tab).getTitle();
            doReturn(TabLaunchType.FROM_RESTORE).when(tab).getLaunchType();
            WebContents contents = mock(WebContents.class);
            // The page it shows; its address, before it, once another is typed.
            doReturn(gurl).when(contents).getLastCommittedUrl();
            doReturn(contents).when(tab).getWebContents();
            doAnswer(i -> pinned.contains(tab)).when(tab).getIsPinned();
            doAnswer(i -> groupOf.get(tab)).when(tab).getTabGroupId();
            if (isPinned) pinned.add(tab);
            return tab;
        }

        /** Tabs Chromium restored before the shell starts. */
        Window restored(Tab... restoredTabs) {
            for (Tab tab : restoredTabs) tabs.add(tab);
            index = tabs.isEmpty() ? -1 : 0;
            return this;
        }

        Window start() {
            return start(/* spaceButton= */ null);
        }

        Window start(@Nullable View spaceButton) {
            shell =
                    LbPhoneShell.create(
                            activity, selector, mSheets, mDialogs, spaceButton, () -> captures);
            mWindows.add(this);
            return this;
        }

        /**
         * Chromium makes the window again (light or dark mode changed): this one goes, and the one
         * returned, in its task, has its tabs, alive as they are; its shell is yet to start.
         */
        Window madeAgain() {
            TaskActivity old = (TaskActivity) activity;
            old.mGoes = true;
            for (TabModelSelectorObserver o : new ArrayList<>(selectorObservers)) o.onDestroyed();
            if (shell != null) shell.destroy();
            shell = null;
            TaskActivity made =
                    Robolectric.buildActivity(TaskActivity.class, old.getIntent()).setup().get();
            made.mTask = old.mTask;
            int id = 1000 + old.mTask;
            ProfileWindows.starts(
                    ContextUtils.getAppSharedPreferences(), Profiles.ofWindow(old), id);
            LbPhoneShell.startWindow(made, id, /* only= */ false, /* hadTabs= */ true, true);
            Window again = new Window(made);
            again.restored(tabs.toArray(new Tab[0]));
            again.index = index;
            again.pinned.addAll(pinned);
            again.groupOf.putAll(groupOf);
            return again;
        }

        @Nullable Tab shown() {
            return index >= 0 && index < tabs.size() ? tabs.get(index) : null;
        }

        /**
         * Switches between the regular tabs and {@code incognitoTabs} as Chromium's selector does,
         * before start: the current model's supplier tells of the switch, then the new model
         * selects its shown tab again (TabModelUtils.setIndex, FROM_USER), its observers told.
         */
        Window switchesModels(Tab... incognitoTabs) {
            secret.addAll(List.of(incognitoTabs));
            boolean[] incognitoSelected = {false};
            SettableMonotonicObservableSupplier<TabModel> models =
                    ObservableSuppliers.createMonotonic();
            models.set(model);
            doReturn(models).when(selector).getCurrentTabModelSupplier();
            doAnswer(i -> incognitoSelected[0]).when(selector).isIncognitoSelected();
            doAnswer(i -> secret.size()).when(incognito).getCount();
            doAnswer(i -> secret.isEmpty() ? -1 : 0).when(incognito).index();
            doAnswer(i -> incognitoSelected[0] ? (secret.isEmpty() ? null : secret.get(0)) : shown())
                    .when(selector)
                    .getCurrentTab();
            doAnswer(
                            i -> {
                                boolean toIncognito = i.getArgument(0);
                                if (toIncognito == incognitoSelected[0]) return null;
                                incognitoSelected[0] = toIncognito;
                                models.set(toIncognito ? incognito : model);
                                // With the tab shown last gone, the first.
                                if (!toIncognito && shown() == null && !tabs.isEmpty()) index = 0;
                                Tab again = selector.getCurrentTab();
                                if (again == null) return null;
                                for (TabModelObserver o :
                                        new ArrayList<>(
                                                toIncognito ? incognitoObservers : observers)) {
                                    o.didSelectTab(again, TabSelectionType.FROM_USER, again.getId());
                                }
                                return null;
                            })
                    .when(selector)
                    .selectModel(anyBoolean());
            return this;
        }

        void add(Tab tab) {
            tabs.add(tab);
            for (TabModelObserver o : new ArrayList<>(observers)) {
                o.didAddTab(tab, tab.getLaunchType(), 0, false);
            }
        }

        /** Chromium shows the regular tabs before it selects one of them. */
        private void showRegularTabs() {
            if (selector.isIncognitoSelected()) selector.selectModel(false);
        }

        void select(int at) {
            select(at, TabSelectionType.FROM_USER);
        }

        void select(int at, @TabSelectionType int type) {
            int last = index >= 0 && index < tabs.size() ? tabs.get(index).getId() : Tab.INVALID_TAB_ID;
            index = at;
            for (TabModelObserver o : new ArrayList<>(observers)) {
                o.didSelectTab(tabs.get(at), type, last);
            }
        }

        /** Closes tabs as Chromium does: willCloseTabs, then they are gone. */
        void close(List<Tab> closing) {
            close(closing, /* next= */ null);
        }

        /** {@code next}: the tab to show then, if the close recommends one. */
        void close(List<Tab> closing, @Nullable Tab next) {
            Tab shownTab = shown();
            for (TabModelObserver o : new ArrayList<>(observers)) {
                o.willCloseTabs(new ArrayList<>(closing), false, false);
            }
            tabs.removeAll(closing);
            index = shownTab == null ? -1 : tabs.indexOf(shownTab);
            if (next != null && next == shownTab) return;
            boolean behind = selector.isIncognitoSelected();
            if (next != null || (behind && secret.isEmpty())) {
                // With no incognito tab to show, the first regular one, whichever has closed.
                showRegularTabs();
                if (!tabs.isEmpty()) {
                    select(next == null ? 0 : tabs.indexOf(next), TabSelectionType.FROM_CLOSE);
                }
            } else if (behind || index < 0) {
                // An open incognito tab stays, but which regular one was shown last is forgotten.
                index = tabs.isEmpty() ? -1 : 0;
            }
        }

        /**
         * A user's close goes as in Chromium, before start: the shell first (a pinned tab may only
         * sleep), else the tabs close.
         */
        Window closesAsChromium() {
            doAnswer(
                            i -> {
                                TabClosureParams params = i.getArgument(0);
                                if (!LbPhoneShell.interceptClose(model, params, i.getArgument(1))) {
                                    close(params.tabs, params.recommendedNextTab);
                                }
                                return null;
                            })
                    .when(remover)
                    .closeTabs(any(TabClosureParams.class), anyBoolean());
            return this;
        }

        List<String> urls() {
            List<String> urls = new ArrayList<>();
            for (Tab tab : tabs) urls.add(tab.getUrl().getSpec());
            return urls;
        }
    }

    /** Lets {@code ms} go by, a frame at a time, for the load progress line's animations. */
    private static void waitFrames(int ms) {
        for (int t = 0; t < ms; t += 16) {
            org.robolectric.shadows.ShadowLooper.idleMainLooper(
                    16, java.util.concurrent.TimeUnit.MILLISECONDS);
        }
    }

    private static WebContents loading(Tab tab, float progress) {
        WebContents contents = tab.getWebContents();
        doReturn(true).when(contents).shouldShowLoadingUI();
        doReturn(progress).when(contents).getLoadProgress();
        return contents;
    }

    // The load progress line follows the shown tab: a switch shows the new tab's load at once, and
    // the old tab's load no longer moves it.
    @Test
    public void theLineFollowsTheShownTabAcrossSwitches() {
        useFakes();
        Window w = new Window("Default");
        Tab a = w.tab("https://a1/", false);
        Tab b = w.tab("https://a2/", false);
        loading(a, 0.4f);
        w.restored(a, b).start();
        w.select(0);
        assertEquals(0.4f, LoadProgressLine.fractionOf(w.activity), 0.001f);
        // b has loaded: nothing to show, straight away.
        w.select(1);
        assertEquals(0, LoadProgressLine.fractionOf(w.activity), 0);
        // a's load going on doesn't reach the line: the shown tab's watch moved from a to b.
        ArgumentCaptor<TabObserver> watched = ArgumentCaptor.forClass(TabObserver.class);
        verify(a).removeObserver(watched.capture());
        verify(b).addObserver(watched.getValue());
        w.shell.destroy();
        w.shell = null;
    }

    // The tab Chromium restored as shown is watched from the start: its load reaches the line
    // without a tab switch.
    @Test
    public void theRestoredShownTabIsWatchedFromTheStart() {
        useFakes();
        Window w = new Window("Default");
        Tab a = w.tab("https://a1/", false);
        WebContents contents = loading(a, 0.3f);
        w.restored(a).start();
        assertEquals(0.3f, LoadProgressLine.fractionOf(w.activity), 0.001f);
        ArgumentCaptor<TabObserver> watched = ArgumentCaptor.forClass(TabObserver.class);
        verify(a, org.mockito.Mockito.atLeastOnce()).addObserver(watched.capture());
        // Its load ends: whichever observer is the shown tab's hears it.
        doReturn(false).when(contents).shouldShowLoadingUI();
        for (TabObserver o : watched.getAllValues()) o.onLoadStopped(a, true);
        waitFrames(700);
        assertEquals(0, LoadProgressLine.alphaOf(w.activity), 0);
        w.shell.destroy();
        w.shell = null;
    }

    // The shown tab destroyed with no other tab selected: the line no longer shows its load.
    @Test
    public void aDestroyedShownTabLeavesNoLine() {
        useFakes();
        Window w = new Window("Default");
        Tab a = w.tab("https://a1/", false);
        loading(a, 0.5f);
        w.restored(a).start();
        assertEquals(0.5f, LoadProgressLine.fractionOf(w.activity), 0.001f);
        ArgumentCaptor<TabObserver> watched = ArgumentCaptor.forClass(TabObserver.class);
        verify(a, org.mockito.Mockito.atLeastOnce()).addObserver(watched.capture());
        // Gone, and nothing shown in its place.
        w.tabs.clear();
        w.index = -1;
        for (TabObserver o : watched.getAllValues()) o.onDestroyed(a);
        assertEquals(0, LoadProgressLine.fractionOf(w.activity), 0);
        w.shell.destroy();
        w.shell = null;
    }

    // An incognito tab shown feeds the line and the sidebar's toolbar as a regular one does.
    @Test
    public void theLineFollowsAnIncognitoTabsLoad() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        Tab secret = w.tab("https://secret/", false);
        WebContents contents = loading(secret, 0.2f);
        doReturn(secret).when(w.selector).getCurrentTab();
        doReturn(true).when(w.selector).isIncognitoSelected();
        for (TabModelObserver o : w.incognitoObservers) {
            o.didSelectTab(secret, TabSelectionType.FROM_USER, -1);
        }
        assertEquals(0.2f, LoadProgressLine.fractionOf(w.activity), 0.001f);
        ArgumentCaptor<TabObserver> watched = ArgumentCaptor.forClass(TabObserver.class);
        verify(secret).addObserver(watched.capture());
        // Its load ends: the line fills and fades out.
        doReturn(false).when(contents).shouldShowLoadingUI();
        watched.getValue().onLoadStopped(secret, true);
        waitFrames(700);
        assertEquals(0, LoadProgressLine.alphaOf(w.activity), 0);
        w.shell.destroy();
        verify(secret).removeObserver(watched.getValue());
        w.shell = null;
    }

    // ＋'s New tab brings the address up for a new tab among the tabs shown, made
    // only once its search picks something; with no tab to search from, one is made. New tab
    // group opens one in a group of its own.
    @Test
    public void newTabsOpenAmongTheTabsShown() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        w.shell.openNewTabToType();
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        verify(w.creator, never())
                .createNewTab(any(LoadUrlParams.class), anyInt(), any());
        app.littlebrowser.lb.search.NewTabSearch.end(w.activity);
        // A new tab group: the new tab, in a group of its own, among the regular tabs.
        Tab shown = w.shown();
        w.shell.openNewTabGroup();
        verify(w.model).createSingleTabGroup(shown);
        // Incognito with no tab yet: one is made there.
        TabCreator secretCreator = mock(TabCreator.class);
        doReturn(secretCreator).when(w.incognito).getTabCreator();
        doReturn(true).when(w.selector).isIncognitoSelected();
        doReturn(null).when(w.selector).getCurrentTab();
        w.shell.openNewTabToType();
        verify(secretCreator)
                .createNewTab(any(LoadUrlParams.class), eq(TabLaunchType.FROM_CHROME_UI), isNull());
        w.shell.destroy();
        w.shell = null;
    }

    // The tablet menu's New tab is ＋'s New tab's search; New incognito tab is too once an
    // incognito tab is there, else Chromium makes it. A phone keeps Chromium's.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "sw800dp")
    public void theTabletMenusNewTabSearches() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        assertTrue(LbPhoneShell.searchesForNewTab(w.activity, false));
        verify(w.selector, org.mockito.Mockito.atLeastOnce()).selectModel(false);
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        app.littlebrowser.lb.search.NewTabSearch.end(w.activity);
        doReturn(0).when(w.incognito).getCount();
        assertFalse(LbPhoneShell.searchesForNewTab(w.activity, true));
        w.shell.destroy();
        w.shell = null;
    }

    @Test
    public void aPhonesMenuNewTabIsChromiums() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        assertFalse(LbPhoneShell.searchesForNewTab(w.activity, false));
    }

    // The sidebar's title row: back and forward when the tab can, reload, or stop while loading.
    @Test
    public void theSidebarsButtonsActOnTheShownTab() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a1/", false);
        w.restored(tab).start();
        doReturn(true).when(tab).canGoBack();
        w.shell.goBack();
        verify(tab).goBack();
        doReturn(false).when(tab).canGoForward();
        w.shell.goForward();
        verify(tab, never()).goForward();
        doReturn(true).when(tab).isLoading();
        w.shell.reloadOrStop();
        verify(tab).stopLoading();
        verify(tab, never()).reload();
        doReturn(false).when(tab).isLoading();
        w.shell.reloadOrStop();
        verify(tab).reload();
        w.shell.destroy();
        w.shell = null;
    }

    // The sidebar's address, menu and site info go to Chromium's toolbar; New space opens its
    // dialog.
    @Test
    public void theSidebarAsksChromiumsToolbarForTheRest() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        LbPhoneShell.SidebarToolbar toolbar = mock(LbPhoneShell.SidebarToolbar.class);
        w.shell.setSidebarToolbar(toolbar);
        w.shell.focusAddress();
        verify(toolbar).focusAddress();
        View anchor = new View(w.activity);
        w.shell.showMenu(anchor);
        verify(toolbar).showMenu(anchor);
        w.shell.showPageInfo();
        verify(toolbar).showPageInfo();
        w.shell.showNewSpaceDialog();
        verify(mDialogs).showDialog(any(), anyInt());
        w.shell.destroy();
        w.shell = null;
    }

    private static Intent intent(String profile, @Nullable String space) {
        Intent intent = new Intent();
        intent.putExtra(Profiles.WINDOW_EXTRA, profile);
        if (space != null) intent.putExtra(LbPhoneShell.SPACE_EXTRA, space);
        return intent;
    }

    private static SpaceStore.SavedTab saved(String url, boolean pinned) {
        return new SpaceStore.SavedTab(url, "Title " + url, pinned);
    }

    @Mock private TabRules.Natives mRules;
    @Mock private PinnedGroups.Natives mPinnedGroups;
    @Mock private Profiles.Natives mProfiles;

    /** Spaces a, c (Default) and w, x (Profile 1); the rules faked; no window yet. */
    private void useFakes() {
        mFakeStore = new FakeStore();
        mFakeStore.add("a", "Default");
        mFakeStore.add("c", "Default");
        mFakeStore.add("w", "Profile 1");
        mFakeStore.add("x", "Profile 1");
        SpaceStore.setNativesForTesting(mFakeStore);
        TabNames.setNativesForTesting(new FakeTabNames());
        TabRules.setNativesForTesting(mRules);
        doReturn(true).when(mRules).hasPainted(any());
        // lb-core's lists_space_tabs: a window lists its own profile's spaces' tabs.
        Matching.setNativesForTesting(
                new Matching.Natives() {
                    @Override
                    public double score(String query, String text) {
                        return 0;
                    }

                    @Override
                    public double openTabBoost() {
                        return 0;
                    }

                    @Override
                    public int[] pickArchivedTabResults(double[] scores) {
                        int[] all = new int[scores.length];
                        for (int i = 0; i < all.length; i++) all[i] = i;
                        return all;
                    }

                    @Override
                    public boolean listsSpaceTabs(String windowProfile, String spaceProfile) {
                        return windowProfile.equals(spaceProfile);
                    }
                });
        PinnedPages.useRule(mRules);
        // An awake one before a sleeping one, then the one shown last (ties: the first).
        doAnswer(
                        i -> {
                            boolean[] asleep = i.getArgument(0);
                            long[] last = i.getArgument(1);
                            int best = -1;
                            for (int k = 0; k < last.length; k++) {
                                if (best < 0
                                        || (asleep[k] == asleep[best]
                                                ? last[k] > last[best]
                                                : asleep[best])) {
                                    best = k;
                                }
                            }
                            return best;
                        })
                .when(mRules)
                .chooseTabToShow(any(), any(), any());
        PinnedGroups.setNativesForTesting(mPinnedGroups);
        // lb-core's normalize: a run apart from its group's first run gets an id of its own.
        doAnswer(
                        i -> {
                            String[] groups = i.getArgument(0);
                            String[] whole = new String[groups.length];
                            Set<String> ended = new HashSet<>();
                            for (int k = 0; k < groups.length; k++) {
                                String g = groups[k];
                                boolean continues = k > 0 && g.equals(groups[k - 1]);
                                if (g.isEmpty() || continues) {
                                    whole[k] = g.isEmpty() ? "" : whole[k - 1];
                                    continue;
                                }
                                whole[k] = ended.contains(g) ? g + "#" + k : g;
                                ended.add(g);
                            }
                            return whole;
                        })
                .when(mPinnedGroups)
                .normalize(any());
        doAnswer(
                        i -> {
                            String own = i.getArgument(0);
                            String before = i.getArgument(1);
                            String after = i.getArgument(2);
                            boolean others = i.getArgument(3);
                            if (!before.isEmpty() && before.equals(after)) return before;
                            if (!own.isEmpty()
                                    && (own.equals(before) || own.equals(after) || !others)) {
                                return own;
                            }
                            return "";
                        })
                .when(mPinnedGroups)
                .groupAfterMove(any(), any(), any(), anyBoolean());
        // lb-core's close of a pinned group: its awake tabs, or, once all sleep, the whole group.
        doAnswer(
                        i -> {
                            boolean[] asleep = i.getArgument(0);
                            List<Integer> close = new ArrayList<>();
                            for (int k = 0; k < asleep.length; k++) if (!asleep[k]) close.add(k);
                            boolean remove = close.isEmpty();
                            for (int k = 0; remove && k < asleep.length; k++) close.add(k);
                            close.add(0, remove ? 1 : 0);
                            return close.stream().mapToInt(k -> k).toArray();
                        })
                .when(mPinnedGroups)
                .close(any());
        Profiles.setNativesForTesting(mProfiles);
        doReturn(new String[] {"Default", "Profile 1"}).when(mProfiles).dirs();
        doReturn(new String[] {"", "Work"}).when(mProfiles).names();
    }

    // ------------------------------------------------------------------ auto-archive

    private static final long OLD = System.currentTimeMillis() - 8 * FakeArchive.DAY_MS;

    private static Tab used(Tab tab, long when) {
        doReturn(when).when(tab).getTimestampMillis();
        return tab;
    }

    // As the window opens: a today tab unused for longer than the setting goes to the archive; the
    // shown tab, a tab playing audio, a pinned tab and a group with a tab used lately stay; a
    // group unused as a whole goes whole. The spaces no window shows go from their saved tabs.
    @Test
    public void unusedTodayTabsGoToTheArchiveAndTheRestStay() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        Window w = new Window("Default");
        Tab pin = used(w.tab("https://pin/", true), OLD);
        Tab shown = used(w.tab("https://shown/", false), OLD);
        Tab stale = used(w.tab("https://stale/", false), OLD);
        Tab playing = used(w.tab("https://music/", false), OLD);
        mArchive.audible.add(playing.getWebContents());
        Tab g1 = used(w.tab("https://g1/", false), OLD);
        Tab g2 = used(w.tab("https://g2/", false), System.currentTimeMillis());
        Tab h1 = used(w.tab("https://h1/", false), OLD);
        Tab h2 = used(w.tab("https://h2/", false), OLD);
        w.groupOf.put(g1, new Token(1, 1));
        w.groupOf.put(g2, new Token(1, 1));
        w.groupOf.put(h1, new Token(2, 2));
        w.groupOf.put(h2, new Token(2, 2));
        w.restored(pin, shown, stale, playing, g1, g2, h1, h2);
        w.index = 1;
        w.start();
        assertEquals(
                Arrays.asList(
                        "https://pin/",
                        "https://shown/",
                        "https://music/",
                        "https://g1/",
                        "https://g2/"),
                w.urls());
        assertEquals(
                Arrays.asList("https://stale/", "https://h1/", "https://h2/"), mArchive.archivedUrls());
        // The group is one row; the lone tab another.
        assertEquals(mArchive.entries.get(1).row, mArchive.entries.get(2).row);
        assertNotEquals(mArchive.entries.get(0).row, mArchive.entries.get(1).row);
        assertEquals("a", mArchive.entries.get(0).space);
        assertEquals(
                Arrays.asList("https://shown/", "https://music/", "https://g1/", "https://g2/"),
                mFakeStore.urls("a").subList(1, 5));
        assertTrue(mArchive.savedSpacesArchived.contains("c"));
        assertFalse(mArchive.savedSpacesArchived.contains("a"));
    }

    // Never: nothing goes.
    @Test
    public void neverArchivesNothing() {
        useFakes();
        mArchive.setting = ArchiveStore.NEVER;
        Window w = new Window("Default");
        w.restored(used(w.tab("https://a1/", false), OLD), used(w.tab("https://a2/", false), OLD))
                .start();
        assertEquals(2, w.tabs.size());
        assertTrue(mArchive.entries.isEmpty());
    }

    // Archived tabs lists the window's profile's tabs, also those of its deleted spaces, and one
    // whose profile nothing tells, not another profile's; its Clear archive clears only those.
    @Test
    public void archivedTabsListsOnlyTheWindowsProfile() {
        useFakes();
        mArchive.spaceProfiles.put("a", "Default");
        mArchive.spaceProfiles.put("w", "Profile 1");
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        mArchive.put("t1", "https://mine/", "a", "", 1);
        mArchive.put("t2", "https://work/", "w", "", 2);
        mArchive.put("t3", "https://orphan/", "gone", "", 3);
        mArchive.put("t4", "https://mine-gone/", "gone", "", 4);
        mArchive.keptWith.put("t4", "Default");
        mArchive.put("t5", "https://work-gone/", "gone", "", 5);
        mArchive.keptWith.put("t5", "Profile 1");
        assertTrue(LbPhoneShell.onMenuItem(w.activity, R.id.lb_menu_archived_tabs));
        View root = w.shell.archivedTabsForTesting().viewForTesting();
        assertEquals(3, ArchivedTabsScreenTest.rowViews(root).size());
        ArchivedTabsScreenTest.clickButton(root, "Clear archive");
        assertEquals(
                List.of("https://work/", "https://work-gone/"), mArchive.archivedUrls());
        assertEquals(0, ArchivedTabsScreenTest.rowViews(root).size());
    }

    // Tabs archived while their space was deleted on another device are still this window's
    // profile's: they are kept with it, so they sync with it and go when it is deleted.
    @Test
    public void tabsOfASpaceDeletedMeanwhileAreArchivedWithTheWindowsProfile() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://shown/", false), w.tab("https://t/", false)).start();
        mFakeStore.remove("a");
        assertTrue(LbPhoneShell.onMenuItem(w.activity, R.id.lb_menu_archive_now));
        assertEquals(List.of("https://t/"), mArchive.archivedUrls());
        assertEquals("a", mArchive.entries.get(0).space);
        assertEquals("Default", mArchive.keptWith.get(mArchive.entries.get(0).id));
    }

    // A today tab pinned then unpinned keeps its sync id: pinning changes its one record, so
    // other devices pin and unpin the same tab rather than close it and open another.
    @Test
    public void aTabPinnedAndUnpinnedKeepsItsSyncId() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://t/", false);
        w.restored(w.tab("https://shown/", false), tab).start();
        w.shell.saveNow();
        String before = syncIdOf("a", "https://t/");
        assertEquals(36, before.length());
        w.pinned.add(tab);
        for (TabModelObserver o : new ArrayList<>(w.observers)) o.didChangePinState(tab);
        w.pinned.remove(tab);
        for (TabModelObserver o : new ArrayList<>(w.observers)) o.didChangePinState(tab);
        w.shell.saveNow();
        assertEquals(before, syncIdOf("a", "https://t/"));
    }

    // A closed tab opened again (undo, recent tabs) is a new today tab with a new sync id: what
    // the shell knew of it went as it closed.
    @Test
    public void aReopenedTabTakesANewSyncId() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://t/", false);
        w.restored(w.tab("https://shown/", false), tab).start();
        w.shell.saveNow();
        String before = syncIdOf("a", "https://t/");
        w.close(List.of(tab));
        w.add(tab);
        w.shell.saveNow();
        String after = syncIdOf("a", "https://t/");
        assertEquals(36, after.length());
        assertNotEquals(before, after);
    }

    // A page sent to a window that went before it restored its tabs, with no other window, goes
    // into saved tabs: its space's, else the first profile's first space's. It isn't dropped.
    @Test
    public void aPageSentWithNoWindowLeftGoesIntoSavedTabs() {
        useFakes();
        Window w = new Window("Default");
        doReturn(false).when(w.selector).isTabStateInitialized();
        w.start();
        LbPhoneShell.SENT_TABS_SHELL.openSentTab("Mac", "https://to-c/", "C", "c", "");
        LbPhoneShell.SENT_TABS_SHELL.openSentTab("Mac", "https://lost/", "Lost", "gone", "");
        w.shell.destroy();
        w.shell = null;
        assertEquals(List.of("https://to-c/"), mFakeStore.urls("c"));
        assertEquals(List.of("https://lost/"), mFakeStore.urls("a"));
        assertFalse(mFakeStore.of("a").get(0).syncId.isEmpty());
    }

    // A today tab whose page may ask "Leave site?" before it goes counts as in use, as on the
    // desktop: neither a pass nor Archive now takes it from under the prompt, so it never sits in
    // the archive while still open.
    @Test
    public void aPageThatAsksBeforeLeavingIsInUse() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        Window w = new Window("Default");
        Tab shown = used(w.tab("https://shown/", false), OLD);
        Tab form = used(w.tab("https://form/", false), OLD);
        Tab stale = used(w.tab("https://stale/", false), OLD);
        mArchive.asksBeforeLeaving.add(form.getWebContents());
        w.restored(shown, form, stale).start();
        assertEquals(List.of("https://shown/", "https://form/"), w.urls());
        assertEquals(List.of("https://stale/"), mArchive.archivedUrls());
        assertTrue(LbPhoneShell.onMenuItem(w.activity, R.id.lb_menu_archive_now));
        assertEquals(List.of("https://shown/", "https://form/"), w.urls());
        assertEquals(List.of("https://stale/"), mArchive.archivedUrls());
    }

    // Archive now: every today tab but the shown one goes, however lately used; a
    // group holding the shown tab stays whole; pinned tabs stay.
    @Test
    public void archiveNowTakesEveryTodayTabButTheShownOnesGroup() {
        useFakes();
        Window w = new Window("Default");
        Tab pin = w.tab("https://pin/", true);
        Tab shown = w.tab("https://shown/", false);
        Tab partner = w.tab("https://partner/", false);
        Tab lone = w.tab("https://lone/", false);
        w.groupOf.put(shown, new Token(3, 3));
        w.groupOf.put(partner, new Token(3, 3));
        w.restored(pin, shown, partner, lone);
        w.index = 1;
        w.start();
        assertTrue(LbPhoneShell.onMenuItem(w.activity, R.id.lb_menu_archive_now));
        assertEquals(
                Arrays.asList("https://pin/", "https://shown/", "https://partner/"), w.urls());
        assertEquals(Arrays.asList("https://lone/"), mArchive.archivedUrls());
    }

    // On a phone Archive now and Archived tabs are on home's page panel.
    @Test
    public void homesPanelArchivesNowAndShowsArchivedTabs() {
        useFakes();
        Window w = new Window("Default");
        Tab shown = w.tab("https://shown/", false);
        Tab lone = w.tab("https://lone/", false);
        w.restored(shown, lone);
        w.index = 0;
        w.start();
        w.shell.onPanelAction(PagePanel.Action.ARCHIVE_NOW);
        assertEquals(Arrays.asList("https://shown/"), w.urls());
        assertEquals(Arrays.asList("https://lone/"), mArchive.archivedUrls());
        assertNull(w.shell.archivedTabsForTesting());
        w.shell.onPanelAction(PagePanel.Action.ARCHIVED_TABS);
        assertTrue(w.shell.archivedTabsForTesting().isShown());
    }

    // Home swiped to another space: Archive now tidies that one, whose tabs are only saved, and
    // leaves the window's own alone; home no longer lists what went.
    @Test
    public void archiveNowTidiesTheSpaceOnScreen() {
        useFakes();
        mFakeStore.of("c").add(saved("https://c1/", false));
        mFakeStore.of("c").add(saved("https://c2/", false));
        Window w = new Window("Default");
        w.restored(w.tab("https://shown/", false), w.tab("https://lone/", false)).start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        home.scrollToSpace("c");
        AllTabsViewTest.layOut(home);
        int items = AllTabsViewTest.itemsShown(home);
        mArchive.archiveSaved =
                id -> {
                    mFakeStore.of(id).remove(0);
                    return 1;
                };
        w.shell.onPanelAction(PagePanel.Action.ARCHIVE_NOW);
        assertEquals(List.of("c"), mArchive.savedSpacesArchivedNow);
        assertEquals(List.of("https://shown/", "https://lone/"), w.urls());
        assertTrue(mArchive.entries.isEmpty());
        AllTabsViewTest.layOut(home);
        assertEquals("c", AllTabsViewTest.pageShown(home));
        assertEquals(items - 1, AllTabsViewTest.itemsShown(home));
        // Back on its own page: the window's tabs, but the shown one.
        home.scrollToSpace("a");
        AllTabsViewTest.layOut(home);
        w.shell.onPanelAction(PagePanel.Action.ARCHIVE_NOW);
        assertEquals(List.of("c"), mArchive.savedSpacesArchivedNow);
        assertEquals(List.of("https://shown/"), w.urls());
        assertEquals(List.of("https://lone/"), mArchive.archivedUrls());
    }

    // The space on screen is open in another window: its tabs go there, but the one it shows.
    @Test
    public void archiveNowTidiesASpaceAnotherWindowShowsInThatWindow() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false), w.tab("https://mine2/", false)).start();
        Window other = new Window("Profile 1");
        other.restored(other.tab("https://theirs/", false), other.tab("https://theirs2/", false));
        other.start();
        String space = other.shell.currentSpaceId();
        assertNotEquals(w.shell.currentSpaceId(), space);
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        home.scrollToSpace(space);
        AllTabsViewTest.layOut(home);
        int items = AllTabsViewTest.itemsShown(home);
        w.shell.onPanelAction(PagePanel.Action.ARCHIVE_NOW);
        // This window's home no longer lists what went from the other.
        AllTabsViewTest.layOut(home);
        assertEquals(items - 1, AllTabsViewTest.itemsShown(home));
        assertEquals(List.of("https://theirs/"), other.urls());
        assertEquals(List.of("https://mine/", "https://mine2/"), w.urls());
        assertEquals(List.of("https://theirs2/"), mArchive.archivedUrls());
        assertEquals(space, mArchive.entries.get(0).space);
        assertTrue(mArchive.savedSpacesArchivedNow.isEmpty());
    }

    // Another window is still restoring its tabs, and may be about to show the space on screen:
    // its saved tabs are left alone, by Archive now and by a pass, until it has.
    @Test
    public void aSpaceWhoseWindowIsStillRestoringIsLeftAlone() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        mFakeStore.of("w").add(saved("https://w1/", false));
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        doReturn(false).when(other.selector).isTabStateInitialized();
        other.restored(other.tab("https://w1/", false)).start();
        mArchive.savedSpacesArchived.clear();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        w.shell.homeForTesting().scrollToSpace("w");
        AllTabsViewTest.layOut(w.shell.homeForTesting());
        w.shell.onPanelAction(PagePanel.Action.ARCHIVE_NOW);
        assertTrue(mArchive.savedSpacesArchivedNow.isEmpty());
        w.shell.archiveUnusedTabs();
        assertFalse(mArchive.savedSpacesArchived.contains("w"));
        assertTrue(mArchive.savedSpacesArchived.contains("c"));
    }

    // ✕ on another space's page of home: the space's saved tabs lose that one, and home lists the
    // others. The space's shown tab gone, another of its tabs is.
    @Test
    public void closingATabOfASavedSpaceTakesItFromItsSavedTabs() {
        useFakes();
        SpaceStore.SavedTab c1 = looseSaved("https://c1/", "s1");
        c1.active = true;
        SpaceStore.SavedTab c2 = looseSaved("https://c2/", "s2");
        mFakeStore.of("c").addAll(List.of(c1, c2, looseSaved("https://c3/", "s3")));
        mFakeStore.of("c").get(2).lastUsedMs = 5;
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        home.scrollToSpace("c");
        AllTabsViewTest.layOut(home);
        int items = AllTabsViewTest.itemsShown(home);
        List<TabInfo> listed = w.shell.tabsOfSpace("c");
        w.shell.closeInSpace("c", 0, listed.get(0));
        assertEquals(List.of("https://c2/", "https://c3/"), mFakeStore.urls("c"));
        assertFalse(mFakeStore.of("c").get(0).active);
        assertTrue(mFakeStore.of("c").get(1).active);
        AllTabsViewTest.layOut(home);
        assertEquals("c", AllTabsViewTest.pageShown(home));
        assertEquals(items - 1, AllTabsViewTest.itemsShown(home));
        // Twice, from a page drawn before the first: nothing else goes.
        w.shell.closeInSpace("c", 0, listed.get(0));
        assertEquals(List.of("https://c2/", "https://c3/"), mFakeStore.urls("c"));
        // The window's own space and its tabs are left alone.
        assertEquals("a", w.shell.currentSpaceId());
        assertEquals(List.of("https://mine/"), w.urls());
        // The closed one stays closed once the space is shown.
        w.shell.switchTo("c");
        assertEquals(List.of("https://c2/", "https://c3/"), w.urls());
    }

    // The space on screen is open in another window: home lists its tabs as they are there, and ✕
    // is that window's own: a pinned tab that is awake goes to sleep, a sleeping one goes.
    @Test
    public void closingATabOfASpaceAnotherWindowShowsClosesItThere() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab pin = other.tab("https://pin/", true);
        Tab theirs = other.tab("https://theirs/", false);
        Tab blank = other.tab("chrome-native://newtab/", false);
        other.restored(theirs, pin, blank);
        other.closesAsChromium().start();
        String space = other.shell.currentSpaceId();
        List<TabInfo> listed = w.shell.tabsOfSpace(space);
        // A blank tab isn't listed, as it isn't saved.
        assertEquals(2, listed.size());
        assertEquals(theirs.getId(), listed.get(0).id);
        assertFalse(listed.get(1).asleep);
        w.shell.closeInSpace(space, 1, listed.get(1));
        verify(pin).discard();
        assertTrue(other.tabs.contains(pin));
        listed = w.shell.tabsOfSpace(space);
        assertTrue(listed.get(1).asleep);
        ShadowSystemClock.advanceBy(Duration.ofMillis(PinnedSleeper.DOUBLE_TAP_MS));
        w.shell.closeInSpace(space, 1, listed.get(1));
        assertFalse(other.tabs.contains(pin));
        w.shell.closeInSpace(space, 0, listed.get(0));
        assertFalse(other.tabs.contains(theirs));
        assertEquals(List.of("https://mine/"), w.urls());
    }

    // Chromium tells of a page loaded as it unloads one: the empty page left in its place, with the
    // tab's own to be loaded again. The tab closed by its ✕ sleeps on, until its page loads.
    @Test
    public void aPinnedTabSleepsOnAsItsPageUnloads() {
        useFakes();
        Window w = new Window("Default");
        Tab pin = w.tab("https://pin/", true);
        w.restored(pin, w.tab("https://a1/", false));
        w.closesAsChromium().start();
        assertFalse(w.shell.snapshot().get(0).asleep);
        w.shell.closeFromHome(pin.getId(), /* incognito= */ false);
        verify(pin).discard();
        doReturn(true).when(pin).needsReload();
        for (TabObserver o : observersOf(pin)) o.onPageLoadFinished(pin, pin.getUrl());
        assertTrue(w.shell.snapshot().get(0).asleep);
        doReturn(false).when(pin).needsReload();
        for (TabObserver o : observersOf(pin)) o.onPageLoadFinished(pin, pin.getUrl());
        assertFalse(w.shell.snapshot().get(0).asleep);
    }

    // A tab closed there from here, where nobody sees that window: Chromium's question for a group's
    // last tab isn't asked, the incognito tabs it shows stay, and it is saved at once, since leaving
    // the app saves only the window in front.
    @Test
    public void closingATabInAWindowBehindLeavesNothingOpen() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab pin = other.tab("https://pin/", true);
        Tab theirs = other.tab("https://theirs/", false);
        other.restored(pin, theirs);
        other.switchesModels(other.tab("https://secret/", false)).closesAsChromium().start();
        other.selector.selectModel(true);
        String space = other.shell.currentSpaceId();
        w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
        verify(pin).discard();
        assertTrue(other.selector.isIncognitoSelected());
        w.shell.closeInSpace(space, 1, w.shell.tabsOfSpace(space).get(1));
        verify(other.remover).closeTabs(any(TabClosureParams.class), eq(false));
        assertEquals(List.of("https://pin/"), mFakeStore.urls(space));
        assertTrue(other.selector.isIncognitoSelected());
    }

    // Nor does it take home's page of the incognito tabs from that window, with some open or none.
    @Test
    public void closingATabInAWindowBehindKeepsItsIncognitoPage() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        for (boolean some : new boolean[] {true, false}) {
            Window other = new Window("Profile 1");
            Tab pin = other.tab("https://pin/", true);
            other.restored(pin, other.tab("https://theirs/", false));
            other.switchesModels(
                    some ? new Tab[] {other.tab("https://secret/", false)} : new Tab[0]);
            other.closesAsChromium().start();
            other.shell.openIncognitoTabs();
            String space = other.shell.currentSpaceId();
            w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
            verify(pin).discard();
            assertTrue(other.selector.isIncognitoSelected());
            AllTabsView home = other.shell.homeForTesting();
            assertNotNull(home);
            assertTrue(home.isShown());
            assertTrue(home.isIncognito());
            other.shell.destroy();
            other.shell = null;
            // The next one's tabs are its own, not an older window's.
            mFakeStore.windowTabs.clear();
        }
    }

    // Closing a tab for good there, the shown one or another, wakes no sleeping tab: that window
    // still shows the tab it did, or an awake one, under its incognito tabs, some open or none.
    @Test
    public void closingATabBehindTheIncognitoTabsWakesNone() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        for (boolean some : new boolean[] {true, false}) {
            Window other = new Window("Profile 1");
            Tab asleep = other.tab("https://pin/", true);
            Tab another = other.tab("https://pin2/", true);
            Tab shown = other.tab("https://shown/", false);
            Tab closed = other.tab("https://closed/", false);
            Tab awake = other.tab("https://awake/", false);
            doReturn(90L).when(awake).getTimestampMillis();
            other.restored(asleep, another, shown, closed, awake);
            other.switchesModels(
                    some ? new Tab[] {other.tab("https://secret/", false)} : new Tab[0]);
            other.closesAsChromium().start();
            other.select(other.tabs.indexOf(shown));
            LbPhoneShell.TabExtra first = other.shell.extra(asleep);
            LbPhoneShell.TabExtra second = other.shell.extra(another);
            first.asleep = true;
            second.asleep = true;
            other.shell.openIncognitoTabs();
            String space = other.shell.currentSpaceId();
            for (Tab closing : new Tab[] {closed, shown}) {
                int at = other.tabs.indexOf(closing);
                w.shell.closeInSpace(space, at, w.shell.tabsOfSpace(space).get(at));
                assertFalse(other.tabs.contains(closing));
                assertSame(closing == shown ? awake : shown, other.shown());
                assertTrue(first.asleep && second.asleep);
                assertTrue(other.selector.isIncognitoSelected());
                assertTrue(homeIsShown(other));
                assertTrue(other.shell.homeForTesting().isIncognito());
            }
            // While Chromium has an incognito tab to show, nor does a sleeping one that was shown
            // last as it closes itself, or as the awake one closes with only sleeping ones left.
            for (Tab closing : some ? new Tab[] {asleep, awake} : new Tab[0]) {
                int at = other.tabs.indexOf(closing);
                other.index = at;
                w.shell.closeInSpace(space, at, w.shell.tabsOfSpace(space).get(at));
                assertFalse(other.tabs.contains(closing));
                assertTrue(first.asleep && second.asleep);
                assertTrue(other.selector.isIncognitoSelected());
            }
            other.shell.destroy();
            other.shell = null;
            mFakeStore.windowTabs.clear();
        }
    }

    // Nor does it end a search for a new incognito tab being typed there, as showing a tab does.
    @Test
    public void closingATabBehindTheIncognitoTabsKeepsWhatIsTyped() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab shown = other.tab("https://shown/", false);
        other.restored(shown, other.tab("https://awake/", false));
        other.switchesModels(other.tab("https://secret/", false)).closesAsChromium().start();
        other.selector.selectModel(true);
        app.littlebrowser.lb.search.NewTabSearch.start(other.activity);
        String space = other.shell.currentSpaceId();
        w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
        assertFalse(other.tabs.contains(shown));
        assertTrue(other.selector.isIncognitoSelected());
        verify(other.selector, never()).selectModel(false);
        app.littlebrowser.lb.search.NewTabSearch.end(other.activity);
    }

    // Home here was drawn before the tab there changed: ✕ of a pinned tab that was awake doesn't
    // remove it once it sleeps, there or once that window has gone, and one that has closed takes
    // no other tab on its address along. Home shows them as they are.
    @Test
    public void aStaleCloseButtonDoesNoMoreThanItSaid() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab pin = other.tab("https://pin/", true);
        Tab twin = other.tab("https://twin/", true);
        Tab same = other.tab("https://twin/", true);
        other.restored(pin, twin, same, other.tab("https://theirs/", false));
        other.closesAsChromium().start();
        String space = other.shell.currentSpaceId();
        List<TabInfo> listed = w.shell.tabsOfSpace(space);
        other.shell.extra(pin).asleep = true;
        w.shell.closeInSpace(space, 0, listed.get(0));
        assertTrue(other.tabs.contains(pin));
        listed.get(1).syncId = "";
        other.close(List.of(twin));
        w.shell.closeInSpace(space, 1, listed.get(1));
        assertTrue(other.tabs.contains(same));
        verify(same, never()).discard();
        other.shell.saveNow();
        for (TabModelSelectorObserver o : new ArrayList<>(other.selectorObservers)) {
            o.onDestroyed();
        }
        w.shell.closeInSpace(space, 0, listed.get(0));
        assertTrue(mFakeStore.urls(space).contains("https://pin/"));
        // Drawn again, its − does.
        w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
        assertFalse(mFakeStore.urls(space).contains("https://pin/"));
    }

    // Home lists other windows' tabs: it follows them as they are saved, and as a window goes.
    @Test
    public void homeFollowsTheOtherWindowsTabs() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab theirs = other.tab("https://theirs/", false);
        other.restored(other.tab("https://t1/", false), theirs).start();
        String space = other.shell.currentSpaceId();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        home.scrollToSpace(space);
        AllTabsViewTest.layOut(home);
        int items = AllTabsViewTest.itemsShown(home);
        other.close(List.of(theirs));
        other.shell.saveNow();
        AllTabsViewTest.layOut(home);
        assertEquals(items - 1, AllTabsViewTest.itemsShown(home));
        // A blank tab goes on to a page as the window goes: listed as it is saved.
        other.add(other.tab("https://last/", false));
        for (TabModelSelectorObserver o : new ArrayList<>(other.selectorObservers)) {
            o.onDestroyed();
        }
        AllTabsViewTest.layOut(home);
        assertEquals(items, AllTabsViewTest.itemsShown(home));
    }

    // A tab listed on another space's page is shown by its place among that window's tabs, blank
    // ones, which aren't listed, counted: it has gone on to another page since it was listed.
    @Test
    public void aTabListedWithoutBlankTabsIsShownInItsWindow() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab moved = other.tab("https://t1/", false);
        other.restored(
                        other.tab("https://t0/", false),
                        other.tab("chrome-native://newtab/", false),
                        moved)
                .start();
        String space = other.shell.currentSpaceId();
        assertEquals("https://t1/", w.shell.tabsOfSpace(space).get(1).url);
        doReturn(address("https://elsewhere/")).when(moved).getUrl();
        w.shell.showTab(space, 1, "https://t1/");
        assertEquals(2, other.index);
    }

    // The only pinned tab of a space, removed there from another window's home while no window
    // showed it: its own window, back from before that, closes it too.
    @Test
    public void aPinnedTabRemovedWhileItsWindowWasClosedStaysRemoved() {
        useFakes();
        Window before = new Window("Default");
        Tab pin = before.tab("https://pin/", true);
        before.restored(pin).start();
        before.shell.saveNow();
        for (TabModelSelectorObserver o : new ArrayList<>(before.selectorObservers)) {
            o.onDestroyed();
        }
        Window other = new Window("Profile 1");
        other.restored(other.tab("https://theirs/", false)).start();
        other.shell.closeInSpace("a", 0, other.shell.tabsOfSpace("a").get(0));
        assertTrue(mFakeStore.of("a").isEmpty());
        before.shell.destroy();
        Window w = new Window("Default");
        w.pinned.add(pin);
        w.restored(pin).start();
        assertEquals("a", w.shell.currentSpaceId());
        assertFalse(w.tabs.contains(pin));
        assertTrue(mFakeStore.of("a").isEmpty());
    }

    // That window is going, and has saved its tabs for the last time: they go from there. One still
    // restoring may be about to show the space, whose saved tabs are left alone until it has.
    @Test
    public void closingATabOfAWindowThatComesOrGoes() {
        useFakes();
        mFakeStore.of("w").add(looseSaved("https://w1/", "s1"));
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        doReturn(false).when(other.selector).isTabStateInitialized();
        other.restored(other.tab("https://w1/", false)).start();
        TabInfo listed = w.shell.tabsOfSpace("w").get(0);
        w.shell.closeInSpace("w", 0, listed);
        assertEquals(List.of("https://w1/"), mFakeStore.urls("w"));
        for (TabModelSelectorObserver o : new ArrayList<>(other.selectorObservers)) {
            o.onTabStateInitialized();
        }
        assertEquals("w", other.shell.currentSpaceId());
        for (TabModelSelectorObserver o : new ArrayList<>(other.selectorObservers)) {
            o.onDestroyed();
        }
        w.shell.closeInSpace("w", 0, listed);
        assertEquals(List.of(), mFakeStore.urls("w"));
    }

    /** {@code w}'s captures give {@code picture}: Chromium's thumbnail of the shown tab. */
    private void capturesGive(Bitmap picture) {
        doAnswer(
                        i -> {
                            i.<Callback<Bitmap>>getArgument(2).onResult(picture);
                            return null;
                        })
                .when(mThumbnails)
                .cacheTabThumbnailWithCallback(any(), eq(true), any());
    }

    private static Bitmap picture() {
        return Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888);
    }

    /** The preview {@code w}'s home has for the tab at {@code index} of {@code space}. */
    private static @Nullable Bitmap preview(Window w, String space, int index) {
        List<TabInfo> tabs =
                space.equals(w.shell.currentSpaceId())
                        ? w.shell.snapshot()
                        : w.shell.tabsOfSpace(space);
        List<Bitmap> got = new ArrayList<>();
        w.shell.loadPreview(tabs.get(index), got::add);
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(1, got.size());
        return got.get(0);
    }

    // A card's preview is Chromium's capture of its tab, never read from Chromium's own cache. It
    // stays the tab's as the space is left, whose tabs are only saved then, and once it is shown
    // again, though Chromium's tabs are other ones.
    @Test
    public void aTabKeepsItsPreviewAcrossSpaces() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false), w.tab("https://a2/", false));
        w.captures = mThumbnails;
        w.start();
        assertNull(preview(w, "a", 0));
        Bitmap taken = picture();
        capturesGive(taken);
        w.shell.capturePreview();
        assertSame(taken, preview(w, "a", 0));
        assertNull(preview(w, "a", 1));
        w.shell.switchTo("c");
        assertSame(taken, preview(w, "a", 0));
        w.shell.switchTo("a");
        assertSame(taken, preview(w, "a", 0));
        assertNull(preview(w, "a", 1));
        verify(mThumbnails, never()).getTabThumbnailWithCallback(anyInt(), any(), any());
    }

    // A tab just opened isn't saved yet: its preview is under the id it is then saved with.
    @Test
    public void aNewTabsPreviewIsItsOwnOnceSaved() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false));
        w.captures = mThumbnails;
        w.start();
        w.add(w.tab("https://new/", false));
        w.select(1);
        Bitmap taken = picture();
        capturesGive(taken);
        w.shell.capturePreview();
        w.shell.saveNow();
        assertSame(taken, preview(w, "a", 1));
        w.shell.switchTo("c");
        assertEquals("https://new/", mFakeStore.urls("a").get(1));
        assertSame(taken, preview(w, "a", 1));
    }

    // A tab closed in any way loses its preview, though one with its id comes back (restored from
    // another device, say): in the shown space, in another one, and with its space.
    @Test
    public void aClosedTabsPreviewGoes() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false), w.tab("https://a2/", false));
        w.captures = mThumbnails;
        w.closesAsChromium().start();
        capturesGive(picture());
        w.shell.capturePreview();
        w.select(1);
        w.shell.capturePreview();
        List<SpaceStore.SavedTab> before = new ArrayList<>(mFakeStore.of("a"));
        assertNotNull(preview(w, "a", 0));
        assertNotNull(preview(w, "a", 1));
        w.shell.closeFromHome(w.tabs.get(0).getId(), /* incognito= */ false);
        w.shell.saveNow();
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        w.shell.switchTo("c");
        mFakeStore.tabs.put("a", new ArrayList<>(before));
        assertNull(preview(w, "a", 0));
        assertNotNull(preview(w, "a", 1));
        // ✕ on that space's page.
        w.shell.closeInSpace("a", 1, w.shell.tabsOfSpace("a").get(1));
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        mFakeStore.tabs.put("a", new ArrayList<>(before));
        assertNull(preview(w, "a", 1));

        // c's tab, then c itself.
        mFakeStore.of("a").clear();
        w.add(w.tab("https://c1/", false));
        w.select(w.tabs.size() - 1);
        w.shell.capturePreview();
        w.shell.saveNow();
        w.shell.switchTo("a");
        before = new ArrayList<>(mFakeStore.of("c"));
        int last = before.size() - 1;
        assertNotNull(preview(w, "c", last));
        mFakeStore.remove("c");
        w.shell.spacesChanged();
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        mFakeStore.add("c", "Default");
        mFakeStore.tabs.put("c", before);
        assertNull(preview(w, "c", last));
    }

    // Two windows: what the other one shows keeps its previews, though it hasn't saved it yet.
    @Test
    public void anotherWindowsPreviewsStay() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        other.restored(other.tab("https://theirs/", false));
        other.captures = mThumbnails;
        other.start();
        other.add(other.tab("https://new/", false));
        other.select(1);
        Bitmap taken = picture();
        capturesGive(taken);
        other.shell.capturePreview();
        w.shell.saveNow();
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
                1, java.util.concurrent.TimeUnit.MILLISECONDS);
        assertSame(taken, preview(w, other.shell.currentSpaceId(), 1));
    }

    // No picture is taken of an incognito tab or of a blank one, nor kept of one that closed before
    // it came, nor before the window knows its tabs.
    @Test
    public void whatHasNoPreview() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a1/", false);
        w.restored(tab, w.tab("chrome-native://newtab/", false));
        w.captures = mThumbnails;
        doReturn(false).when(w.selector).isTabStateInitialized();
        w.start();
        capturesGive(picture());
        w.shell.capturePreview();
        for (TabModelSelectorObserver o : new ArrayList<>(w.selectorObservers)) {
            o.onTabStateInitialized();
        }
        doReturn(true).when(tab).isIncognitoBranded();
        w.shell.capturePreview();
        doReturn(false).when(tab).isIncognitoBranded();
        w.select(1);
        w.shell.capturePreview();
        verify(mThumbnails, never()).cacheTabThumbnailWithCallback(any(), anyBoolean(), any());
        w.select(0);
        doReturn(true).when(tab).isDestroyed();
        w.shell.capturePreview();
        verify(mThumbnails).cacheTabThumbnailWithCallback(eq(tab), eq(true), any());
        assertNull(preview(w, "a", 0));
    }

    // Browsing data deleted from Settings, over home: home shows its cards without previews.
    @Test
    public void homeDropsThePreviewsDeletedWithBrowsingData() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false));
        w.captures = mThumbnails;
        w.start();
        capturesGive(picture());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        AllTabsViewTest.layOut(home);
        assertNotNull(AllTabsViewTest.firstPreview(home));
        TabPreviews.get().onBrowsingDataDeleted(new int[] {BrowsingDataType.HISTORY}, true);
        RobolectricUtil.runAllBackgroundAndUi();
        AllTabsViewTest.layOut(home);
        assertNull(AllTabsViewTest.firstPreview(home));
    }

    /** What Chromium's captures were asked for, to be answered later. */
    private List<Callback<Bitmap>> capturesWait() {
        List<Callback<Bitmap>> asked = new ArrayList<>();
        doAnswer(i -> asked.add(i.getArgument(2)))
                .when(mThumbnails)
                .cacheTabThumbnailWithCallback(any(), eq(true), any());
        return asked;
    }

    private static GURL address(String url) {
        GURL gurl = mock(GURL.class);
        doReturn(url).when(gurl).getSpec();
        return gurl;
    }

    private static void waitForCapture() {
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
                1500, java.util.concurrent.TimeUnit.MILLISECONDS);
        RobolectricUtil.runAllBackgroundAndUi();
    }

    // A site typed over a page is the tab's address at once, while the old page still shows: the
    // picture is the old page's, and is the new site's only once that shows.
    @Test
    public void aPreviewIsOfThePageThatShows() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a.example/", false);
        w.restored(tab);
        w.captures = mThumbnails;
        w.start();
        Bitmap taken = picture();
        capturesGive(taken);
        GURL a = address("https://a.example/");
        GURL b = address("https://b.example/");
        doReturn(b).when(tab).getUrl();
        w.shell.capturePreview();
        assertNull(preview(w, "a", 0));
        doReturn(a).when(tab).getUrl();
        assertSame(taken, preview(w, "a", 0));
        WebContents contents = tab.getWebContents();
        doReturn(b).when(tab).getUrl();
        doReturn(b).when(contents).getLastCommittedUrl();
        w.shell.capturePreview();
        assertSame(taken, preview(w, "a", 0));
    }

    // A tab that shows no page of its own right now keeps the preview it has: one still blank as it
    // loads, one that isn't loaded, an error, a crashed page. Chromium's own pages are there at once.
    @Test
    public void aTabThatShowsNoPageKeepsItsPreview() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a.example/", false);
        w.restored(tab);
        w.captures = mThumbnails;
        w.start();
        Bitmap taken = picture();
        capturesGive(taken);
        w.shell.capturePreview();
        capturesGive(picture());
        WebContents contents = tab.getWebContents();
        doReturn(false).when(mRules).hasPainted(contents);
        w.shell.capturePreview();
        doReturn(true).when(mRules).hasPainted(contents);
        doReturn(null).when(tab).getWebContents();
        w.shell.capturePreview();
        doReturn(contents).when(tab).getWebContents();
        doReturn(true).when(tab).isShowingErrorPage();
        w.shell.capturePreview();
        doReturn(false).when(tab).isShowingErrorPage();
        doReturn(true).when(tab).isShowingCustomView();
        w.shell.capturePreview();
        doReturn(false).when(tab).isShowingCustomView();
        assertSame(taken, preview(w, "a", 0));
        verify(mThumbnails, times(1)).cacheTabThumbnailWithCallback(any(), eq(true), any());
        doReturn(false).when(mRules).hasPainted(contents);
        doReturn(true).when(tab).isNativePage();
        w.shell.capturePreview();
        assertNotEquals(taken, preview(w, "a", 0));
    }

    // Chromium had nothing to capture (the window went behind another app): the tab keeps its
    // preview.
    @Test
    public void noCaptureKeepsTheOldPreview() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false));
        w.captures = mThumbnails;
        w.start();
        Bitmap taken = picture();
        capturesGive(taken);
        w.shell.capturePreview();
        capturesGive(null);
        w.shell.capturePreview();
        assertSame(taken, preview(w, "a", 0));
    }

    // A capture may take seconds. Browsing data deleted meanwhile, or the tab gone on to another
    // site, it isn't kept.
    @Test
    public void aCaptureThatComesTooLateIsDropped() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a.example/", false);
        w.restored(tab);
        w.captures = mThumbnails;
        w.start();
        List<Callback<Bitmap>> asked = capturesWait();
        w.shell.capturePreview();
        TabPreviews.get().onBrowsingDataDeleted(new int[] {BrowsingDataType.CACHE}, true);
        asked.get(0).onResult(picture());
        assertNull(preview(w, "a", 0));
        w.shell.capturePreview();
        GURL b = address("https://b.example/");
        WebContents contents = tab.getWebContents();
        doReturn(b).when(tab).getUrl();
        doReturn(b).when(contents).getLastCommittedUrl();
        asked.get(1).onResult(picture());
        assertNull(preview(w, "a", 0));
        w.shell.capturePreview();
        asked.get(2).onResult(picture());
        assertNotNull(preview(w, "a", 0));
    }

    // Home is up as a capture comes: its card shows it, in every window.
    @Test
    public void homeShowsACaptureThatComesLate() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false));
        w.captures = mThumbnails;
        w.start();
        List<Callback<Bitmap>> asked = capturesWait();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        AllTabsViewTest.layOut(home);
        assertNull(AllTabsViewTest.firstPreview(home));
        asked.get(0).onResult(picture());
        AllTabsViewTest.layOut(home);
        assertNotNull(AllTabsViewTest.firstPreview(home));
    }

    // The shown tab's preview is taken a while after it is shown (it may have loaded before, in the
    // background), after its page loads, and after it goes on within the page or back, which load
    // nothing; the tab left before that isn't captured from the one shown now.
    @Test
    public void theShownTabIsCapturedOnceItHasDrawn() {
        useFakes();
        Window w = new Window("Default");
        Tab a = w.tab("https://a1/", false);
        Tab b = w.tab("https://a2/", false);
        w.restored(a, b);
        w.captures = mThumbnails;
        w.start();
        waitForCapture();
        org.mockito.Mockito.clearInvocations(mThumbnails);
        w.select(1);
        verify(mThumbnails, never()).cacheTabThumbnailWithCallback(any(), anyBoolean(), any());
        waitForCapture();
        verify(mThumbnails, times(1)).cacheTabThumbnailWithCallback(eq(b), eq(true), any());

        List<TabObserver> onB = observersOf(b);
        for (TabObserver o : onB) o.onPageLoadFinished(b, b.getUrl());
        waitForCapture();
        verify(mThumbnails, times(2)).cacheTabThumbnailWithCallback(eq(b), eq(true), any());
        NavigationHandle navigation = mock(NavigationHandle.class);
        for (TabObserver o : onB) o.onDidFinishNavigationInPrimaryMainFrame(b, navigation);
        waitForCapture();
        verify(mThumbnails, times(2)).cacheTabThumbnailWithCallback(eq(b), eq(true), any());
        doReturn(true).when(navigation).hasCommitted();
        for (TabObserver o : onB) o.onDidFinishNavigationInPrimaryMainFrame(b, navigation);
        waitForCapture();
        verify(mThumbnails, times(3)).cacheTabThumbnailWithCallback(eq(b), eq(true), any());

        // b loads and a is shown: one capture, of a.
        for (TabObserver o : onB) o.onPageLoadFinished(b, b.getUrl());
        w.select(0);
        waitForCapture();
        verify(mThumbnails, times(1)).cacheTabThumbnailWithCallback(eq(a), eq(true), any());
        verify(mThumbnails, times(3)).cacheTabThumbnailWithCallback(eq(b), eq(true), any());
    }

    // A page that keeps changing its address without loading anything, as a map does while it moves,
    // is captured all the same; one that goes to another page is once that has had its time to draw.
    @Test
    public void aPageThatKeepsChangingItsAddressIsCaptured() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a1/", false);
        w.restored(tab);
        w.captures = mThumbnails;
        w.start();
        waitForCapture();
        org.mockito.Mockito.clearInvocations(mThumbnails);
        NavigationHandle navigation = mock(NavigationHandle.class);
        doReturn(true).when(navigation).hasCommitted();
        for (boolean within : new boolean[] {false, true}) {
            doReturn(within).when(navigation).isSameDocument();
            for (int i = 0; i < 4; i++) {
                for (TabObserver o : observersOf(tab)) {
                    o.onDidFinishNavigationInPrimaryMainFrame(tab, navigation);
                }
                org.robolectric.shadows.ShadowLooper.idleMainLooper(
                        500, java.util.concurrent.TimeUnit.MILLISECONDS);
            }
            verify(mThumbnails, times(within ? 1 : 0))
                    .cacheTabThumbnailWithCallback(eq(tab), eq(true), any());
        }
    }

    // The spaces sheet and the search lead to other tabs, and a hidden tab can't be captured: its
    // preview is taken as they open, but over home, which took it itself.
    @Test
    public void theTabIsCapturedBeforeItMayBeLeft() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false));
        w.captures = mThumbnails;
        android.view.ViewGroup toolbar = toolbar(w.activity);
        w.start(toolbar.getChildAt(0));
        org.mockito.Mockito.clearInvocations(mThumbnails);
        assertTrue(LbPhoneShell.onSpaceButton(w.activity));
        verify(mThumbnails, times(1)).cacheTabThumbnailWithCallback(any(), eq(true), any());
        moveFocus(w.activity, null, addressIn(toolbar));
        verify(mThumbnails, times(2)).cacheTabThumbnailWithCallback(any(), eq(true), any());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        verify(mThumbnails, times(3)).cacheTabThumbnailWithCallback(any(), eq(true), any());
        assertTrue(LbPhoneShell.onSpaceButton(w.activity));
        verify(mThumbnails, times(3)).cacheTabThumbnailWithCallback(any(), eq(true), any());
    }

    // A tablet's sidebar lists the tabs, without pictures: none is taken but as home opens. While
    // the sidebar is hidden home may be next, as on a phone.
    @Test
    public void noPreviewIsTakenWhileTheSidebarListsTheTabs() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false), w.tab("https://a2/", false));
        w.captures = mThumbnails;
        SidebarSpacesTest.Rail rail = new SidebarSpacesTest.Rail(w.activity);
        rail.decorate();
        w.start();
        w.select(1);
        waitForCapture();
        assertTrue(LbPhoneShell.onSpaceButton(w.activity));
        verify(mThumbnails, never()).cacheTabThumbnailWithCallback(any(), anyBoolean(), any());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        verify(mThumbnails, times(1)).cacheTabThumbnailWithCallback(any(), eq(true), any());
        rail.rail.setVisibility(View.GONE);
        w.select(0);
        waitForCapture();
        verify(mThumbnails, times(2)).cacheTabThumbnailWithCallback(any(), eq(true), any());
    }

    /** A picture no tab has: whether it is there says whether the clean-up ran. */
    private static void putStray() {
        TabPreviews.get().put("stray", "", picture());
    }

    private static boolean strayIsThere() {
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        boolean[] there = {false};
        TabPreviews.get().load("stray", "", bitmap -> there[0] = bitmap != null);
        RobolectricUtil.runAllBackgroundAndUi();
        return there[0];
    }

    // The clean-up reads every space's tabs: it runs as a tab goes, not at each save of a page or
    // title that changed.
    @Test
    public void previewsAreCleanedUpOnlyWhenATabWent() {
        useFakes();
        Window w = new Window("Default");
        Tab a = w.tab("https://a1/", false);
        w.restored(a, w.tab("https://a2/", false), w.tab("https://p/", true)).start();
        assertFalse(strayIsThere());
        putStray();
        doReturn("Another title").when(a).getTitle();
        w.shell.saveNow();
        w.add(w.tab("https://a3/", false));
        w.shell.saveNow();
        assertTrue(strayIsThere());
        w.close(List.of(a));
        w.shell.saveNow();
        assertFalse(strayIsThere());
    }

    // The tabs that go from spaces no window shows are cleaned up after too: archived there (on the
    // timer, and with Archive now), closed on another device, and gone with their profile, though
    // its window goes with it.
    @Test
    public void previewsAreCleanedUpAfterTabsNoWindowShows() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        mArchive.archiveSaved = id -> 1;
        assertFalse(strayIsThere());
        putStray();
        w.shell.archiveUnusedTabs();
        assertFalse(strayIsThere());

        putStray();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        w.shell.homeForTesting().scrollToSpace("c");
        w.shell.onPanelAction(PagePanel.Action.ARCHIVE_NOW);
        assertEquals(List.of("c"), mArchive.savedSpacesArchivedNow);
        assertFalse(strayIsThere());

        putStray();
        LbPhoneShell.PINNED_TABS_SHELL.saveShownSpaces();
        assertFalse(strayIsThere());

        putStray();
        doReturn(true).when(mProfiles).canDelete("Default");
        assertTrue(LbPhoneShell.deleteProfile("Default"));
        w.shell.destroy();
        assertFalse(strayIsThere());
    }

    // The incognito tabs' page shows no space: its panel has no Archive now.
    @Test
    public void theIncognitoTabsPageHasNoArchiveNow() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://shown/", false), w.tab("https://lone/", false));
        w.switchesModels().start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        assertTrue(
                PagePanel.tabItems(w.shell.panelState()).contains(PagePanel.Action.ARCHIVE_NOW));
        w.shell.openIncognitoTabs();
        assertFalse(
                PagePanel.tabItems(w.shell.panelState()).contains(PagePanel.Action.ARCHIVE_NOW));
    }

    // Nor has an incognito new tab, which has no home.
    @Test
    public void anIncognitoNewTabHasNoArchiveNow() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://shown/", false), w.tab("https://lone/", false));
        w.switchesModels(w.tab("chrome-native://newtab/", false)).start();
        w.selector.selectModel(true);
        assertNull(w.shell.homeForTesting());
        assertFalse(
                PagePanel.tabItems(w.shell.panelState()).contains(PagePanel.Action.ARCHIVE_NOW));
    }

    // A tab's last use is saved with it, and a tab made from a saved one keeps it until shown;
    // being shown counts from then.
    @Test
    public void aTabsLastUseIsSavedAndCarriedIntoTheTabMadeFromIt() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        Window w = new Window("Default");
        w.restored(used(w.tab("https://a1/", false), 1234L)).start();
        assertEquals(1234L, mFakeStore.of("a").get(0).lastUsedMs);
        SpaceStore.SavedTab shownThere = saved("https://c1/", false);
        shownThere.active = true;
        shownThere.lastUsedMs = OLD;
        SpaceStore.SavedTab old = saved("https://c2/", false);
        old.lastUsedMs = OLD;
        mFakeStore.of("c").add(shownThere);
        mFakeStore.of("c").add(old);
        w.shell.switchTo("c");
        // The unused one went as the space came in; the shown one stays with its saved use.
        assertEquals(Arrays.asList("https://c1/"), w.urls());
        assertEquals(Arrays.asList("https://c2/"), mArchive.archivedUrls());
        assertEquals(OLD, w.shell.snapshot().get(0).lastUsedMs);
        Tab c1 = w.tabs.get(0);
        ArgumentCaptor<TabObserver> watched = ArgumentCaptor.forClass(TabObserver.class);
        verify(c1, org.mockito.Mockito.atLeastOnce()).addObserver(watched.capture());
        for (TabObserver o : watched.getAllValues()) o.onTimestampChanged(c1, 9999L);
        assertEquals(9999L, w.shell.snapshot().get(0).lastUsedMs);
    }

    // Restoring a row: its tabs come back into their space as today tabs, a group as the group,
    // the first shown, used now; they leave the archive.
    @Test
    public void restoringBringsAGroupBackWholeIntoItsSpace() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        String group = new Token(5, 6).toString();
        mArchive.put("t1", "https://trip1/", "c", group, 1);
        mArchive.put("t2", "https://trip2/", "c", group, 1);
        mArchive.put("t3", "https://lone/", "a", "", 2);
        long before = System.currentTimeMillis();
        w.shell.restoreArchived(new String[] {"t1", "t2"});
        assertEquals("c", w.shell.currentSpaceId());
        assertEquals(Arrays.asList("https://trip1/", "https://trip2/"), w.urls());
        // One group again, under a new id, and new sync ids: the old records were deleted, and a
        // deleted record never comes back.
        Token restoredGroup = w.groupOf.get(w.tabs.get(0));
        assertNotNull(restoredGroup);
        assertNotEquals(new Token(5, 6), restoredGroup);
        assertEquals(restoredGroup, w.groupOf.get(w.tabs.get(1)));
        assertEquals("https://trip1/", w.shown().getUrl().getSpec());
        assertEquals(Arrays.asList("https://lone/"), mArchive.archivedUrls());
        List<SpaceStore.SavedTab> saved = mFakeStore.of("c");
        assertEquals(36, saved.get(0).syncId.length());
        assertNotEquals("t1", saved.get(0).syncId);
        assertNotEquals("t2", saved.get(1).syncId);
        assertNotEquals(saved.get(0).syncId, saved.get(1).syncId);
        assertTrue(saved.get(0).lastUsedMs >= before);
        // A space that is gone: into the shown one.
        mArchive.put("t4", "https://orphan/", "gone", "", 3);
        w.shell.restoreArchived(new String[] {"t4"});
        assertEquals("c", w.shell.currentSpaceId());
        assertTrue(w.urls().contains("https://orphan/"));
    }

    // The menu's Archived tabs opens the list over the window; a row's tap restores it.
    @Test
    public void archivedTabsOpensFromTheMenuAndRestores() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        mArchive.put("t1", "https://lone/", "a", "", 1);
        assertTrue(LbPhoneShell.onMenuItem(w.activity, R.id.lb_menu_archived_tabs));
        ArchivedTabsScreen screen = w.shell.archivedTabsForTesting();
        assertNotNull(screen);
        assertTrue(screen.isShown());
        ArchivedTabsScreenTest.clickRow(screen, 0);
        assertFalse(screen.isShown());
        assertTrue(w.urls().contains("https://lone/"));
        assertTrue(mArchive.entries.isEmpty());
    }

    // Search lists the archived tabs it matches that Archived tabs lists, last; picking one
    // restores its row.
    @Test
    public void searchListsArchivedTabsAndRestoresThem() {
        useFakes();
        Matching.setNativesForTesting(
                new Matching.Natives() {
                    @Override
                    public double score(String query, String text) {
                        return text.contains(query) ? 1 : 0;
                    }

                    @Override
                    public double openTabBoost() {
                        return 0;
                    }

                    @Override
                    public int[] pickArchivedTabResults(double[] scores) {
                        int[] all = new int[scores.length];
                        for (int i = 0; i < all.length; i++) all[i] = i;
                        return all;
                    }

                    @Override
                    public boolean listsSpaceTabs(String windowProfile, String spaceProfile) {
                        return windowProfile.equals(spaceProfile);
                    }
                });
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        mArchive.spaceProfiles.put("a", "Default");
        mArchive.spaceProfiles.put("w", "Profile 1");
        mArchive.put("t1", "https://recipes.example/", "a", "", 1);
        mArchive.put("t2", "https://recipes.other/", "w", "", 2);
        // A tab of a space no longer here is found too, as Archived tabs lists it.
        mArchive.put("t3", "https://recipes.orphan/", "gone", "", 3);
        // But not one kept with another profile.
        mArchive.put("t4", "https://recipes.gone/", "gone", "", 4);
        mArchive.keptWith.put("t4", "Profile 1");
        List<TabSuggestions.Row> rows = w.shell.searchRows("recipes");
        assertEquals(2, rows.size());
        assertEquals("Title https://recipes.example/", rows.get(0).title);
        assertEquals("Archived · recipes.example", rows.get(0).subtitle);
        assertEquals("Title https://recipes.orphan/", rows.get(1).title);
        // An incognito search lists no tabs, open or archived.
        doReturn(true).when(w.selector).isIncognitoSelected();
        assertTrue(w.shell.searchRows("recipes").isEmpty());
        assertTrue(w.shell.searchRows("").isEmpty());
        doReturn(false).when(w.selector).isIncognitoSelected();
        rows.get(0).open.run();
        assertTrue(w.urls().contains("https://recipes.example/"));
        assertEquals(
                Arrays.asList(
                        "https://recipes.other/",
                        "https://recipes.orphan/",
                        "https://recipes.gone/"),
                mArchive.archivedUrls());
    }

    // A tab restored after a restart keeps its record's last use when that is later (another
    // device used it since): auto-archive here doesn't take it at once. (A record without a sync
    // id, which today tab sync leaves alone, shows it is the restore that takes it.)
    @Test
    public void aRestoredTabTakesItsRecordsLaterLastUse() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        long recent = System.currentTimeMillis() - 1000;
        SpaceStore.SavedTab there = saved("https://there/", false);
        there.lastUsedMs = recent;
        mFakeStore.of("a").add(saved("https://shown/", false));
        mFakeStore.of("a").add(there);
        Window w = new Window("Default");
        w.restored(
                        used(w.tab("https://shown/", false), OLD),
                        used(w.tab("https://there/", false), OLD))
                .start();
        assertEquals(List.of("https://shown/", "https://there/"), w.urls());
        assertTrue(mArchive.entries.isEmpty());
        assertEquals(recent, w.shell.snapshot().get(1).lastUsedMs);
    }

    // Nothing goes to the archive while "Tidy up unused tabs?" is unanswered, not as the window
    // opens nor on the timer; its answer runs the first pass.
    @Test
    public void nothingIsArchivedUntilTheQuestionIsAnswered() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        mArchive.asked = false;
        Window w = new Window("Default");
        w.restored(
                        used(w.tab("https://shown/", false), OLD),
                        used(w.tab("https://stale/", false), OLD))
                .start();
        w.shell.archiveUnusedTabs();
        assertEquals(List.of("https://shown/", "https://stale/"), w.urls());
        assertTrue(mArchive.entries.isEmpty());
        assertTrue(mArchive.savedSpacesArchived.isEmpty());
        List<String> next = new ArrayList<>();
        w.shell.askAutoArchive(() -> next.add("password manager"));
        AutoArchiveScreen question = w.shell.autoArchiveScreenForTesting();
        assertNotNull(question);
        assertTrue(next.isEmpty());
        question.use();
        assertEquals(List.of("https://shown/"), w.urls());
        assertEquals(List.of("https://stale/"), mArchive.archivedUrls());
        assertTrue(mArchive.savedSpacesArchived.contains("c"));
        assertEquals(List.of("password manager"), next);
    }

    // First run's questions after the search engine's come in order, each once the last is
    // answered: auto-archive's, auto-PiP's, the lock's, then the password manager.
    @Test
    @Config(sdk = 33) // the lock is from Android 11
    public void theQuestionsComeInOrderAfterTheSearchEngines() {
        useFakes();
        mArchive.asked = false;
        AutoPipScreenTest.FakeAutoPip autoPip = new AutoPipScreenTest.FakeAutoPip();
        AutoPip.setNativesForTesting(autoPip);
        BrowserLockTest.FakeLock lock = new BrowserLockTest.FakeLock();
        BrowserLock.setNativesForTesting(lock);
        Window w = new Window("Default");
        w.restored(w.tab("https://shown/", false)).start();
        List<String> next = new ArrayList<>();
        w.shell.askAfterTheSearchEngine(mock(Profile.class), () -> next.add("password manager"));
        AutoArchiveScreen archive = w.shell.autoArchiveScreenForTesting();
        assertNotNull(archive);
        assertNull(w.shell.autoPipScreenForTesting());
        archive.use();
        AutoPipScreen question = w.shell.autoPipScreenForTesting();
        assertNotNull(question);
        assertTrue(next.isEmpty());
        question.use();
        assertTrue(autoPip.asked);
        assertNull(w.shell.autoPipScreenForTesting());
        // The lock's, between it and the password manager.
        assertTrue(next.isEmpty());
        w.shell.browserLockScreenForTesting().use();
        assertTrue(lock.asked);
        assertNull(w.shell.browserLockScreenForTesting());
        assertEquals(List.of("password manager"), next);
        // Asked: the next window goes straight on.
        w.shell.askAutoPip(mock(Profile.class), () -> next.add("again"));
        assertNull(w.shell.autoPipScreenForTesting());
        assertEquals(List.of("password manager", "again"), next);
    }

    // Home over the shown tab covers it, so leaving the app doesn't shrink home into
    // picture-in-picture in place of its video; without home it doesn't.
    @Test
    public void homeCoversTheShownTab() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://shown/", false)).start();
        assertFalse(LbPhoneShell.coversShownTab(w.activity));
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        assertTrue(LbPhoneShell.coversShownTab(w.activity));
        assertFalse(LbPhoneShell.coversShownTab(null));
    }

    // Archived tabs follows the archive while it shows (here Archive now); a row whose tabs left
    // the archive meanwhile restores nothing and leaves the list up, without that row.
    @Test
    public void archivedTabsFollowsTheArchiveAndAGoneRowRestoresNothing() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://shown/", false), w.tab("https://other/", false)).start();
        mArchive.put("t1", "https://lone/", "a", "", 1);
        assertTrue(LbPhoneShell.onMenuItem(w.activity, R.id.lb_menu_archived_tabs));
        ArchivedTabsScreen screen = w.shell.archivedTabsForTesting();
        View root = screen.viewForTesting();
        assertEquals(1, ArchivedTabsScreenTest.rowViews(root).size());
        w.shell.archiveNow();
        assertEquals(List.of("https://other/", "https://lone/"), mArchive.archivedUrls());
        assertEquals(2, ArchivedTabsScreenTest.rowViews(root).size());
        assertFalse(w.shell.restoreArchived(new String[] {"nobody"}));
        // Restored in another window, say, with no word to this list yet.
        mArchive.entries.removeIf(e -> e.id.equals("t1"));
        ArchivedTabsScreenTest.clickRow(screen, 1);
        assertTrue(screen.isShown());
        assertEquals(1, ArchivedTabsScreenTest.rowViews(root).size());
        assertEquals(List.of("https://shown/"), w.urls());
    }

    // A page sent before the window restored its tabs waits for it, then opens in its space;
    // opened at once, the window's first save would have dropped it.
    @Test
    public void aPageSentBeforeTheWindowRestoredOpensOnceItHas() {
        useFakes();
        Window w = new Window("Default");
        doReturn(false).when(w.selector).isTabStateInitialized();
        w.restored(w.tab("https://here/", false)).start();
        LbPhoneShell.SENT_TABS_SHELL.openSentTab("Mac", "https://sent/", "Sent", "a", "");
        assertEquals(List.of("https://here/"), w.urls());
        assertTrue(mFakeStore.urls("a").isEmpty());
        for (TabModelSelectorObserver o : new ArrayList<>(w.selectorObservers)) {
            o.onTabStateInitialized();
        }
        assertEquals(List.of("https://here/", "https://sent/"), w.urls());
        w.shell.saveNow();
        assertEquals(List.of("https://here/", "https://sent/"), mFakeStore.urls("a"));
    }

    // A window that is going (its tab models destroyed) takes no sent page: one for its space
    // joins the saved tabs it left.
    @Test
    public void aWindowThatIsGoingTakesNoSentPage() {
        useFakes();
        Window first = new Window("Default");
        first.restored(first.tab("https://a1/", false)).start();
        Window second = new Window("Default").start();
        assertEquals("a", first.shell.currentSpaceId());
        for (TabModelSelectorObserver o : first.selectorObservers) o.onDestroyed();
        LbPhoneShell.SENT_TABS_SHELL.openSentTab("Mac", "https://sent/", "Sent", "a", "");
        assertEquals(List.of("https://a1/"), first.urls());
        assertEquals(List.of("https://a1/", "https://sent/"), mFakeStore.urls("a"));
        assertFalse(second.urls().contains("https://sent/"));
    }

    // What sync wrote to the space's saved tabs while no window showed it (a pinned tab and a
    // today tab from another device) is taken as the window restores, not saved over.
    @Test
    public void whatSyncWroteWhileTheSpaceWasClosedIsTakenOnRestore() {
        useFakes();
        mFakeStore.of("a").add(saved("https://pin/", true));
        mFakeStore.of("a").add(saved("https://newpin/", true));
        mFakeStore.of("a").add(looseSaved("https://here/", "s1"));
        mFakeStore.of("a").add(looseSaved("https://new/", "s2"));
        Window w = new Window("Default");
        w.restored(w.tab("https://pin/", true), w.tab("https://here/", false)).start();
        List<String> all =
                List.of("https://pin/", "https://newpin/", "https://here/", "https://new/");
        assertEquals(all, w.urls());
        assertEquals(all, mFakeStore.urls("a"));
        assertEquals("s2", w.shell.snapshot().get(3).syncId);
        assertTrue(w.shell.snapshot().get(1).pinned);
    }

    @After
    public void tearDown() {
        for (Window window : mWindows) {
            if (window.shell != null) window.shell.destroy();
        }
        LbPhoneShell.setProfileWindowOpener(null);
        LbPhoneShell.setWindowIdLookup(null);
        LbPhoneShell.setWindowCloser(null);
    }

    private static List<String> groupsOf(LbPhoneShell shell) {
        List<String> groups = new ArrayList<>();
        for (TabInfo tab : shell.snapshot()) groups.add(tab.groupId);
        return groups;
    }

    // Chromium destroys the tab models before the shell: the last save is when it starts to
    // (onDestroyed), and the shell's own destroy saves nothing, so no empty list replaces the
    // space's tabs.
    @Test
    public void destroyingTheWindowKeepsTheSpacesTabs() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false), w.tab("https://a2/", false)).start();
        for (TabModelSelectorObserver o : w.selectorObservers) o.onDestroyed();
        assertEquals(List.of("https://a1/", "https://a2/"), mFakeStore.urls("a"));
        w.tabs.clear();
        w.shell.destroy();
        w.shell = null;
        assertEquals(List.of("https://a1/", "https://a2/"), mFakeStore.urls("a"));
    }

    // The bottom edge's strip takes a tap only while the bar is hidden there, and brings it back.
    @Test
    public void tappingTheBottomEdgeBringsTheHiddenBarBack() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        boolean[] hidden = {false};
        int[] shows = {0};
        w.shell.setBar(
                new LbPhoneShell.Bar() {
                    @Override
                    public boolean hiddenAtBottom() {
                        return hidden[0];
                    }

                    @Override
                    public void show() {
                        shows[0]++;
                    }
                });
        android.view.View edge = w.shell.barEdgeForTesting();
        assertNotNull(edge);
        android.view.MotionEvent down =
                android.view.MotionEvent.obtain(0, 0, android.view.MotionEvent.ACTION_DOWN, 5, 5, 0);
        android.view.MotionEvent up =
                android.view.MotionEvent.obtain(0, 0, android.view.MotionEvent.ACTION_UP, 5, 5, 0);
        // Shown bar: the touch goes through to the page.
        assertFalse(edge.dispatchTouchEvent(down));
        hidden[0] = true;
        assertTrue(edge.dispatchTouchEvent(down));
        edge.dispatchTouchEvent(up);
        assertEquals(1, shows[0]);
    }

    // Chromium tells of closes with willCloseTabs: the shell lets go of the closed tab.
    @Test
    public void closedTabsAreForgotten() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a1/", false);
        w.restored(tab, w.tab("https://a2/", false)).start();
        // Its own observer, and, shown, the shown tab's watch.
        verify(tab, org.mockito.Mockito.times(2)).addObserver(any());
        w.close(List.of(tab));
        verify(tab).removeObserver(any());
    }

    // A space's saved tabs come back unloaded: Chromium makes a tab lazily only for one from
    // sync, keeping its title.
    @Test
    public void switchingMakesTheSavedTabsUnloaded() {
        useFakes();
        mFakeStore.of("c").add(saved("https://c1/", false));
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        w.shell.switchTo("c");
        verify(w.creator)
                .createNewTab(
                        any(),
                        eq("Title https://c1/"),
                        eq(TabLaunchType.FROM_SYNC_BACKGROUND),
                        isNull(),
                        anyInt());
        assertEquals(List.of("https://c1/"), w.urls());
        assertEquals("c", w.shell.currentSpaceId());
        assertEquals(List.of("https://a1/"), mFakeStore.urls("a"));
    }

    // Space sync gave a shown space another device's id: its window shows it under the new id
    // and saves its tabs there; a window showing another space stays as it is.
    @Test
    public void aWindowFollowsItsSpaceToTheGroupsId() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window first = new Window("Default");
        first.restored(first.tab("https://a1/", false)).start();
        Window second = new Window("Default").start();
        // What space_store's RenameSpace did.
        mFakeStore.spaces.set(0, new SpaceStore.Space("g", "A", "•", 0, "Default"));
        mFakeStore.tabs.put("g", mFakeStore.tabs.remove("a"));
        LbPhoneShell.PINNED_TABS_SHELL.followSpace("a", "g");
        assertEquals("g", first.shell.currentSpaceId());
        assertEquals("c", second.shell.currentSpaceId());
        mFakeStore.tabs.get("g").clear();
        first.shell.saveNow();
        assertEquals(List.of("https://a1/"), mFakeStore.urls("g"));
        assertFalse(mFakeStore.tabs.containsKey("a"));
    }

    // Two windows of a profile never show one space: the second opens on another, and
    // switching to the first's space brings that window up instead.
    @Test
    public void aSecondWindowOfAProfileOpensOnAnotherSpace() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window first = new Window("Default");
        first.restored(first.tab("https://a1/", false)).start();
        assertEquals("a", first.shell.currentSpaceId());
        Window second = new Window("Default").start();
        assertEquals("c", second.shell.currentSpaceId());
        // No copies of a's tabs in the second window.
        assertFalse(second.urls().contains("https://a1/"));
        second.shell.switchTo("a");
        assertEquals("c", second.shell.currentSpaceId());
    }

    // A window opened when every space of its profile shows elsewhere (Android's taskbar offers
    // New window) makes no space of its own (a profile has one window, docs/android-ui.md): the
    // page it opened with goes, shown, to a window of the profile, and it closes.
    @Test
    public void aWindowWithNoFreeSpaceHandsItsPageOverAndCloses() {
        useFakes();
        Window first = new Window("Default");
        first.restored(first.tab("https://a1/", false)).start();
        Window second = new Window("Default").start();
        assertEquals("c", second.shell.currentSpaceId());
        Window third = new Window("Default");
        Tab link = third.tab("https://link/", false);
        doReturn(TabLaunchType.FROM_LINK).when(link).getLaunchType();
        third.restored(link).start();
        assertEquals(List.of("a", "c", "w", "x"), List.of(mFakeStore.ids()));
        assertEquals("", third.shell.currentSpaceId());
        assertTrue(third.activity.isFinishing());
        Window to = first.urls().contains("https://link/") ? first : second;
        Window other = to == first ? second : first;
        assertEquals("https://link/", to.shown().getUrl().getSpec());
        assertFalse(other.urls().contains("https://link/"));
        // The window that closes saves nothing over the spaces.
        third.shell.saveNow();
        assertEquals(List.of("https://a1/"), mFakeStore.urls("a"));
    }

    // A profile's first window, with no space yet (a new profile's), still makes its space.
    @Test
    public void aProfilesFirstWindowWithNoSpaceMakesOne() {
        useFakes();
        Window here = new Window("Default").start();
        SidebarSpaces sidebar = sidebarOf(here);
        assertEquals(4, sidebar.dotsForTesting().getChildCount());
        Window w = new Window("Profile 2").start();
        assertTrue(w.shell.currentSpaceId().startsWith("new"));
        assertFalse(w.activity.isFinishing());
        // The other windows' sidebars list it.
        assertEquals(5, sidebar.dotsForTesting().getChildCount());
    }

    // A window that is handing over takes no page: it closes, though Android may be slow to.
    @Test
    public void aWindowHandingOverIsntHandedPages() {
        useFakes();
        Window first = new Window("Default").start();
        Window second = new Window("Default").start();
        Window closing = new Window("Default").start();
        assertTrue(closing.activity.isFinishing());
        Window last = new Window("Default");
        Tab link = last.tab("https://link/", false);
        doReturn(TabLaunchType.FROM_LINK).when(link).getLaunchType();
        last.restored(link).start();
        assertFalse(closing.urls().contains("https://link/"));
        assertTrue(
                first.urls().contains("https://link/") || second.urls().contains("https://link/"));
        assertFalse(mMoves.contains(closing.activity.getTaskId()));
    }

    // A window made again shows the space it showed, not the one it was first opened for, and the
    // pages open there stay open.
    @Test
    public void aWindowMadeAgainShowsTheSpaceItShowed() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        mFakeStore.of("c").add(saved("https://c1/", false));
        Window w =
                new Window(
                        Robolectric.buildActivity(TaskActivity.class, intent("Default", "c"))
                                .setup()
                                .get());
        w.start();
        assertEquals("c", w.shell.currentSpaceId());
        w.shell.switchTo("a");
        List<Tab> open = new ArrayList<>(w.tabs);

        Window again = w.madeAgain().start();
        assertEquals("a", again.shell.currentSpaceId());
        assertEquals(open, again.tabs);
        assertEquals(List.of("https://a1/"), mFakeStore.urls("a"));
        assertEquals(List.of("https://c1/"), mFakeStore.urls("c"));
    }

    // The space it is asked for while it is made again (tapped in another window's spaces) opens;
    // the one it showed keeps its tabs.
    @Test
    public void aSpaceAskedForAsTheWindowIsMadeAgainOpens() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        mFakeStore.of("c").add(saved("https://c1/", false));
        Window again = new Window("Default").start().madeAgain();
        again.activity.getIntent().putExtra(LbPhoneShell.SPACE_EXTRA, "c");
        again.start();
        assertEquals("c", again.shell.currentSpaceId());
        assertEquals(List.of("https://c1/"), again.urls());
        assertEquals(List.of("https://a1/"), mFakeStore.urls("a"));
        assertEquals(List.of("https://c1/"), mFakeStore.urls("c"));
    }

    // Light or dark mode changed: Chromium makes the window again and gives it its own tabs back,
    // as they were first opened (from the space's saved tabs, a link), not as restored ones. They
    // are the space's tabs, not pages beside them: nothing opens twice.
    @Test
    public void aWindowMadeAgainHasItsTabsOnce() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        mFakeStore.of("a").add(saved("https://a2/", false));
        Window w = new Window("Default").start();
        Tab link = w.tab("https://link/", false);
        doReturn(TabLaunchType.FROM_LINK).when(link).getLaunchType();
        w.add(link);
        for (Tab tab : w.tabs) assertNotEquals(TabLaunchType.FROM_RESTORE, tab.getLaunchType());
        w.shell.extra(w.tabs.get(1)).custom = new TabNames.Custom("Mine", "", false, "");
        List<String> pages = List.of("https://a1/", "https://a2/", "https://link/");
        assertEquals(pages, w.urls());
        String id = w.shell.extra(w.tabs.get(1)).syncId;

        for (int change = 0; change < 3; change++) {
            // The second time, again before its shell is up.
            w = w.madeAgain();
            if (change == 1) continue;
            w.start();
            assertEquals(pages, w.urls());
            assertEquals(pages, mFakeStore.urls("a"));
            // Each is still the tab it was: its name, and the id sync and its preview go by.
            assertEquals("Mine", w.shell.extra(w.tabs.get(1)).custom.name);
            assertEquals(id, w.shell.extra(w.tabs.get(1)).syncId);
        }
    }

    // A link opened while the window is being made again is a page of its own, beside them.
    @Test
    public void aLinkOpenedAsTheWindowIsMadeAgainStays() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window again = new Window("Default").start().madeAgain();
        Tab link = again.tab("https://link/", false);
        doReturn(TabLaunchType.FROM_LINK).when(link).getLaunchType();
        again.restored(link);
        again.start();
        assertEquals(List.of("https://a1/", "https://link/"), again.urls());
        assertEquals(List.of("https://a1/", "https://link/"), mFakeStore.urls("a"));
    }

    // Two windows of a profile (Android's taskbar offers New window), made again at once: each
    // keeps its own space and tabs, whichever is up first.
    @Test
    public void twoWindowsOfAProfileMadeAgainKeepTheirSpaces() {
        for (boolean firstIsUpFirst : new boolean[] {true, false}) {
            useFakes();
            mFakeStore.of("a").add(saved("https://a1/", false));
            mFakeStore.of("c").add(saved("https://c1/", false));
            Window first = new Window("Default").start();
            Window second = new Window("Default").start();
            assertEquals("c", second.shell.currentSpaceId());
            first = first.madeAgain();
            second = second.madeAgain();
            if (firstIsUpFirst) first.start();
            second.start();
            if (!firstIsUpFirst) first.start();
            assertEquals("a", first.shell.currentSpaceId());
            assertEquals("c", second.shell.currentSpaceId());
            assertEquals(List.of("https://a1/"), first.urls());
            assertEquals(List.of("https://c1/"), second.urls());
            assertEquals(List.of("https://a1/"), mFakeStore.urls("a"));
            assertEquals(List.of("https://c1/"), mFakeStore.urls("c"));
            tearDown();
            mWindows.clear();
        }
    }

    // The same when Android had ended the app: Chromium restores each window's tabs, which were
    // its space's as it was last saved.
    @Test
    public void twoWindowsOfAProfileComeBackOnTheirSpaces() {
        useFakes();
        Window first = new Window("Default");
        Tab a1 = first.tab("https://both/", false);
        mFakeStore.of("a").add(looseSaved("https://both/", "a1"));
        mFakeStore.windowTabs.put("a", Map.of(a1.getId(), "a1"));
        Window second = new Window("Default");
        Tab c1 = second.tab("https://both/", false);
        mFakeStore.of("c").add(looseSaved("https://both/", "c1"));
        mFakeStore.windowTabs.put("c", Map.of(c1.getId(), "c1"));
        second.restored(c1).start();
        first.restored(a1).start();
        assertEquals("a", first.shell.currentSpaceId());
        assertEquals("c", second.shell.currentSpaceId());
        assertEquals("a1", first.shell.extra(a1).syncId);
        assertEquals("c1", second.shell.extra(c1).syncId);
    }

    // Until a window is made again, its pages are alive with no window to show it: the pass of
    // another window's leaves its space's saved tabs alone.
    @Test
    public void aWindowStillToComeBackArchivesItsOwnTabs() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        mFakeStore.of("w").add(saved("https://w1/", false));
        mFakeStore.of("w").add(saved("https://w2/", false));
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1").start().madeAgain();
        mArchive.savedSpacesArchived.clear();
        w.shell.archiveUnusedTabs();
        assertFalse(mArchive.savedSpacesArchived.contains("w"));
        assertTrue(mArchive.savedSpacesArchived.contains("c"));

        other.start();
        assertEquals(List.of("https://w1/", "https://w2/"), other.urls());
    }

    // A tab that went back to a blank page is the tab it was, as the window is made again.
    @Test
    public void aTabBackOnABlankPageStaysInAWindowMadeAgain() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window w = new Window("Default").start();
        Tab blank = w.tab("https://a2/", false);
        w.add(blank);
        w.shell.saveNow();
        assertFalse(w.shell.extra(blank).syncId.isEmpty());
        GURL newTab = mock(GURL.class);
        doReturn("chrome-native://newtab/").when(newTab).getSpec();
        doReturn(newTab).when(blank).getUrl();
        String id = w.shell.extra(blank).syncId;
        w = w.madeAgain().start();
        assertEquals(List.of("https://a1/", "chrome-native://newtab/"), w.urls());
        assertEquals(id, w.shell.extra(blank).syncId);
    }

    // One closed before it came back isn't waited for.
    @Test
    public void aWindowClosedBeforeItCameBackIsntWaitedFor() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1").start().madeAgain();
        ((TaskActivity) other.activity).mGoes = true;
        mArchive.savedSpacesArchived.clear();
        w.shell.archiveUnusedTabs();
        assertTrue(mArchive.savedSpacesArchived.contains("w"));
    }

    // A pinned tab asleep as the window goes sleeps on in the one made in its place, where
    // Chromium would load it at once.
    @Test
    public void aSleepingTabSleepsOnInAWindowMadeAgain() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://p/", true);
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1, pinned).start();
        w.shell.extra(pinned).asleep = true;
        assertFalse(LbPhoneShell.sleepsOn(pinned));

        Window again = w.madeAgain();
        assertTrue(LbPhoneShell.sleepsOn(pinned));
        assertFalse(LbPhoneShell.sleepsOn(a1));
        again.start();
        assertTrue(again.shell.extra(pinned).asleep);
        assertFalse(again.shell.extra(a1).asleep);
        assertFalse(LbPhoneShell.sleepsOn(pinned));
    }

    // Sync gives the space's tabs other ids (this device joined a group) while the window is made
    // again: they are still its tabs, and stay open.
    @Test
    public void tabsSyncGaveOtherIdsAsTheWindowWasMadeAgainStayOpen() {
        useFakes();
        mFakeStore.of("a").add(looseSaved("https://a1/", "old1"));
        mFakeStore.of("a").add(looseSaved("https://a2/", "old2"));
        Window w = new Window("Default").start();
        List<Tab> open = new ArrayList<>(w.tabs);
        w = w.madeAgain();
        mFakeStore.of("a").get(0).syncId = "new1";
        mFakeStore.of("a").get(1).syncId = "new2";
        w.start();
        assertEquals(open, w.tabs);
        assertEquals("new1", w.shell.extra(open.get(0)).syncId);
        assertEquals("new2", w.shell.extra(open.get(1)).syncId);
    }

    // The space took another device's space's id meanwhile: the window shows it still.
    @Test
    public void aSpaceGivenAnotherIdAsItsWindowIsMadeAgainIsStillShown() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window w = new Window("Default").start();
        List<Tab> open = new ArrayList<>(w.tabs);
        w = w.madeAgain();
        mFakeStore.add("g", "Default");
        mFakeStore.tabs.put("g", mFakeStore.tabs.remove("a"));
        LbPhoneShell.PINNED_TABS_SHELL.followSpace("a", "g");
        w.start();
        assertEquals("g", w.shell.currentSpaceId());
        assertEquals(open, w.tabs);
    }

    // No space is free for the window made again (its own went meanwhile): it hands over the page
    // a link opened, not the tabs it had, and closes.
    @Test
    public void aWindowMadeAgainWithNoSpaceLeftHandsOverOnlyItsNewPage() {
        useFakes();
        mFakeStore.of("w").add(saved("https://w1/", false));
        mFakeStore.of("x").add(saved("https://x1/", false));
        Window first = new Window("Profile 1").start();
        Window second = new Window("Profile 1").start();
        assertEquals("x", second.shell.currentSpaceId());
        second = second.madeAgain();
        first.shell.switchTo("x");
        SpaceStore.remove("w");
        Tab link = second.tab("https://link/", false);
        doReturn(TabLaunchType.FROM_LINK).when(link).getLaunchType();
        second.restored(link);
        second.start();
        assertTrue(second.activity.isFinishing());
        assertEquals(List.of("https://x1/", "https://link/"), first.urls());
    }

    // A window that starts while another is still to come back leaves it its space: with no other
    // free, it hands over to the profile's window that is there.
    @Test
    public void aNewWindowLeavesOneStillToComeBackItsSpace() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        mFakeStore.of("c").add(saved("https://c1/", false));
        Window first = new Window("Default").start();
        Window second = new Window("Default").start().madeAgain();
        Window third = new Window("Default").start();
        assertTrue(third.activity.isFinishing());
        second.start();
        assertEquals("a", first.shell.currentSpaceId());
        assertEquals("c", second.shell.currentSpaceId());
        assertEquals(List.of("https://c1/"), second.urls());
    }

    // With no window there, it shows that space after all, and the one that comes back closes.
    @Test
    public void aNewWindowTakesTheOnlySpaceOfOneStillToComeBack() {
        useFakes();
        SpaceStore.remove("c");
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window first = new Window("Default").start().madeAgain();
        Window other = new Window("Default").start();
        assertEquals("a", other.shell.currentSpaceId());
        first.start();
        assertTrue(first.activity.isFinishing());
        assertEquals(List.of("https://a1/"), other.urls());
        assertEquals(List.of("https://a1/"), mFakeStore.urls("a"));
    }

    // The space went, or another window took it, as its window was made again: a tab it didn't
    // have saved is written neither to a space that is gone nor over that window's.
    @Test
    public void aTabNotSavedYetGoesToNoSpaceThatIsGoneOrTaken() {
        for (boolean gone : new boolean[] {true, false}) {
            useFakes();
            mFakeStore.of("a").add(saved("https://a1/", false));
            Window first = new Window("Default").start();
            Window second = new Window("Default").start();
            first = first.madeAgain();
            first.restored(first.tab("https://unsaved/", false));
            if (gone) {
                SpaceStore.remove("a");
                mFakeStore.tabs.remove("a");
                mFakeStore.add("d", "Default");
            } else {
                second.shell.switchTo("a");
            }
            first.start();
            assertNotEquals("a", first.shell.currentSpaceId());
            assertEquals(gone ? List.of() : List.of("https://a1/"), mFakeStore.urls("a"));
            tearDown();
            mWindows.clear();
        }
    }

    // Coming back to a page counts as its use, and is saved: Android may end the app next.
    @Test
    public void aPageComeBackToIsSavedAsUsedThen() {
        useFakes();
        Window w = new Window("Default");
        Tab tab = w.tab("https://a1/", false);
        w.restored(tab).start();
        ArgumentCaptor<TabObserver> watched = ArgumentCaptor.forClass(TabObserver.class);
        verify(tab, org.mockito.Mockito.atLeastOnce()).addObserver(watched.capture());
        for (TabObserver o : watched.getAllValues()) o.onTimestampChanged(tab, 9999L);
        org.robolectric.shadows.ShadowLooper.idleMainLooper(2, java.util.concurrent.TimeUnit.SECONDS);
        assertEquals(9999L, mFakeStore.of("a").get(0).lastUsedMs);
    }

    // Deleting a profile closes its windows, one made again whose shell isn't up yet included.
    @Test
    public void deletingAProfileClosesItsWindowStillToComeBack() {
        useFakes();
        Window w = new Window("Default").start();
        Window other = new Window("Profile 1").start().madeAgain();
        doReturn(true).when(mProfiles).canDelete("Profile 1");
        assertTrue(LbPhoneShell.deleteProfile("Profile 1"));
        assertTrue(other.activity.isFinishing());
        assertFalse(w.activity.isFinishing());
    }

    private static Activity starting(Intent intent) {
        return Robolectric.buildActivity(TaskActivity.class, intent).get();
    }

    /** {@code window} starts as Chromium's {@code id}, there before ({@code hadTabs}) or new. */
    private static String startWindow(Activity window, int id, boolean hadTabs) {
        return LbPhoneShell.startWindow(window, id, /* only= */ false, hadTabs, false);
    }

    /** Chromium's list of the tabs window {@code id} had, which it would restore in it. */
    private static File tabList(int id) throws IOException {
        File list = ProfileWindows.tabList(id);
        list.getParentFile().mkdirs();
        list.createNewFile();
        assertTrue(list.exists());
        return list;
    }

    // A window opened by the app's icon starts as the Chromium window used last, with its tabs: it
    // is of the profile that had it, whatever its intent names. A new one is of the profile the
    // browser opened it for, though its id was another's once.
    @Test
    public void aWindowIsOfTheProfileThatHadItsTabs() {
        android.content.SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        ProfileWindows.remember(prefs, "Default", 0);
        ProfileWindows.remember(prefs, "Profile 1", 4);
        Activity window = starting(new Intent(Intent.ACTION_MAIN));
        assertEquals("Profile 1", startWindow(window, 4, true));
        assertEquals("Profile 1", Profiles.ofWindow(window));
        // Another app names a profile.
        window = starting(intent("Profile 1", null));
        assertEquals("Default", startWindow(window, 0, true));
        window = starting(intent("Profile 1", null));
        assertEquals("Default", startWindow(window, 7, false));
        // It is its profile's from its start on, before it is in front.
        assertEquals("Default", ProfileWindows.profileOf(prefs, 7));

        window = starting(new Intent());
        assertEquals("Default", startWindow(window, 4, false));
        assertEquals("Default", ProfileWindows.profileOf(prefs, 4));
        IntentUtils.setForceIsTrustedIntentForTesting(true);
        window = starting(intent("Profile 1", null));
        assertEquals("Profile 1", startWindow(window, 0, false));
    }

    // A window gets the tabs Chromium has for it only if they are its profile's: a new one may have
    // the id of one whose tabs Chromium didn't get to delete.
    @Test
    public void aWindowNeverGetsAnotherProfilesTabs() throws IOException {
        android.content.SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        ProfileWindows.remember(prefs, "Default", 0);
        ProfileWindows.remember(prefs, "Profile 1", 4);
        File ours = tabList(0);
        File theirs = tabList(4);
        startWindow(starting(new Intent()), 0, true);
        startWindow(starting(new Intent()), 4, true);
        assertTrue(ours.exists());
        assertTrue(theirs.exists());
        // A window whose profile isn't known (opened before the update) keeps its own.
        File unknown = tabList(6);
        startWindow(starting(new Intent()), 6, true);
        assertTrue(unknown.exists());

        startWindow(starting(new Intent()), 4, false);
        assertFalse(theirs.exists());
        assertTrue(ours.exists());
        // The id of no window.
        assertEquals("Default", startWindow(starting(new Intent()), ProfileWindows.NONE, false));
    }

    // Where Android has one window, it is the default profile's, which no other could show; the
    // tabs it had in another go, saved in that one's space.
    @Test
    public void theOnlyWindowIsTheDefaultProfiles() throws IOException {
        android.content.SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        ProfileWindows.remember(prefs, "Profile 1", 0);
        File list = tabList(0);
        IntentUtils.setForceIsTrustedIntentForTesting(true);
        Activity window = starting(intent("Profile 1", null));
        assertEquals("Default", LbPhoneShell.startWindow(window, 0, true, true, false));
        assertFalse(list.exists());
        assertEquals("Default", ProfileWindows.profileOf(prefs, 0));

        list = tabList(0);
        window = starting(intent("Profile 1", null));
        assertEquals("Default", LbPhoneShell.startWindow(window, 0, true, true, false));
        assertTrue(list.exists());
    }

    // Deleting a profile has Chromium forget its windows and their tabs, those closed too: the
    // app's icon would open one again, in another profile. Nothing of the open one is saved.
    @Test
    public void aDeletedProfilesWindowsGoForGood() throws IOException {
        useFakes();
        android.content.SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        ProfileWindows.remember(prefs, "Profile 1", 3);
        ProfileWindows.remember(prefs, "Profile 1", 4);
        ProfileWindows.remember(prefs, "Default", 0);
        List<File> theirs = List.of(tabList(3), tabList(4));
        File ours = tabList(0);
        Window w = new Window("Default").start();
        Window other = new Window("Profile 1").start();
        List<Activity> from = new ArrayList<>();
        Set<Integer> closed = new HashSet<>();
        LbPhoneShell.setWindowCloser(
                (window, ids) -> {
                    from.add(window);
                    closed.addAll(ids);
                    // Chromium closes the tabs of an open one first.
                    mFakeStore.of("w").add(saved("https://w1/", false));
                    other.tabs.clear();
                    other.shell.saveNow();
                    return true;
                });
        doReturn(true).when(mProfiles).canDelete("Profile 1");
        assertTrue(LbPhoneShell.deleteProfile("Profile 1"));
        assertEquals(List.of(w.activity), from);
        assertEquals(Set.of(3, 4), closed);
        assertTrue(ProfileWindows.deletedWindows(prefs).isEmpty());
        // Chromium deletes the last one's list alone.
        for (File list : theirs) assertFalse(list.exists());
        assertTrue(ours.exists());
        assertEquals(List.of("https://w1/"), mFakeStore.urls("w"));
        assertTrue(other.activity.isFinishing());
        assertFalse(w.activity.isFinishing());
    }

    // The profile's own window, the only one open, closes them, itself among them.
    @Test
    public void aDeletedProfilesOnlyWindowClosesItself() {
        useFakes();
        ProfileWindows.remember(ContextUtils.getAppSharedPreferences(), "Profile 1", 4);
        Window only = new Window("Profile 1").start();
        List<Activity> from = new ArrayList<>();
        LbPhoneShell.setWindowCloser((window, ids) -> from.add(window));
        doReturn(true).when(mProfiles).canDelete("Profile 1");
        assertTrue(LbPhoneShell.deleteProfile("Profile 1"));
        assertEquals(List.of(only.activity), from);
        assertTrue(only.activity.isFinishing());
    }

    // With no window open, a deleted profile's windows stay until one is. One of them opening
    // itself is the default profile's from then on, without the tabs it had.
    @Test
    public void aDeletedProfilesWindowComesBackWithoutItsTabs() throws IOException {
        useFakes();
        android.content.SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        ProfileWindows.remember(prefs, "Profile 1", 3);
        ProfileWindows.remember(prefs, "Profile 1", 4);
        ProfileWindows.profileDeleted(prefs, "Profile 1");
        File list = tabList(4);
        Activity back = starting(intent("Profile 1", null));
        assertEquals("Default", startWindow(back, 4, true));
        assertFalse(list.exists());
        assertEquals("Default", ProfileWindows.profileOf(prefs, 4));

        LbPhoneShell.setWindowIdLookup(window -> 4);
        List<Integer> closed = new ArrayList<>();
        LbPhoneShell.setWindowCloser((window, ids) -> closed.addAll(ids));
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window w = new Window(back).start();
        assertEquals(List.of("https://a1/"), w.urls());
        assertEquals(List.of(3), closed);
        assertEquals("Default", ProfileWindows.profileOf(prefs, 4));
        assertNull(ProfileWindows.profileOf(prefs, 3));
    }

    // Chromium can't close them (Android 11 and before has one window): they are kept to go.
    @Test
    public void windowsThatCantCloseYetAreKeptToGo() {
        useFakes();
        android.content.SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        ProfileWindows.remember(prefs, "Profile 1", 4);
        ProfileWindows.profileDeleted(prefs, "Profile 1");
        LbPhoneShell.setWindowCloser((window, ids) -> false);
        new Window("Default").start();
        assertEquals(List.of(4), ProfileWindows.deletedWindows(prefs));
    }

    // A tab not shown since the app started was last used when its record says, not when Chromium
    // made it, so auto-archive still takes it in time.
    @Test
    public void aRestoredTabWasLastUsedWhenItsRecordSays() {
        useFakes();
        Window w = new Window("Default");
        Tab shown = w.tab("https://shown/", false);
        Tab old = w.tab("https://old/", false);
        doReturn(9000L).when(shown).getTimestampMillis();
        doReturn(9000L).when(old).getTimestampMillis();
        doReturn(true).when(old).isFrozen();
        mFakeStore.of("a").add(looseSaved("https://shown/", "s"));
        mFakeStore.of("a").add(looseSaved("https://old/", "o"));
        for (SpaceStore.SavedTab tab : mFakeStore.of("a")) tab.lastUsedMs = 5;
        w.restored(shown, old).start();
        assertEquals(9000, w.shell.extra(shown).lastUsedMs);
        assertEquals(5, w.shell.extra(old).lastUsedMs);
        assertEquals(5, mFakeStore.of("a").get(1).lastUsedMs);
    }

    // A window that came to the front while it was starting is the one used last, as one that
    // comes to the front later.
    @Test
    public void aWindowInFrontBeforeItsShellIsUpIsTheOneUsedLast() {
        useFakes();
        var starting =
                Robolectric.buildActivity(TaskActivity.class, intent("Profile 1", null)).setup();
        starting.windowFocusChanged(true);
        assertTrue(starting.get().getWindow().getDecorView().hasWindowFocus());
        LbPhoneShell.setWindowIdLookup(window -> window == starting.get() ? 4 : 0);
        new Window(starting.get()).start();
        assertEquals(
                4,
                ProfileWindows.windowOf(
                        ContextUtils.getAppSharedPreferences(), "Profile 1", Set.of()));
    }

    // A page the window was opened with (Open in new window) stays, shown, beside the space's
    // saved tabs.
    @Test
    public void aPageTheWindowOpenedWithStays() {
        useFakes();
        mFakeStore.of("a").add(saved("https://a1/", false));
        Window w = new Window("Default");
        Tab link = w.tab("https://link/", false);
        doReturn(TabLaunchType.FROM_LINK).when(link).getLaunchType();
        w.restored(link).start();
        assertEquals(List.of("https://link/", "https://a1/"), w.urls());
        assertEquals(link, w.shown());
    }

    // A tab moved to a space another window shows opens in that window, whose next save keeps it.
    @Test
    public void aTabMovedToASpaceAnotherWindowShowsOpensThere() {
        useFakes();
        Window first = new Window("Default");
        Tab moving = first.tab("https://m/", false);
        first.restored(first.tab("https://a1/", false), moving).start();
        Window second = new Window("Default").start();
        assertEquals("c", second.shell.currentSpaceId());
        first.shell.onHoldMenu(moving.getId(), HoldMenu.Action.MOVE_TO_SPACE, "c");
        assertTrue(second.urls().contains("https://m/"));
        assertFalse(first.urls().contains("https://m/"));
        // That window shows it.
        assertEquals("https://m/", second.shown().getUrl().getSpec());
        second.shell.saveNow();
        assertTrue(mFakeStore.urls("c").contains("https://m/"));
    }

    // A tab moved to a space no window shows: this window switches to that space, showing it;
    // to another profile's space, it is that space's shown tab, for its window to open with.
    @Test
    public void aMovedTabsSpaceOpensShowingIt() {
        useFakes();
        mFakeStore.of("c").add(saved("https://c1/", false));
        Window w = new Window("Default");
        Tab moving = w.tab("https://m/", false);
        w.restored(w.tab("https://a1/", false), moving).start();
        w.shell.onHoldMenu(moving.getId(), HoldMenu.Action.MOVE_TO_SPACE, "c");
        assertEquals("c", w.shell.currentSpaceId());
        assertEquals(List.of("https://c1/", "https://m/"), w.urls());
        assertEquals("https://m/", w.shown().getUrl().getSpec());
        assertFalse(mFakeStore.urls("a").contains("https://m/"));

        Tab other = w.shown();
        w.shell.onHoldMenu(other.getId(), HoldMenu.Action.MOVE_TO_SPACE, "x");
        List<SpaceStore.SavedTab> x = mFakeStore.of("x");
        assertEquals("https://m/", x.get(x.size() - 1).url);
        assertTrue(x.get(x.size() - 1).active);
    }

    // Move to Space names another profile's spaces with their profile, as the desktop does, so two
    // spaces of one name in two profiles can be told apart.
    @Test
    public void aSpaceOfAnotherProfileIsNamedWithItsProfile() {
        useFakes();
        List<String> labels = new ArrayList<>();
        for (SpaceStore.Space space : SpaceStore.spaces()) labels.add(LbPhoneShell.spaceLabel(space));
        assertEquals(List.of("• A", "• C", "• W (Work)", "• X (Work)"), labels);
    }

    // Deleting the shown space when the profile has no other: refused, though another
    // profile has spaces (the window would stay on a deleted space).
    @Test
    public void theLastSpaceOfAProfileShownInAWindowIsntDeleted() {
        useFakes();
        mFakeStore.remove("c");
        Window w = new Window("Default").start();
        assertEquals("a", w.shell.currentSpaceId());
        assertFalse(w.shell.canDeleteSpace("a"));
        w.shell.deleteSpace("a");
        assertTrue(mFakeStore.has("a"));
        assertEquals("a", w.shell.currentSpaceId());
        // Another profile's space no window shows can go.
        assertTrue(w.shell.canDeleteSpace("x"));
    }

    // Every window showing the deleted space moves to a free space of its profile.
    @Test
    public void deletingASpaceMovesTheWindowsShowingIt() {
        useFakes();
        mFakeStore.add("d", "Default");
        Window first = new Window("Default").start();
        Window second = new Window("Default").start();
        assertEquals("c", second.shell.currentSpaceId());
        first.shell.deleteSpace("c");
        assertFalse(mFakeStore.has("c"));
        assertEquals("a", first.shell.currentSpaceId());
        assertEquals("d", second.shell.currentSpaceId());
    }

    // Moving a space another window shows to this window's profile: that window leaves it, and
    // this one shows it.
    @Test
    public void movingASpaceAnotherWindowShowsMovesThatWindowOff() {
        useFakes();
        Window here = new Window("Default").start();
        Window there = new Window("Profile 1").start();
        assertEquals("w", there.shell.currentSpaceId());
        here.shell.moveSpaceToProfile("w", "Default");
        assertEquals("x", there.shell.currentSpaceId());
        assertEquals("w", here.shell.currentSpaceId());
    }

    // A new profile's space is made once the profile is: its window needs it loaded.
    @Test
    @SuppressWarnings("unchecked")
    public void aSpaceInANewProfileWaitsForTheProfile() {
        useFakes();
        Window w = new Window("Default").start();
        doReturn("Profile 2").when(mProfiles).create(eq("Clients"), any());
        w.shell.createSpace("Clients", "•", 0, null, "Clients");
        ArgumentCaptor<Callback<Profile>> ready = ArgumentCaptor.forClass(Callback.class);
        verify(mProfiles).create(eq("Clients"), ready.capture());
        int before = mFakeStore.spaces.size();
        ready.getValue().onResult(null);
        assertEquals(before, mFakeStore.spaces.size());
        ready.getValue().onResult(mock(Profile.class));
        assertEquals(before + 1, mFakeStore.spaces.size());
        assertEquals("Profile 2", mFakeStore.spaces.get(before).profile);
    }

    // A space made for another profile opens in that profile's window, and the window it was
    // made in lists it too: its sidebar's space icons, so a tap there goes to it.
    @Test
    public void aSpaceMadeForAnotherProfileShowsInThisWindowsSidebar() {
        useFakes();
        Window w = new Window("Default").start();
        SidebarSpaces sidebar = sidebarOf(w);
        assertEquals(4, sidebar.dotsForTesting().getChildCount());
        w.shell.createSpace("Clients", "•", 0, "Profile 1", null);
        assertEquals("a", w.shell.currentSpaceId());
        assertEquals(5, sidebar.dotsForTesting().getChildCount());
    }

    // So does one made in a new profile, once the profile is made.
    @Test
    @SuppressWarnings("unchecked")
    public void aSpaceInANewProfileShowsInThisWindowsSidebar() {
        useFakes();
        Window w = new Window("Default").start();
        SidebarSpaces sidebar = sidebarOf(w);
        doReturn("Profile 2").when(mProfiles).create(eq("Clients"), any());
        w.shell.createSpace("Clients", "•", 0, null, "Clients");
        ArgumentCaptor<Callback<Profile>> ready = ArgumentCaptor.forClass(Callback.class);
        verify(mProfiles).create(eq("Clients"), ready.capture());
        ready.getValue().onResult(mock(Profile.class));
        assertEquals(5, sidebar.dotsForTesting().getChildCount());
    }

    // A space sync brings from another device shows in each window's sidebar as it comes, and a
    // closed window no longer hears of the spaces.
    @Test
    public void aSpaceSyncBringsShowsInTheSidebarAtOnce() {
        useFakes();
        Window w = new Window("Default").start();
        SidebarSpaces sidebar = sidebarOf(w);
        int before = sidebar.dotsForTesting().getChildCount();
        mFakeStore.add("synced", "Profile 2");
        SpaceStore.onChanged();
        assertEquals(before + 1, sidebar.dotsForTesting().getChildCount());

        LbPhoneShell closed = w.shell;
        w.shell = null; // destroyed here, not again in tearDown
        closed.destroy();
        mFakeStore.add("later", "Default");
        SpaceStore.onChanged();
        assertEquals(before + 1, sidebar.dotsForTesting().getChildCount());
    }

    // Another profile's space a window shows: that window comes to the front, at each tap.
    @Test
    public void aSpaceAnotherWindowShowsBringsThatWindowUp() {
        useFakes();
        Window personal = new Window("Default").start();
        Window work = new Window("Profile 1").start();
        personal.shell.switchTo("w");
        assertEquals(List.of(work.activity.getTaskId()), mMoves);
        work.shell.switchTo("a");
        assertEquals(
                List.of(work.activity.getTaskId(), personal.activity.getTaskId()), mMoves);
    }

    // The bar keeps the tab count second from the end on every screen: ＋ and the home ⌃ go after
    // it, ＋ first, so whichever shows is last; Chromium's buttons after them (the hidden menu)
    // stay after them.
    @Test
    public void plusAndThePanelButtonGoAfterTheTabCount() {
        android.content.Context context = org.robolectric.RuntimeEnvironment.getApplication();
        android.widget.LinearLayout row = new android.widget.LinearLayout(context);
        View home = new View(context);
        View tabCount = new View(context);
        View menu = new View(context);
        row.addView(home);
        row.addView(tabCount);
        row.addView(menu);
        View plus = new View(context);
        View up = new View(context);
        LbPhoneShell.placeAfterTabCount(
                row,
                tabCount,
                plus,
                new android.widget.LinearLayout.LayoutParams(40, 40),
                up,
                new android.widget.LinearLayout.LayoutParams(48, 40));
        assertEquals(5, row.getChildCount());
        assertSame(home, row.getChildAt(0));
        assertSame(tabCount, row.getChildAt(1));
        assertSame(plus, row.getChildAt(2));
        assertSame(up, row.getChildAt(3));
        assertSame(menu, row.getChildAt(4));
        assertEquals(40, plus.getLayoutParams().width);
        assertEquals(48, up.getLayoutParams().width);
    }

    // Home's ✕ on the shown tab: Chromium shows the next tab in its place, and home stays, so the
    // user can go on closing tabs; showing another tab any other way still takes home away.
    @Test
    public void closingTheShownTabFromHomeKeepsHome() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        Tab a2 = w.tab("https://a2/", false);
        w.restored(a1, a2).start();
        doAnswer(
                        i -> {
                            assertTrue(i.getArgument(1));
                            w.close(((TabClosureParams) i.getArgument(0)).tabs);
                            w.select(0);
                            return null;
                        })
                .when(w.remover)
                .closeTabs(any(TabClosureParams.class), anyBoolean());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        assertTrue(home.isShown());

        w.shell.closeFromHome(a1.getId(), /* incognito= */ false);
        assertSame(a2, w.shown());
        assertTrue(home.isShown());
        assertFalse(home.isForNewTab());

        // The close is over: showing another tab takes home away again.
        w.add(w.tab("https://a3/", false));
        w.select(1);
        assertFalse(home.isShown());
    }

    // Home covers the page, for Chromium (home-covers-page.patch) and its screen readers, until it
    // goes; the tab under it closing changes nothing of that.
    @Test
    public void homeCoversThePageUntilItGoes() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        Tab a2 = w.tab("https://a2/", false);
        w.restored(a1, a2);
        TabObscuringHandler obscuring = new TabObscuringHandler();
        w.shell =
                LbPhoneShell.create(
                        w.activity,
                        w.selector,
                        mSheets,
                        mDialogs,
                        null,
                        () -> null,
                        obscuring);
        mWindows.add(w);
        doAnswer(
                        i -> {
                            w.close(((TabClosureParams) i.getArgument(0)).tabs);
                            w.select(0);
                            return null;
                        })
                .when(w.remover)
                .closeTabs(any(TabClosureParams.class), anyBoolean());
        assertFalse(LbPhoneShell.homeCoversPage(null));
        assertFalse(LbPhoneShell.homeCoversPage(w.activity));
        LbPhoneShell.showAllTabs(w.activity);
        assertTrue(LbPhoneShell.homeCoversPage(w.activity));
        assertTrue(obscuring.isTabContentObscured());
        w.shell.closeFromHome(a1.getId(), /* incognito= */ false);
        assertTrue(LbPhoneShell.homeCoversPage(w.activity));
        assertTrue(obscuring.isTabContentObscured());
        w.shell.homeForTesting().dismiss();
        assertFalse(LbPhoneShell.homeCoversPage(w.activity));
        assertFalse(obscuring.isTabContentObscured());
    }

    // The page home leaves has the keyboard, once it is in the window.
    @Test
    public void theShownPageGetsTheKeyboard() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1).start();
        w.shell.focusPage();
        View page = new View(w.activity);
        page.setFocusableInTouchMode(true);
        doReturn(page).when(a1).getView();
        w.shell.focusPage();
        assertFalse(page.isFocused());
        ((android.view.ViewGroup) w.activity.findViewById(android.R.id.content))
                .addView(page, new android.widget.FrameLayout.LayoutParams(400, 400));
        w.shell.focusPage();
        assertTrue(page.isFocused());
    }

    /** Chromium's frame around the page. */
    private static final class Frame extends android.widget.FrameLayout
            implements LbPhoneShell.PageHolder {
        int mTold;

        Frame(Activity activity) {
            super(activity);
            setId(chromiumId(activity, "compositor_view_holder"));
            ((android.view.ViewGroup) activity.findViewById(android.R.id.content))
                    .addView(this, new android.widget.FrameLayout.LayoutParams(400, 400));
        }

        @Override
        public void onHomeCoverChanged() {
            mTold++;
        }
    }

    // The page's frame is told as home covers the page and as it goes; where the page takes no
    // keyboard the frame has it, though it takes none otherwise.
    @Test
    public void thePagesFrameHearsOfHomeAndHasTheKeyboardWhereThePageTakesNone() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        w.shell.homeCoverChanged();
        Frame frame = new Frame(w.activity);
        w.shell.homeCoverChanged();
        assertEquals(1, frame.mTold);
        frame.setFocusable(false);
        w.shell.focusPage();
        assertTrue(frame.isFocused());
    }

    // A close Chromium makes later, once its question is answered (a group's last tab), and the
    // hold menu's Close keep home too: what counts is that the shown tab closed.
    @Test
    public void closingTheShownTabLaterOrFromItsMenuKeepsHome() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        Tab a2 = w.tab("https://a2/", false);
        Tab a3 = w.tab("https://a3/", false);
        w.restored(a1, a2, a3).start();
        List<Runnable> asked = new ArrayList<>();
        doAnswer(
                        i -> {
                            assertTrue(i.getArgument(1));
                            List<Tab> closing = ((TabClosureParams) i.getArgument(0)).tabs;
                            asked.add(
                                    () -> {
                                        w.close(closing);
                                        w.select(0);
                                    });
                            return null;
                        })
                .when(w.remover)
                .closeTabs(any(TabClosureParams.class), anyBoolean());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();

        w.shell.closeFromHome(a1.getId(), /* incognito= */ false);
        // Chromium asks first, so the close comes in a later task.
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        assertEquals(1, asked.size());
        asked.remove(0).run();
        assertSame(a2, w.shown());
        assertTrue(home.isShown());

        // Home lists the tabs left, once the close is done.
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        assertFalse(textsIn(home.viewForTesting()).contains("Title https://a1/"));
        assertTrue(textsIn(home.viewForTesting()).contains("Title https://a2/"));

        w.shell.onHoldMenu(a2.getId(), HoldMenu.Action.CLOSE, "");
        asked.remove(0).run();
        assertSame(a3, w.shown());
        assertTrue(home.isShown());
    }

    // Home over a page keeps the bar's address blank when its ✕ closes the shown tab and Chromium
    // puts the next tab's address there; when home goes, that tab's address shows.
    @Test
    public void closingTheShownTabFromHomeKeepsTheAddressBlank() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        Tab a2 = w.tab("https://a2/", false);
        w.restored(a1, a2);
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(address);
        address.setText("a1");
        w.start(spaceButton);
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        assertEquals("", address.getText().toString());
        w.close(List.of(a1));
        address.setText("a2");
        w.select(0);
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        assertTrue(home.isShown());
        assertEquals("", address.getText().toString());
        home.dismiss();
        assertEquals("a2", address.getText().toString());
    }

    // Home over a page, then another tab of the same page picked: Chromium doesn't set the address
    // it already has, and home puts it back when it goes.
    @Test
    public void anotherTabOfTheSamePageGetsItsAddressBack() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a/", false);
        Tab a2 = w.tab("https://a/", false);
        w.restored(a1, a2);
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(address);
        address.setText("a");
        w.start(spaceButton);
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        assertEquals("", address.getText().toString());
        w.select(1);
        assertFalse(home.isShown());
        assertEquals("a", address.getText().toString());
    }

    // Home's incognito page, opened over a regular page, blanks that page's address; the first
    // incognito tab, opened from it, shows its own blank address when home goes, never the
    // regular page's.
    @Test
    public void aNewIncognitoTabNeverShowsTheRegularPagesAddress() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1);
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(address);
        address.setText("a1");
        w.start(spaceButton);
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        assertTrue(home.isIncognito());
        assertEquals("", address.getText().toString());
        // The first incognito tab: Chromium shows it, its new tab page's address empty.
        Tab secret = w.tab("chrome-native://newtab/", false);
        doReturn(secret).when(w.selector).getCurrentTab();
        doReturn(true).when(w.selector).isIncognitoSelected();
        home.dismiss();
        assertEquals("", address.getText().toString());
    }

    // Home's incognito page, opened over a regular page, has a blank address and no status icon:
    // the regular page's "not secure" icon isn't the incognito tabs'. It comes back with the page
    // when home goes.
    @Test
    public void homeHidesTheShownPagesSecurityIcon() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("http://a1/", false);
        w.restored(a1);
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        View status = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(status);
        bar.addView(address);
        address.setText("a1");
        w.start(spaceButton);
        w.shell.setAddressStatusForTesting(status);
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        assertTrue(home.isIncognito());
        assertEquals(View.GONE, status.getVisibility());
        home.dismiss();
        assertEquals(View.VISIBLE, status.getVisibility());
    }

    // Home's hint outlasts Chromium setting its own again (its binder does whenever its model
    // changes, such as when the search engine loads after a restored tab): the binder asks
    // AddressHint first. Once home goes, the address has Chromium's hint back.
    @Test
    public void homesHintOutlastsChromiumsOwn() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("http://a1/", false);
        w.restored(a1);
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(address);
        address.setHint("Search Google or type URL");
        w.start(spaceButton);
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        String homeHint = w.activity.getString(R.string.lb_home_address_hint);
        assertEquals(homeHint, address.getHint().toString());
        assertEquals(
                homeHint,
                app.littlebrowser.lb.toolbar.AddressHint.shown(address, "Search Google or type URL")
                        .toString());
        home.dismiss();
        assertEquals("Search Google or type URL", address.getHint().toString());
        assertEquals(
                "Search Google or type URL",
                app.littlebrowser.lb.toolbar.AddressHint.shown(address, "Search Google or type URL")
                        .toString());
    }

    // Home gives the status view back as Chromium has it: a secure page's, which Chromium keeps
    // gone on a phone, stays gone; one Chromium shows while home is up is hidden again, and shows
    // once home goes.
    @Test
    public void homeGivesTheStatusIconBackAsChromiumHasIt() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1);
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        View status = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(status);
        bar.addView(address);
        status.setVisibility(View.GONE);
        w.start(spaceButton);
        w.shell.setAddressStatusForTesting(status);
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        assertEquals(View.GONE, status.getVisibility());
        home.dismiss();
        assertEquals(View.GONE, status.getVisibility());
        // Chromium shows it (the page is no longer secure) while home is up: hidden again.
        w.shell.openIncognitoTabs();
        home = w.shell.homeForTesting();
        status.setVisibility(View.VISIBLE);
        status.layout(0, 0, 40, 40);
        assertEquals(View.GONE, status.getVisibility());
        home.dismiss();
        assertEquals(View.VISIBLE, status.getVisibility());
    }

    // Closing an incognito tab from home's incognito page, opened over a regular tab: Chromium
    // selects the regular tab again, and home stays on the incognito page.
    @Test
    public void closingAnIncognitoTabKeepsHomesIncognitoPage() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1).start();
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        assertTrue(home.isShown());
        assertTrue(home.isIncognito());
        w.select(0, TabSelectionType.FROM_CLOSE);
        assertTrue(home.isShown());
        assertTrue(home.isIncognito());
        // A tap on the regular tab shows it, though it was shown already: home goes.
        w.select(0);
        assertFalse(home.isShown());
    }

    // The incognito tabs' page with incognito tabs open: Chromium, switching to them, selects
    // their shown tab again, and the page stays over it.
    @Test
    public void theIncognitoRowKeepsTheirPageWithIncognitoTabsOpen() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        Tab secret = w.tab("https://secret/", false);
        w.restored(a1).switchesModels(secret).start();
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        assertNotNull(home);
        assertTrue(home.isShown());
        assertTrue(home.isIncognito());
        assertTrue(w.selector.isIncognitoSelected());
        // A tap on the incognito tab shown under it shows it: home goes.
        for (TabModelObserver o : new ArrayList<>(w.incognitoObservers)) {
            o.didSelectTab(secret, TabSelectionType.FROM_USER, secret.getId());
        }
        assertFalse(home.isShown());
    }

    // The incognito tabs' page with none open: leaving it shows the space's tabs again, and a tap
    // on its address opens an incognito tab to type in, as its ＋ does.
    @Test
    public void theEmptyIncognitoPageLeavesForTheSpacesTabsAndOpensATabToType() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1).switchesModels();
        TabCreator secretCreator = mock(TabCreator.class);
        doReturn(secretCreator).when(w.incognito).getTabCreator();
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(address);
        w.start(spaceButton);
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        assertTrue(w.selector.isIncognitoSelected());
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                w.activity.getWindow().getDecorView().getViewTreeObserver(),
                "dispatchOnGlobalFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(View.class, null),
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(View.class, address));
        verify(secretCreator).createNewTab(any(), eq(TabLaunchType.FROM_CHROME_UI), any());
        home.dismiss();
        assertFalse(w.selector.isIncognitoSelected());
    }

    // The empty incognito tabs' page opened over a new tab's home: leaving it shows that tab's home
    // again, Chromium's new tab page still hidden under it (the old home's going doesn't undo it).
    @Test
    public void leavingTheEmptyIncognitoPageForANewTabKeepsItsHome() {
        useFakes();
        Window w = new Window("Default");
        Tab blank = w.tab("chrome-native://newtab/", false);
        org.chromium.chrome.browser.ui.native_page.NativePage page =
                mock(org.chromium.chrome.browser.ui.native_page.NativePage.class);
        View pageView = new View(w.activity);
        doReturn(pageView).when(page).getView();
        doReturn(page).when(blank).getNativePage();
        w.restored(blank).switchesModels().start();
        w.shell.openIncognitoTabs();
        AllTabsView incognitoPage = w.shell.homeForTesting();
        assertTrue(incognitoPage.isIncognito());
        incognitoPage.dismiss();
        AllTabsView home = w.shell.homeForTesting();
        assertNotNull(home);
        assertTrue(home.isShown());
        assertTrue(home.isForNewTab());
        assertEquals(View.INVISIBLE, pageView.getVisibility());
    }

    // A space picked from the incognito tabs' page, the shown one included: Chromium switches back
    // to the regular tabs, and home shows the space's page over them.
    @Test
    public void aSpaceFromTheIncognitoPageShowsItsPage() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        Tab secret = w.tab("https://secret/", false);
        w.restored(a1).switchesModels(secret).start();
        w.shell.openIncognitoTabs();
        AllTabsView home = w.shell.homeForTesting();
        w.shell.showSpace(w.shell.currentSpaceId());
        assertFalse(w.selector.isIncognitoSelected());
        assertTrue(home.isShown());
        assertFalse(home.isIncognito());
    }

    // The window's own space picked in the sheet, not the first one: home shows its page, from the
    // incognito tabs' page and swiped to another space's alike.
    @Test
    public void theShownSpacePickedBringsHomeToItsPage() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).switchesModels(w.tab("https://secret/", false));
        w.start();
        w.shell.switchTo("c");
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        AllTabsViewTest.layOut(home);
        home.scrollToSpace("a");
        AllTabsViewTest.layOut(home);
        assertEquals("a", AllTabsViewTest.pageShown(home));
        w.shell.showSpace("c");
        AllTabsViewTest.layOut(home);
        assertEquals("c", AllTabsViewTest.pageShown(home));

        w.shell.openIncognitoTabs();
        AllTabsViewTest.layOut(home);
        w.shell.showSpace("c");
        assertSame(home, w.shell.homeForTesting());
        AllTabsViewTest.layOut(home);
        assertEquals("c", AllTabsViewTest.pageShown(home));
    }

    // Home swiped to another space's page: its address and the panel's New tab are for a new tab in
    // that space, as the page's ＋ is.
    @Test
    public void homesAddressAndPanelMakeTabsInTheSpaceInView() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false));
        android.widget.LinearLayout bar = new android.widget.LinearLayout(w.activity);
        View spaceButton = new View(w.activity);
        android.widget.EditText address = new android.widget.EditText(w.activity);
        bar.addView(spaceButton);
        bar.addView(address);
        w.start(spaceButton);
        LbPhoneShell.SidebarToolbar toolbar = mock(LbPhoneShell.SidebarToolbar.class);
        w.shell.setSidebarToolbar(toolbar);
        assertEquals("a", w.shell.currentSpaceId());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        w.shell.homeForTesting().scrollToSpace("c");
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                w.activity.getWindow().getDecorView().getViewTreeObserver(),
                "dispatchOnGlobalFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(View.class, null),
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(View.class, address));
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        assertEquals("c", w.shell.currentSpaceId());
        verify(toolbar).focusAddress();

        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        w.shell.homeForTesting().scrollToSpace("a");
        w.shell.onPanelAction(PagePanel.Action.NEW_TAB);
        assertEquals("a", w.shell.currentSpaceId());
        app.littlebrowser.lb.search.NewTabSearch.end(w.activity);
    }

    /** Every text shown in {@code view} and its children. */
    private static List<String> textsIn(@Nullable View view) {
        List<String> texts = new ArrayList<>();
        if (view instanceof TextView text) texts.add(text.getText().toString());
        if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) {
                texts.addAll(textsIn(group.getChildAt(i)));
            }
        }
        return texts;
    }

    // Home's ✕ on the shown pinned tab puts it to sleep rather than closing it: home stays all the
    // same, over the tab shown in its place.
    @Test
    public void sleepingTheShownPinnedTabFromHomeKeepsHome() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        Tab other = w.tab("https://other/", false);
        w.restored(pinned, other).start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        assertTrue(
                LbPhoneShell.interceptClose(
                        w.model,
                        TabClosureParams.closeTab(pinned).allowUndo(false).build(),
                        true));
        verify(pinned).discard();
        assertSame(other, w.shown());
        assertTrue(home.isShown());
    }

    // The shown tab closing with no tab shown in its place (the window's last) leaves no note
    // behind: a tab shown later takes home away as usual.
    @Test
    public void closingTheLastTabLeavesHomeToGoLater() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1).start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        w.close(List.of(a1));
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        assertTrue(home.isShown());
        w.add(w.tab("https://b/", false));
        w.select(0);
        assertFalse(home.isShown());
    }

    // A tab that isn't the shown one closing leaves nothing behind: another tab shown next takes
    // home away.
    @Test
    public void closingAnotherTabLeavesHomeToGoAsUsual() {
        useFakes();
        Window w = new Window("Default");
        Tab a1 = w.tab("https://a1/", false);
        Tab a2 = w.tab("https://a2/", false);
        Tab a3 = w.tab("https://a3/", false);
        w.restored(a1, a2, a3).start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        w.close(List.of(a3));
        assertTrue(home.isShown());
        w.select(1);
        assertFalse(home.isShown());
    }

    // Home's ＋ over a page: the search for a new tab, home kept (out of the way while it is up),
    // so Cancel comes back to it.
    @Test
    public void homesNewTabSearchKeepsHomeToComeBackTo() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        assertNotNull(home);
        w.shell.searchForNewTab("a");
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        assertSame(home, w.shell.homeForTesting());
        assertNotNull(home.viewForTesting());
        app.littlebrowser.lb.search.NewTabSearch.end(w.activity);
    }

    /**
     * Chromium's toolbar, as far as the shell adds its bar's buttons to it: the space button, the
     * location bar with the address, and the row of buttons, in that order.
     */
    private static android.view.ViewGroup toolbar(Activity activity) {
        android.widget.FrameLayout bar = new android.widget.FrameLayout(activity);
        bar.addView(new android.widget.ImageButton(activity));
        androidx.constraintlayout.widget.ConstraintLayout location =
                new androidx.constraintlayout.widget.ConstraintLayout(activity);
        location.setId(chromiumId(activity, "location_bar"));
        android.widget.EditText address = new android.widget.EditText(activity);
        address.setId(chromiumId(activity, "url_bar"));
        location.addView(address);
        bar.addView(location, new android.widget.FrameLayout.LayoutParams(200, 80));
        android.widget.LinearLayout buttons = new android.widget.LinearLayout(activity);
        buttons.setId(chromiumId(activity, "toolbar_buttons"));
        View tabCount = new View(activity);
        tabCount.setId(chromiumId(activity, "tab_switcher_button"));
        buttons.addView(tabCount, new android.widget.LinearLayout.LayoutParams(40, 80));
        bar.addView(buttons, new android.widget.FrameLayout.LayoutParams(200, 80));
        android.view.ViewGroup content = activity.findViewById(android.R.id.content);
        content.addView(bar, new android.widget.FrameLayout.LayoutParams(400, 80));
        return bar;
    }

    private static android.widget.EditText addressIn(android.view.ViewGroup toolbar) {
        return (android.widget.EditText)
                ((android.view.ViewGroup) toolbar.getChildAt(1)).getChildAt(0);
    }

    private static android.widget.ImageView plusIn(android.view.ViewGroup toolbar) {
        return (android.widget.ImageView)
                ((android.view.ViewGroup) toolbar.getChildAt(2)).getChildAt(1);
    }

    private static int chromiumId(Activity activity, String name) {
        return activity.getResources().getIdentifier(name, "id", activity.getPackageName());
    }

    // The bar's ＋ is for a new tab of the page's kind, and says which: over an incognito page an
    // incognito one, its search leaving the incognito tabs shown; over any other, the space's.
    @Test
    public void theBarsPlusStaysInIncognito() {
        useFakes();
        Window w = new Window("Default");
        android.view.ViewGroup bar = toolbar(w.activity);
        w.restored(w.tab("https://a1/", false))
                .switchesModels(w.tab("https://secret/", false))
                .start(bar.getChildAt(0));
        LbPhoneShell.SidebarToolbar chromiums = mock(LbPhoneShell.SidebarToolbar.class);
        w.shell.setSidebarToolbar(chromiums);
        View plus = plusIn(bar);
        assertEquals(View.VISIBLE, plus.getVisibility());
        assertEquals("New tab", String.valueOf(plus.getContentDescription()));
        plus.performClick();
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        verify(chromiums).focusAddress();
        assertFalse(w.selector.isIncognitoSelected());
        app.littlebrowser.lb.search.NewTabSearch.end(w.activity);

        w.selector.selectModel(true);
        assertEquals(View.VISIBLE, plus.getVisibility());
        assertEquals("New incognito tab", String.valueOf(plus.getContentDescription()));
        plus.performClick();
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        verify(chromiums, org.mockito.Mockito.times(2)).focusAddress();
        assertTrue(w.selector.isIncognitoSelected());
        app.littlebrowser.lb.search.NewTabSearch.end(w.activity);
    }

    // Cancel is readable on incognito's dark bar and on the regular one, whichever came first.
    @Test
    public void cancelTakesTheColourOfTheTabsShown() {
        useFakes();
        Window w = new Window("Default");
        android.view.ViewGroup bar = toolbar(w.activity);
        w.restored(w.tab("https://a1/", false))
                .switchesModels(w.tab("https://secret/", false))
                .start(bar.getChildAt(0));
        android.widget.TextView cancel = (android.widget.TextView) w.shell.cancelForTesting();
        int regular = Accent.of(w.activity, /* incognito= */ false);
        int incognito = Accent.of(w.activity, /* incognito= */ true);
        assertTrue(regular != incognito);
        assertEquals(regular, cancel.getCurrentTextColor());
        w.selector.selectModel(true);
        assertEquals(incognito, cancel.getCurrentTextColor());
        w.selector.selectModel(false);
        assertEquals(regular, cancel.getCurrentTextColor());
    }

    // A page's theme colour comes after its address: ＋ follows the address's text then, which
    // Chromium may colour only after telling the shell.
    @Test
    public void theBarsButtonsFollowAPagesThemeColour() {
        useFakes();
        Window w = new Window("Default");
        android.view.ViewGroup bar = toolbar(w.activity);
        Tab a1 = w.tab("https://a1/", false);
        w.restored(a1).start(bar.getChildAt(0));
        ArgumentCaptor<TabObserver> watching = ArgumentCaptor.forClass(TabObserver.class);
        verify(a1, org.mockito.Mockito.atLeastOnce()).addObserver(watching.capture());
        for (TabObserver o : watching.getAllValues()) o.onDidChangeThemeColor(a1, 0xFF112233);
        addressIn(bar).setTextColor(0xFFFEFEFE);
        org.robolectric.shadows.ShadowLooper.idleMainLooper();
        assertEquals(0xFFFEFEFE, plusIn(bar).getImageTintList().getDefaultColor());
    }

    // What was typed in a search for a new tab is back in the window made again (a theme change):
    // it stays, and is for a new tab still. A search just begun starts blank.
    @Test
    public void aSearchForANewTabGoesOnInTheWindowMadeAgain() {
        useFakes();
        Window w = new Window("Default");
        android.view.ViewGroup bar = toolbar(w.activity);
        w.restored(w.tab("https://a1/", false)).start(bar.getChildAt(0));
        android.widget.EditText address = addressIn(bar);
        address.setText("wiki");
        app.littlebrowser.lb.search.NewTabSearch.resume(w.activity);
        moveFocus(w.activity, null, address);
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        assertEquals("wiki", address.getText().toString());
        moveFocus(w.activity, address, null);
        assertFalse(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        // The page's address, tapped then, is the page's.
        moveFocus(w.activity, null, address);
        assertFalse(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        moveFocus(w.activity, address, null);
        app.littlebrowser.lb.search.NewTabSearch.start(w.activity);
        moveFocus(w.activity, null, address);
        assertEquals("", address.getText().toString());
        moveFocus(w.activity, address, null);
    }

    private static void moveFocus(Activity activity, @Nullable View from, @Nullable View to) {
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                activity.getWindow().getDecorView().getViewTreeObserver(),
                "dispatchOnGlobalFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(View.class, from),
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(View.class, to));
    }

    /** Has {@code w}'s incognito tabs take a new tab as Chromium does: added, then shown. */
    private static void makesIncognitoTabs(Window w) {
        TabCreator creator = mock(TabCreator.class);
        doReturn(creator).when(w.incognito).getTabCreator();
        doAnswer(
                        i -> {
                            Tab made = w.tab("chrome-native://newtab/", false);
                            w.secret.add(0, made);
                            w.selector.selectModel(true);
                            return made;
                        })
                .when(creator)
                .createNewTab(any(), anyInt(), any());
    }

    // The page panel's Incognito from a new tab's home, with no incognito tab open: home going
    // doesn't take the window back to the regular tabs, where the search would be kept in the
    // history. The same from the empty incognito tabs' page over that new tab.
    @Test
    public void thePanelsIncognitoIsNeverARegularSearch() {
        useFakes();
        for (boolean fromIncognitoPage : new boolean[] {false, true}) {
            Window w = new Window("Default");
            w.restored(w.tab("chrome-native://newtab/", false)).switchesModels().start();
            makesIncognitoTabs(w);
            LbPhoneShell.SidebarToolbar chromiums = mock(LbPhoneShell.SidebarToolbar.class);
            w.shell.setSidebarToolbar(chromiums);
            if (fromIncognitoPage) w.shell.openIncognitoTabs();
            assertTrue(w.shell.homeForTesting().isShown());
            w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
            assertTrue(w.selector.isIncognitoSelected());
            assertEquals(1, w.secret.size());
            verify(chromiums).focusAddress();
        }
    }

    // With a keyboard in use Android moves the focus on by itself, and tells of it as coming from
    // no view: the search is over all the same, and the page's address is the page's.
    @Test
    public void aSearchEndsWhenTheFocusMovesOnByItself() {
        useFakes();
        Window w = new Window("Default");
        android.view.ViewGroup bar = toolbar(w.activity);
        w.restored(w.tab("https://a1/", false)).start(bar.getChildAt(0));
        app.littlebrowser.lb.search.NewTabSearch.start(w.activity);
        moveFocus(w.activity, null, addressIn(bar));
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        moveFocus(w.activity, null, bar.getChildAt(0));
        assertFalse(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
    }

    /**
     * A window whose Back ends the typing, as Chromium's does, with its bar and {@code secrets}, on
     * a regular page.
     */
    private Window typingWindow(android.widget.EditText[] address, String... secrets) {
        BackActivity activity =
                Robolectric.buildActivity(BackActivity.class, intent("Default", null))
                        .setup()
                        .get();
        Window w = new Window(activity);
        android.view.ViewGroup bar = toolbar(activity);
        address[0] = addressIn(bar);
        address[0].setFocusableInTouchMode(true);
        activity.findViewById(android.R.id.content).setFocusableInTouchMode(true);
        // Robolectric's activity has no focused view but the one it is told of.
        activity.getWindow()
                .getDecorView()
                .getViewTreeObserver()
                .addOnGlobalFocusChangeListener(
                        (from, to) ->
                                org.robolectric.Shadows.shadowOf(activity).setCurrentFocus(to));
        Tab[] open = new Tab[secrets.length];
        for (int i = 0; i < secrets.length; i++) open[i] = w.tab(secrets[i], false);
        w.restored(w.tab("https://a1/", false)).switchesModels(open);
        makesIncognitoTabs(w);
        TabRemover secretRemover = mock(TabRemover.class);
        doReturn(secretRemover).when(w.incognito).getTabRemover();
        doAnswer(
                        i -> {
                            TabClosureParams params = i.getArgument(0);
                            w.secret.removeAll(params.tabs);
                            return null;
                        })
                .when(secretRemover)
                .forceCloseTabs(any());
        activity.getOnBackPressedDispatcher()
                .addCallback(
                        new androidx.activity.OnBackPressedCallback(true) {
                            @Override
                            public void handleOnBackPressed() {
                                mChromiumsBacks++;
                                stopTyping(activity);
                            }
                        });
        w.start(bar.getChildAt(0));
        LbPhoneShell.SidebarToolbar chromiums = mock(LbPhoneShell.SidebarToolbar.class);
        doAnswer(i -> address[0].requestFocus()).when(chromiums).focusAddress();
        w.shell.setSidebarToolbar(chromiums);
        return w;
    }

    private int mChromiumsBacks;

    private static void stopTyping(Activity activity) {
        activity.findViewById(android.R.id.content).requestFocus();
    }

    // Cancel in the panel's Incognito search goes back to the page it was chosen over, and the
    // blank incognito tab made for it goes.
    @Test
    public void cancellingThePanelsIncognitoShowsThePageAgain() {
        useFakes();
        android.widget.EditText[] address = new android.widget.EditText[1];
        Window w = typingWindow(address);
        w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
        assertTrue(w.selector.isIncognitoSelected());
        assertEquals(1, w.secret.size());
        assertTrue(address[0].isFocused());
        w.shell.cancelForTesting().performClick();
        assertFalse(address[0].isFocused());
        assertFalse(w.selector.isIncognitoSelected());
        assertEquals("https://a1/", w.selector.getCurrentTab().getUrl().getSpec());
        assertTrue(w.secret.isEmpty());
        assertNull(w.shell.homeForTesting());
    }

    // Back before the address has the keyboard goes back too, and isn't the page's as well.
    @Test
    public void backBeforeThePanelsIncognitoIsTypedInGoesBackOnce() {
        useFakes();
        android.widget.EditText[] address = new android.widget.EditText[1];
        Window w = typingWindow(address);
        w.shell.setSidebarToolbar(mock(LbPhoneShell.SidebarToolbar.class));
        w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
        assertFalse(address[0].isFocused());
        w.shell.cancelTyping();
        assertFalse(w.selector.isIncognitoSelected());
        assertTrue(w.secret.isEmpty());
        assertEquals(0, mChromiumsBacks);
    }

    // The incognito tabs already open stay when the search is cancelled.
    @Test
    public void cancellingThePanelsIncognitoKeepsTheOpenIncognitoTabs() {
        useFakes();
        android.widget.EditText[] address = new android.widget.EditText[1];
        Window w = typingWindow(address, "https://secret/");
        w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
        assertTrue(w.selector.isIncognitoSelected());
        w.shell.cancelForTesting().performClick();
        assertFalse(w.selector.isIncognitoSelected());
        assertEquals(1, w.secret.size());
    }

    // Chosen on home, Cancel shows home again: the space's page, or the incognito tabs'.
    @Test
    public void cancellingThePanelsIncognitoShowsHomeAgain() {
        useFakes();
        for (boolean incognitoPage : new boolean[] {false, true}) {
            for (String[] open : new String[][] {{}, {"https://secret/"}}) {
                android.widget.EditText[] address = new android.widget.EditText[1];
                Window w = typingWindow(address, open);
                if (incognitoPage) {
                    w.shell.openIncognitoTabs();
                } else {
                    assertTrue(LbPhoneShell.showAllTabs(w.activity));
                }
                w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
                assertTrue(w.selector.isIncognitoSelected());
                assertTrue(address[0].isFocused());
                w.shell.cancelForTesting().performClick();
                AllTabsView home = w.shell.homeForTesting();
                assertNotNull(home);
                assertTrue(home.isShown());
                assertFalse(home.isForNewTab());
                assertEquals(incognitoPage, home.isIncognito());
                assertEquals(incognitoPage, w.selector.isIncognitoSelected());
                assertEquals(open.length, w.secret.size());
            }
        }
    }

    // A search that ended by a pick isn't gone back from: Back then is the page's. Nor is one begun
    // on an incognito page, which Cancel shows.
    @Test
    public void onlyCancelLeavesThePanelsIncognito() {
        useFakes();
        android.widget.EditText[] address = new android.widget.EditText[1];
        Window w = typingWindow(address);
        w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
        stopTyping(w.activity);
        w.shell.cancelTyping();
        assertTrue(w.selector.isIncognitoSelected());
        assertEquals(1, w.secret.size());

        w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
        assertTrue(address[0].isFocused());
        w.shell.cancelTyping();
        assertFalse(address[0].isFocused());
        assertTrue(w.selector.isIncognitoSelected());
        assertEquals(1, w.secret.size());
    }

    // With incognito tabs open the panel's Incognito searches from the one shown, making none.
    @Test
    public void thePanelsIncognitoSearchesFromAnIncognitoTab() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false))
                .switchesModels(w.tab("https://secret/", false))
                .start();
        makesIncognitoTabs(w);
        w.shell.onPanelAction(PagePanel.Action.INCOGNITO);
        assertTrue(w.selector.isIncognitoSelected());
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(w.activity));
        assertEquals(1, w.secret.size());
        app.littlebrowser.lb.search.NewTabSearch.end(w.activity);
    }

    // A new tab in another profile's space (its empty page's New tab, on home): the search is in
    // that profile's window, which shows the space and comes up, not in this one behind it; it
    // starts once that window has focus, which Chromium would otherwise take the address from.
    @Test
    public void aNewTabInAnotherProfilesSpaceIsSearchedForInItsWindow() {
        useFakes();
        Window personal = new Window("Default");
        personal.restored(personal.tab("https://a1/", false)).start();
        Window work = new Window("Profile 1");
        work.restored(work.tab("https://w1/", false)).start();
        LbPhoneShell.SidebarToolbar personalBar = mock(LbPhoneShell.SidebarToolbar.class);
        LbPhoneShell.SidebarToolbar workBar = mock(LbPhoneShell.SidebarToolbar.class);
        personal.shell.setSidebarToolbar(personalBar);
        work.shell.setSidebarToolbar(workBar);
        personal.shell.searchForNewTab("w");
        assertEquals(List.of(work.activity.getTaskId()), mMoves);
        // The search starts once that window has focus, which it gets after coming up.
        View workWindow = work.activity.getWindow().getDecorView();
        if (!workWindow.hasWindowFocus()) {
            assertFalse(app.littlebrowser.lb.search.NewTabSearch.isOn(work.activity));
        }
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                workWindow.getViewTreeObserver(),
                "dispatchOnWindowFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(boolean.class, true));
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(work.activity));
        assertFalse(app.littlebrowser.lb.search.NewTabSearch.isOn(personal.activity));
        verify(workBar).focusAddress();
        verify(personalBar, never()).focusAddress();
        assertEquals("a", personal.shell.currentSpaceId());
        app.littlebrowser.lb.search.NewTabSearch.end(work.activity);
    }

    // A new tab in another profile's space whose window isn't open: that window opens, and its
    // search starts as it comes up; a window that comes up long after doesn't start one.
    @Test
    public void aNewTabInASpaceWhoseWindowOpensIsSearchedForThere() {
        useFakes();
        List<String> opened = new ArrayList<>();
        LbPhoneShell.setProfileWindowOpener((from, dir, id) -> opened.add(dir + " " + id));
        Window personal = new Window("Default");
        personal.restored(personal.tab("https://a1/", false)).start();
        personal.shell.searchForNewTab("w");
        assertEquals(List.of("Profile 1 w"), opened);
        assertFalse(app.littlebrowser.lb.search.NewTabSearch.isOn(personal.activity));
        Window work = new Window("Profile 1");
        work.restored(work.tab("https://w1/", false)).start();
        assertEquals("w", work.shell.currentSpaceId());
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                work.activity.getWindow().getDecorView().getViewTreeObserver(),
                "dispatchOnWindowFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(boolean.class, true));
        assertTrue(app.littlebrowser.lb.search.NewTabSearch.isOn(work.activity));
        app.littlebrowser.lb.search.NewTabSearch.end(work.activity);
        work.shell.destroy();
        work.shell = null;
        // Asked for, but the window came up only after a while: no search.
        org.robolectric.shadows.ShadowSystemClock.advanceBy(
                java.time.Duration.ofMillis(ProfileWindows.OPENING_MS));
        personal.shell.searchForNewTab("w");
        org.robolectric.shadows.ShadowSystemClock.advanceBy(
                java.time.Duration.ofMillis(ProfileWindows.OPENING_MS));
        Window late = new Window("Profile 1");
        late.restored(late.tab("https://w1/", false)).start();
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                late.activity.getWindow().getDecorView().getViewTreeObserver(),
                "dispatchOnWindowFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(boolean.class, true));
        assertFalse(app.littlebrowser.lb.search.NewTabSearch.isOn(late.activity));
    }

    // A window coming to the front asks sync to check the store (sync decides whether a check
    // ended too recently, lb-core's sync::schedule::check_on_front); losing focus asks nothing.
    @Test
    public void aWindowComingToTheFrontAsksSyncToCheck() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        org.mockito.Mockito.clearInvocations(mSync);
        ViewTreeObserver observer = w.activity.getWindow().getDecorView().getViewTreeObserver();
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                observer,
                "dispatchOnWindowFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(boolean.class, false));
        verify(mSync, never()).cameToFront();
        org.robolectric.util.ReflectionHelpers.callInstanceMethod(
                observer,
                "dispatchOnWindowFocusChange",
                org.robolectric.util.ReflectionHelpers.ClassParameter.from(boolean.class, true));
        verify(mSync).cameToFront();
    }

    // Another profile's space no window shows: its profile's window shows it and comes up.
    @Test
    public void anotherProfilesSpaceShowsInItsOpenWindow() {
        useFakes();
        Window personal = new Window("Default").start();
        Window work = new Window("Profile 1").start();
        personal.shell.switchTo("x");
        assertEquals("x", work.shell.currentSpaceId());
        assertEquals("a", personal.shell.currentSpaceId());
        assertEquals(List.of(work.activity.getTaskId()), mMoves);
    }

    // So does a tab picked in it.
    @Test
    public void anotherProfilesTabShowsInItsOpenWindow() {
        useFakes();
        mFakeStore.of("x").add(saved("https://x1/", false));
        mFakeStore.of("x").add(saved("https://x2/", false));
        Window personal = new Window("Default").start();
        Window work = new Window("Profile 1").start();
        personal.shell.showTab("x", 1, "https://x2/");
        assertEquals("x", work.shell.currentSpaceId());
        assertEquals("https://x2/", work.shown().getUrl().getSpec());
        assertEquals(List.of(work.activity.getTaskId()), mMoves);
    }

    // It is the one picked, not another on its address, whatever that window showed until then.
    @Test
    public void anotherProfilesTabIsNotItsTwin() {
        useFakes();
        mFakeStore.of("x").add(saved("https://mail/", true));
        mFakeStore.of("x").add(saved("https://news/", false));
        mFakeStore.of("x").add(saved("https://mail/", false));
        Window personal = new Window("Default").start();
        Window work = new Window("Profile 1");
        work.restored(work.tab("https://w1/", false)).start();
        personal.shell.showTab("x", 2, "https://mail/");
        assertEquals("x", work.shell.currentSpaceId());
        assertEquals("https://mail/", work.shown().getUrl().getSpec());
        assertFalse(work.shown().getIsPinned());
    }

    // With no window of the profile open, one opens on the space: once, until it is up.
    @Test
    public void anotherProfilesWindowOpensOnceOnTheSpace() {
        useFakes();
        List<String> opened = new ArrayList<>();
        LbPhoneShell.setProfileWindowOpener((from, dir, id) -> opened.add(dir + " " + id));
        Window personal = new Window("Default").start();
        personal.shell.switchTo("w");
        personal.shell.switchTo("w");
        assertEquals(List.of("Profile 1 w"), opened);
        assertEquals(List.of(), mMoves);
        // It came up, and was closed: it opens again.
        Window work = new Window("Profile 1").start();
        work.shell.destroy();
        work.shell = null;
        personal.shell.switchTo("w");
        assertEquals(List.of("Profile 1 w", "Profile 1 w"), opened);
        // One that never came up is asked for again, after a while.
        org.robolectric.shadows.ShadowSystemClock.advanceBy(
                java.time.Duration.ofMillis(ProfileWindows.OPENING_MS));
        personal.shell.switchTo("w");
        assertEquals(3, opened.size());
    }

    // A window handing over brings a window of its profile to the front.
    @Test
    public void aHandOverBringsTheProfilesWindowUp() {
        useFakes();
        Window first = new Window("Default").start();
        Window second = new Window("Default").start();
        new Window("Profile 1").start();
        new Window("Default").start();
        assertEquals(1, mMoves.size());
        assertTrue(
                Set.of(first.activity.getTaskId(), second.activity.getTaskId())
                        .contains(mMoves.get(0)));
    }

    // Holding a tablet sidebar's row shows the tab's hold menu, the desktop's right-click menu;
    // a phone, or a tab the shell doesn't list, keeps Chromium's.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "sw800dp")
    public void holdingATabletRowShowsItsHoldMenu() {
        useFakes();
        Window w = new Window("Default");
        Tab today = w.tab("https://t/", false);
        w.restored(today).start();
        View row = new View(w.activity);
        assertFalse(LbPhoneShell.showTabMenu(w.activity, 12345, row));
        assertTrue(LbPhoneShell.showTabMenu(w.activity, today.getId(), row));
        android.widget.PopupMenu popup =
                org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu();
        assertEquals(
                w.activity.getString(R.string.lb_pin),
                popup.getMenu().getItem(0).getTitle().toString());
        // Pin acts on the tab.
        org.robolectric.Shadows.shadowOf(popup)
                .getOnMenuItemClickListener()
                .onMenuItemClick(popup.getMenu().getItem(0));
        verify(w.model).pinTab(today.getId(), false);
    }

    @Test
    public void holdingARowOnAPhoneKeepsChromiumsMenu() {
        useFakes();
        Window w = new Window("Default");
        Tab today = w.tab("https://t/", false);
        w.restored(today).start();
        assertFalse(LbPhoneShell.showTabMenu(w.activity, today.getId(), new View(w.activity)));
    }

    // A tablet's Peek sheet spans the page area as the desktop's; a phone's stays Chromium's.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "sw800dp")
    public void aTabletsPeekSpansThePageArea() {
        useFakes();
        Window w = new Window("Default").start();
        View container = new View(w.activity);
        // The shell tells Chromium's sheet where Peek goes.
        assertNotNull(
                org.chromium.components.browser_ui.bottomsheet.BottomSheetContent.LbSpan.sProvider);
        int[] span = LbPhoneShell.peekSpan(container, 1000);
        assertEquals(80, span[0]);
        assertEquals(840, span[1]);
    }

    // Holding a link gives the phone's link menu wherever the shell is, a tablet too; a window
    // without the shell keeps Chromium's.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "sw800dp")
    public void holdingALinkGivesThePhonesLinkMenu() {
        useFakes();
        Window w = new Window("Default").start();
        assertTrue(LbPhoneShell.usesPhoneLinkMenu(w.activity));
        assertFalse(
                LbPhoneShell.usesPhoneLinkMenu(
                        Robolectric.buildActivity(Activity.class).setup().get()));
    }

    @Test
    public void aPhonesPeekIsChromiums() {
        useFakes();
        Window w = new Window("Default").start();
        org.junit.Assert.assertNull(LbPhoneShell.peekSpan(new View(w.activity), 1000));
    }

    /** The page facts the panel asks for, as a page would answer them. */
    private static final class FakeFacts implements LbPhoneShell.PageFacts {
        double zoom;
        boolean desktop;
        boolean adsSetting = true;
        boolean adsAllowed;
        boolean bookmarked;

        @Override
        public double zoomLevel(WebContents contents) {
            return zoom;
        }

        @Override
        public void setZoomLevel(WebContents contents, double level) {
            zoom = level;
        }

        @Override
        public boolean desktopSite(WebContents contents) {
            return desktop;
        }

        @Override
        public boolean hasAdsSetting(String url) {
            return adsSetting;
        }

        @Override
        public boolean adsAllowed(WebContents contents, String url) {
            return adsAllowed;
        }

        @Override
        public boolean bookmarked(Tab tab) {
            return bookmarked;
        }
    }

    // Swiping the bar up opens the page panel on a phone, for the page shown: its domain, where
    // back goes, pin and bookmark, zoom, desktop site and the ads setting as the page has them.
    @Test
    public void swipingTheBarUpOpensThePagePanel() {
        useFakes();
        FakeFacts facts = new FakeFacts();
        facts.bookmarked = true;
        facts.desktop = true;
        facts.zoom = 1.22;
        LbPhoneShell.setPageFactsForTesting(facts);
        Window w = new Window("Default");
        Tab tab = w.tab("https://www.example.com/a", true);
        doReturn(true).when(tab).canGoBack();
        w.restored(tab).start();
        assertFalse(LbPhoneShell.onBarSwipedUp(null));
        assertTrue(LbPhoneShell.onBarSwipedUp(w.activity));
        PagePanel panel = w.shell.panelForTesting();
        assertNotNull(panel);
        verify(mSheets).requestShowContent(panel, true);
        PagePanel.State state = panel.state();
        assertTrue(state.onPage);
        assertEquals("example.com", state.domain);
        assertTrue(state.canGoBack);
        assertFalse(state.canGoForward);
        assertTrue(state.pinned);
        assertTrue(state.bookmarked);
        assertTrue(state.desktopSite);
        assertEquals(1.22, state.zoomLevel, 1e-9);
        assertTrue(state.hasAdsSetting);
        assertFalse(state.adsAllowed);
        assertTrue(state.otherSpaces);
        w.shell.destroy();
        w.shell = null;
    }

    // On a tablet the swipe stays Chromium's: the sidebar has the tabs and the ⋮ menu.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "sw800dp")
    public void aTabletKeepsChromiumsSwipe() {
        useFakes();
        LbPhoneShell.setPageFactsForTesting(new FakeFacts());
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        assertFalse(LbPhoneShell.onBarSwipedUp(w.activity));
        assertNull(w.shell.panelForTesting());
        w.shell.destroy();
        w.shell = null;
    }

    // Cancel while typing does what Back does there: Chromium's handler for the focused address
    // takes it.
    @Test
    public void cancelIsBack() {
        useFakes();
        BackActivity activity =
                Robolectric.buildActivity(BackActivity.class, intent("Default", null))
                        .setup()
                        .get();
        Window w = new Window(activity).start();
        int[] backs = new int[1];
        activity.getOnBackPressedDispatcher()
                .addCallback(
                        new androidx.activity.OnBackPressedCallback(true) {
                            @Override
                            public void handleOnBackPressed() {
                                backs[0]++;
                            }
                        });
        w.shell.cancelTyping();
        assertEquals(1, backs[0]);
    }

    // Typing in a search for a new tab, the address says where it will open; otherwise it keeps
    // Chromium's hint.
    @Test
    public void aNewTabsSearchSaysWhereItOpens() {
        Activity a = Robolectric.buildActivity(Activity.class).setup().get();
        assertEquals(
                a.getString(R.string.lb_new_tab_in, "Personal"),
                LbPhoneShell.newTabHint(a, true, true, false, "Personal"));
        assertEquals(
                a.getString(R.string.lb_new_incognito_tab),
                LbPhoneShell.newTabHint(a, true, true, true, "Personal"));
        assertEquals(a.getString(R.string.lb_new_tab), LbPhoneShell.newTabHint(a, true, true, false, ""));
        assertNull(LbPhoneShell.newTabHint(a, true, false, false, "Personal"));
        assertNull(LbPhoneShell.newTabHint(a, false, true, false, "Personal"));
    }

    // Chromium's mic and clear buttons end at its spacer; it moves to Cancel's start, so they sit
    // before Cancel, not under it.
    @Test
    public void theAddressButtonsSitBeforeCancel() {
        Activity a = Robolectric.buildActivity(Activity.class).setup().get();
        androidx.constraintlayout.widget.ConstraintLayout bar =
                new androidx.constraintlayout.widget.ConstraintLayout(a);
        View spacer = new View(a);
        androidx.constraintlayout.widget.ConstraintLayout.LayoutParams params =
                new androidx.constraintlayout.widget.ConstraintLayout.LayoutParams(10, 0);
        params.startToEnd =
                androidx.constraintlayout.widget.ConstraintLayout.LayoutParams.PARENT_ID;
        bar.addView(spacer, params);
        View cancel = new View(a);
        LbPhoneShell.addAtEnd(bar, cancel, new ArrayList<>());
        LbPhoneShell.anchorBefore(spacer, cancel);
        androidx.constraintlayout.widget.ConstraintLayout.LayoutParams after =
                (androidx.constraintlayout.widget.ConstraintLayout.LayoutParams)
                        spacer.getLayoutParams();
        assertEquals(cancel.getId(), after.startToStart);
        assertEquals(
                androidx.constraintlayout.widget.ConstraintLayout.LayoutParams.UNSET,
                after.startToEnd);
    }

    // The hold menu's Close says it closes the tab, and that a pinned tab that is awake sleeps.
    @Test
    public void theHoldMenusCloseSaysWhatItDoes() {
        assertEquals(R.string.lb_close_tab, LbPhoneShell.holdCloseLabel(false, false));
        assertEquals(R.string.lb_close_tab_sleeps, LbPhoneShell.holdCloseLabel(true, false));
        assertEquals(R.string.lb_close_tab, LbPhoneShell.holdCloseLabel(true, true));
    }

    // Home's blank address, before it is tapped, says "Search or address"; once typing, the new
    // tab's hint; over a page, Chromium's.
    @Test
    public void homesAddressSaysSearchOrAddress() {
        Activity a = Robolectric.buildActivity(Activity.class).setup().get();
        assertEquals(
                a.getString(R.string.lb_home_address_hint),
                LbPhoneShell.addressHint(a, false, false, false, "Personal", true));
        assertEquals(
                a.getString(R.string.lb_new_tab_in, "Personal"),
                LbPhoneShell.addressHint(a, true, true, false, "Personal", true));
        assertNull(LbPhoneShell.addressHint(a, false, false, false, "Personal", false));
        assertNull(LbPhoneShell.addressHint(a, true, false, false, "Personal", true));
    }

    // Back on a new tab's home closes the new tab and shows the tab shown before it.
    @Test
    public void leavingANewTabShowsTheTabBefore() {
        useFakes();
        Window w = new Window("Default");
        w.restored(
                        w.tab("https://a1/", false),
                        w.tab("https://b1/", false),
                        w.tab("chrome-native://newtab/", false))
                .start();
        w.select(1);
        w.select(2);
        assertEquals(2, w.shell.otherRegularTabs());
        AllTabsView home = w.shell.homeForTesting();
        assertTrue(home.isShown());
        w.shell.leaveNewTab();
        assertEquals(java.util.List.of("https://a1/", "https://b1/"), w.urls());
        assertEquals(1, w.index);
        // Home went with the new tab: the page shows.
        assertFalse(home.isShown());
        // On a page it does nothing.
        w.shell.leaveNewTab();
        assertEquals(2, w.tabs.size());
    }

    // The spaces sheet's count: the shown space's pages, not a new tab that shows nothing yet.
    @Test
    public void aSpacesTabCountLeavesOutNewTabs() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false), w.tab("chrome-native://newtab/", false)).start();
        assertEquals(1, w.shell.tabCountOf(w.shell.currentSpaceId()));
    }

    // On a phone home stands in for the new tab page, so the bar keeps its address there.
    @Test
    public void homeReplacesTheNewTabPageOnAPhone() {
        useFakes();
        Window w = new Window("Default");
        assertFalse(LbPhoneShell.replacesNewTabPage(null));
        assertFalse(LbPhoneShell.replacesNewTabPage(w.activity));
        w.restored(w.tab("https://a1/", true)).start();
        assertTrue(LbPhoneShell.replacesNewTabPage(w.activity));
    }

    // A tablet keeps Chromium's new tab page, its search box and all.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "sw800dp")
    public void aTabletKeepsTheNewTabPage() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        assertFalse(LbPhoneShell.replacesNewTabPage(w.activity));
        w.shell.destroy();
        w.shell = null;
    }

    // A new tab shows home: its panel has home's items, no page.
    @Test
    public void aNewTabsPanelIsHomes() {
        useFakes();
        LbPhoneShell.setPageFactsForTesting(new FakeFacts());
        Window w = new Window("Default");
        w.restored(w.tab("chrome-native://newtab/", false)).start();
        assertFalse(w.shell.panelState().onPage);
        w.shell.destroy();
        w.shell = null;
    }

    // The panel's items: its own act on the tab (pin), Chromium's go to its menu actions (the
    // bookmark, added or removed as the page has one), and zoom steps through Chromium's levels.
    @Test
    public void thePanelsItemsAct() {
        useFakes();
        FakeFacts facts = new FakeFacts();
        LbPhoneShell.setPageFactsForTesting(facts);
        Window w = new Window("Default");
        Tab tab = w.tab("https://example.com/", false);
        w.restored(tab).start();
        List<Integer> ran = new ArrayList<>();
        w.shell.setMenuActions(ran::add);
        assertTrue(w.shell.openPagePanel());
        w.shell.onPanelAction(PagePanel.Action.PIN);
        verify(w.model).pinTab(eq(tab.getId()), anyBoolean());
        w.shell.onPanelAction(PagePanel.Action.BOOKMARK);
        assertEquals(List.of(R.id.lb_menu_add_bookmark), ran);
        facts.bookmarked = true;
        assertTrue(w.shell.openPagePanel());
        w.shell.onPanelAction(PagePanel.Action.BOOKMARK);
        assertEquals(List.of(R.id.lb_menu_add_bookmark, R.id.lb_menu_remove_bookmark), ran);
        w.shell.onPanelAction(PagePanel.Action.ZOOM_IN);
        assertEquals(0.52, facts.zoom, 1e-9);
        w.shell.onPanelAction(PagePanel.Action.ZOOM_OUT);
        w.shell.onPanelAction(PagePanel.Action.ZOOM_OUT);
        assertEquals(-0.58, facts.zoom, 1e-9);
        w.shell.onPanelAction(PagePanel.Action.ZOOM_RESET);
        assertEquals(0, facts.zoom, 1e-9);
        w.shell.onPanelAction(PagePanel.Action.RELOAD);
        verify(tab).reload();
        w.shell.destroy();
        w.shell = null;
    }

    // The address's ⌃ goes at the end of Chromium's address row, its height, and the address
    // ends before it: it joins the barriers the address ends at.
    @Test
    public void theAddressChevronSitsAtTheRowsEnd() {
        useFakes();
        Window w = new Window("Default").start();
        androidx.constraintlayout.widget.ConstraintLayout bar =
                new androidx.constraintlayout.widget.ConstraintLayout(w.activity);
        androidx.constraintlayout.widget.Barrier barrier =
                new androidx.constraintlayout.widget.Barrier(w.activity);
        barrier.setId(View.generateViewId());
        bar.addView(barrier);
        barrier.setReferencedIds(new int[] {42});
        View plus = new View(w.activity);
        LbPhoneShell.addAtEnd(bar, plus, java.util.List.of(barrier));
        assertSame(bar, plus.getParent());
        var params =
                (androidx.constraintlayout.widget.ConstraintLayout.LayoutParams)
                        plus.getLayoutParams();
        int parent = androidx.constraintlayout.widget.ConstraintLayout.LayoutParams.PARENT_ID;
        assertEquals(parent, params.endToEnd);
        assertEquals(parent, params.topToTop);
        assertEquals(parent, params.bottomToBottom);
        assertArrayEquals(new int[] {42, plus.getId()}, barrier.getReferencedIds());
    }

    /** Gives {@code w}'s window a tablet's sidebar, as Chromium's vertical tabs would. */
    private static SidebarSpaces sidebarOf(Window w) {
        return new SidebarSpacesTest.Rail(w.activity).decorate();
    }

    // A frozen pinned tab can't load its new link at once: it loads it when shown.
    @Test
    public void aSleepingPinnedTabGoesToItsNewLinkWhenShown() {
        useFakes();
        Window w = new Window("Default");
        Tab today = w.tab("https://t/", false);
        Tab pinned = w.tab("https://old/", true);
        doReturn(null).when(pinned).getWebContents();
        w.restored(today, pinned).start();
        assertTrue(w.shell.setTabLink(pinned.getId(), "https://new/"));
        verify(pinned, never()).loadUrl(any());
        w.select(1);
        ArgumentCaptor<LoadUrlParams> load = ArgumentCaptor.forClass(LoadUrlParams.class);
        verify(pinned).loadUrl(load.capture());
        assertEquals("https://new/", load.getValue().getUrl());
    }

    // A pinned page that may hold typed input is asked before its tab sleeps, and nothing changes
    // until it says so; then it sleeps as any other, home (if it is up) shows it at once, and the
    // next tab shown is the one Chromium says was shown last.
    @Test
    public void aPinnedPageWithTypedInputIsAskedBeforeItSleeps() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        Tab older = w.tab("https://older/", false);
        Tab newer = w.tab("https://newer/", false);
        doReturn(50L).when(older).getTimestampMillis();
        doReturn(90L).when(newer).getTimestampMillis();
        w.restored(pinned, older, newer).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        // One pinned row, in no group.
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
        verify(pinned).setSuppressBeforeUnloadAutoClose(true);
        verify(pinned.getWebContents()).dispatchBeforeUnload(false);
        RobolectricUtil.runAllBackgroundAndUi();
        verify(pinned, never()).discard();
        assertSame(pinned, w.shown());
        assertFalse(w.shell.snapshot().get(0).asleep);
        PinnedPages.answer(pinned, /* leave= */ true);
        verify(pinned).discard();
        assertSame(newer, w.shown());
        assertTrue(w.shell.snapshot().get(0).asleep);
        assertTrue(home.isShown());
        assertTrue(textsIn(home.viewForTesting()).contains("−"));
    }

    // The user stays on a page that asked: its tab stays shown and awake. Closing it again asks
    // again, however often, and never removes it from the pinned tabs.
    @Test
    public void stayingOnAPinnedPageKeepsItsTab() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        w.restored(pinned, w.tab("https://other/", false)).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        for (int closes = 1; closes <= 3; closes++) {
            w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
            verify(pinned.getWebContents(), times(closes)).dispatchBeforeUnload(false);
            PinnedPages.answer(pinned, /* leave= */ false);
            verify(pinned, never()).discard();
            assertSame(pinned, w.shown());
            assertFalse(w.shell.snapshot().get(0).asleep);
        }
        w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
        PinnedPages.answer(pinned, /* leave= */ true);
        verify(pinned).discard();
        assertTrue(w.tabs.contains(pinned));
    }

    // One answer for two closes puts the tab to sleep once, and doesn't remove it.
    @Test
    public void closingAPinnedTabAgainWhileItsPageIsAskedSleepsOnce() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        w.restored(w.tab("https://other/", false), pinned).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
        w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
        PinnedPages.answer(pinned, /* leave= */ true);
        verify(pinned).discard();
        assertTrue(w.tabs.contains(pinned));
    }

    // Unpinned while its page was asked (by another device), the tab closes for good once the page
    // is left, as an unpinned tab does.
    @Test
    public void aTabUnpinnedWhileItsPageIsAskedCloses() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        w.restored(pinned, w.tab("https://other/", false)).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
        w.pinned.remove(pinned);
        PinnedPages.answer(pinned, /* leave= */ true);
        verify(pinned, never()).discard();
        assertEquals(List.of("https://other/"), w.urls());
    }

    // Closing a pinned tab behind the page leaves the page alone, though another was shown later;
    // one that has gone from the window by the time its page answers is left alone too.
    @Test
    public void closingAPinnedTabBehindShowsNoOther() {
        useFakes();
        Window w = new Window("Default");
        Tab behind = w.tab("https://behind/", true);
        Tab asked = w.tab("https://asked/", true);
        Tab shown = w.tab("https://shown/", false);
        Tab later = w.tab("https://later/", false);
        doReturn(10L).when(shown).getTimestampMillis();
        doReturn(90L).when(later).getTimestampMillis();
        w.restored(behind, asked, shown, later).closesAsChromium().start();
        w.select(2);
        w.shell.closeFromHome(behind.getId(), /* incognito= */ false);
        verify(behind).discard();
        assertSame(shown, w.shown());

        PinnedPages.holdTypedInput(mRules);
        w.shell.closeFromHome(asked.getId(), /* incognito= */ false);
        // Moved to another space, say.
        w.tabs.remove(asked);
        w.index = w.tabs.indexOf(shown);
        PinnedPages.answer(asked, /* leave= */ true);
        verify(asked, never()).discard();
        assertSame(shown, w.shown());
    }

    private static boolean homeIsShown(Window w) {
        AllTabsView home = w.shell.homeForTesting();
        return home != null && home.isShown();
    }

    // Chromium shows the tab whose page asks, which takes home away: once the page is left, home
    // is back, over the page it was over. Staying on the page, the user sees that; closing the tab
    // from there then brings no home.
    @Test
    public void homeIsBackOnceAPageBehindItIsLeft() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        Tab shown = w.tab("https://shown/", false);
        w.restored(pinned, w.tab("https://other/", false), shown).closesAsChromium().start();
        doReturn(90L).when(shown).getTimestampMillis();
        PinnedPages.holdTypedInput(mRules);
        // One pinned row, in no group.
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        for (boolean leave : new boolean[] {true, false}) {
            // Awake, behind the page under home.
            w.select(0);
            w.select(2);
            assertTrue(LbPhoneShell.showAllTabs(w.activity));
            assertTrue(homeIsShown(w));
            w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
            w.select(0);
            assertFalse(homeIsShown(w));
            PinnedPages.answer(pinned, leave);
            assertEquals(leave, homeIsShown(w));
            assertSame(leave ? shown : pinned, w.shown());
        }
        verify(pinned).discard();

        w.shell.onHoldMenu(pinned.getId(), HoldMenu.Action.CLOSE, "");
        PinnedPages.answer(pinned, /* leave= */ true);
        verify(pinned, times(2)).discard();
        assertSame(shown, w.shown());
        assertFalse(homeIsShown(w));
    }

    // A page opened from home before the closed tab's page has answered stays in view, whether
    // that shows its question over it or needs none; so does the page under home, once the user has
    // sent home away.
    @Test
    public void homeDoesNotCoverAPageOpenedMeanwhile() {
        useFakes();
        Window w = new Window("Default");
        Tab opened = w.tab("https://opened/", false);
        Tab unasked = w.tab("https://unasked/", true);
        Tab asked = w.tab("https://asked/", true);
        Tab under = w.tab("https://under/", true);
        doReturn(90L).when(opened).getTimestampMillis();
        w.restored(w.tab("https://other/", false), opened, unasked, asked, under);
        w.closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        // Three pinned rows, in no group.
        doReturn(new int[] {-1, 0, 0, 1, -1, 0, 1, 1, -1, 0, 2, 1})
                .when(mPinnedGroups)
                .rows(any(), any(), any(), any());
        for (Tab closed : new Tab[] {unasked, asked, under}) {
            w.select(0);
            assertTrue(LbPhoneShell.showAllTabs(w.activity));
            w.shell.closeFromHome(closed.getId(), /* incognito= */ false);
            if (closed == under) {
                w.shell.homeForTesting().dismiss();
            } else {
                w.select(1);
            }
            assertFalse(homeIsShown(w));
            if (closed == asked) w.select(w.tabs.indexOf(asked));
            PinnedPages.answer(closed, /* leave= */ true);
            verify(closed).discard();
            assertSame(w.tabs.get(closed == under ? 0 : 1), w.shown());
            assertFalse(homeIsShown(w));
        }
    }

    // Nor does home, or the tab shown instead of the closed one, cover an incognito tab opened
    // meanwhile, though the closed tab is still the one shown of the regular tabs.
    @Test
    public void homeDoesNotCoverAnIncognitoTabOpenedMeanwhile() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        Tab secret = w.tab("https://secret/", false);
        w.restored(pinned, w.tab("https://other/", false)).switchesModels(secret);
        w.closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        // One pinned row, in no group.
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
        w.shell.openIncognitoTabs();
        assertTrue(homeIsShown(w));
        for (TabModelObserver o : new ArrayList<>(w.incognitoObservers)) {
            o.didSelectTab(secret, TabSelectionType.FROM_USER, secret.getId());
        }
        assertFalse(homeIsShown(w));
        PinnedPages.answer(pinned, /* leave= */ true);
        verify(pinned).discard();
        assertFalse(homeIsShown(w));
        assertTrue(w.selector.isIncognitoSelected());
    }

    /**
     * A window whose first tab, {@code pinned}, holds typed input and was closed from home, and
     * whose incognito tabs the user went to before its page answered: to one open, or to home's
     * {@code page} of them.
     */
    private Window asksBehindIncognito(boolean page) {
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        w.restored(pinned, w.tab("https://other/", false), w.tab("https://opened/", false));
        w.switchesModels(w.tab("https://secret/", false)).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        // One pinned row, in no group.
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        w.shell.closeFromHome(pinned.getId(), /* incognito= */ false);
        w.shell.openIncognitoTabs();
        if (!page) w.shell.homeForTesting().dismiss();
        assertTrue(w.selector.isIncognitoSelected());
        assertEquals(page, homeIsShown(w));
        return w;
    }

    // Chromium shows the tab whose page asks over the incognito tabs, or over home's page of them:
    // they are back once the page is left. Staying on the page, the user sees that.
    @Test
    public void theIncognitoTabsAreBackOnceAPageBehindThemIsLeft() {
        useFakes();
        for (boolean page : new boolean[] {false, true}) {
            for (boolean leave : new boolean[] {true, false}) {
                Window w = asksBehindIncognito(page);
                Tab pinned = w.tabs.get(0);
                w.model.setIndex(0, TabSelectionType.FROM_USER);
                assertFalse(w.selector.isIncognitoSelected());
                assertFalse(homeIsShown(w));
                PinnedPages.answer(pinned, leave);
                verify(pinned, times(leave ? 1 : 0)).discard();
                assertEquals(leave, w.selector.isIncognitoSelected());
                assertEquals(leave && page, homeIsShown(w));
                if (leave && page) assertTrue(w.shell.homeForTesting().isIncognito());
                if (!leave) assertSame(pinned, w.shown());
                w.shell.destroy();
                w.shell = null;
                mFakeStore.windowTabs.clear();
            }
        }
    }

    // They aren't if the user has left them since: for another tab, or for the space's page of home
    // before the page asked, which is back then.
    @Test
    public void incognitoTabsTheUserLeftStayAway() {
        useFakes();
        Window opens = asksBehindIncognito(/* page= */ false);
        opens.model.setIndex(0, TabSelectionType.FROM_USER);
        opens.model.setIndex(2, TabSelectionType.FROM_USER);
        PinnedPages.answer(opens.tabs.get(0), /* leave= */ true);
        verify(opens.tabs.get(0)).discard();
        assertFalse(opens.selector.isIncognitoSelected());
        assertFalse(homeIsShown(opens));
        assertSame(opens.tabs.get(2), opens.shown());
        opens.shell.destroy();
        opens.shell = null;
        mFakeStore.windowTabs.clear();

        Window leaves = asksBehindIncognito(/* page= */ true);
        leaves.shell.showSpace(leaves.shell.currentSpaceId());
        assertFalse(leaves.selector.isIncognitoSelected());
        leaves.model.setIndex(0, TabSelectionType.FROM_USER);
        PinnedPages.answer(leaves.tabs.get(0), /* leave= */ true);
        verify(leaves.tabs.get(0)).discard();
        assertFalse(leaves.selector.isIncognitoSelected());
        assertTrue(homeIsShown(leaves));
        assertFalse(leaves.shell.homeForTesting().isIncognito());
    }

    // Unpinned while its page was asked, the tab closes for good under the incognito tabs, and they
    // stay; home's page of them too, with none open.
    @Test
    public void aTabThatClosesBehindTheIncognitoTabsLeavesThem() {
        useFakes();
        for (boolean page : new boolean[] {false, true}) {
            Window w = asksBehindIncognito(page);
            Tab asked = w.tabs.get(0);
            w.pinned.remove(asked);
            if (page) w.secret.clear();
            PinnedPages.answer(asked, /* leave= */ true);
            assertFalse(w.tabs.contains(asked));
            assertTrue(w.selector.isIncognitoSelected());
            assertEquals(page, homeIsShown(w));
            w.shell.destroy();
            w.shell = null;
            mFakeStore.windowTabs.clear();
        }
    }

    // A double tap on ✕ puts the tab to sleep and leaves it there, on home's own page and on
    // another window's; a later tap on its − removes it.
    @Test
    public void aDoubleTapOnAPinnedTabsCloseKeepsTheTab() {
        useFakes();
        Window w = new Window("Default");
        Tab mine = w.tab("https://mine/", true);
        w.restored(w.tab("https://t/", false), mine).closesAsChromium().start();
        Window other = new Window("Profile 1");
        Tab theirs = other.tab("https://theirs/", true);
        other.restored(theirs, other.tab("https://t/", false)).closesAsChromium().start();
        String space = other.shell.currentSpaceId();
        for (int taps = 1; taps <= 2; taps++) {
            w.shell.closeFromHome(mine.getId(), /* incognito= */ false);
            w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
        }
        verify(mine).discard();
        verify(theirs).discard();
        assertTrue(w.tabs.contains(mine));
        assertTrue(other.tabs.contains(theirs));
        ShadowSystemClock.advanceBy(Duration.ofMillis(PinnedSleeper.DOUBLE_TAP_MS));
        w.shell.closeFromHome(mine.getId(), /* incognito= */ false);
        w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
        assertFalse(w.tabs.contains(mine));
        assertFalse(other.tabs.contains(theirs));
    }

    // Several tabs selected (on a tablet) and closed together: today's close, the pinned ones that
    // are awake go to sleep, and none stays selected. None of them is shown instead of another,
    // though one was shown last. Closing one tab leaves a selection alone.
    @Test
    public void selectedPinnedTabsSleepAsTheOthersClose() {
        useFakes();
        Window w = new Window("Default");
        Tab pa = w.tab("https://pa/", true);
        Tab pb = w.tab("https://pb/", true);
        Tab today = w.tab("https://today/", false);
        Tab other = w.tab("https://other/", false);
        doReturn(90L).when(pb).getTimestampMillis();
        doReturn(50L).when(other).getTimestampMillis();
        w.restored(pa, pb, today, other).closesAsChromium().start();
        w.remover.closeTabs(TabClosureParams.closeTabs(List.of(pa, today, pb)).build(), true);
        assertEquals(List.of("https://pa/", "https://pb/", "https://other/"), w.urls());
        verify(pa).discard();
        verify(pb).discard();
        assertSame(other, w.shown());
        verify(w.model).clearMultiSelection(true);

        // Selected with today tabs alone, nothing of it is the shell's.
        w.remover.closeTabs(TabClosureParams.closeTabs(List.of(other)).build(), true);
        assertEquals(List.of("https://pa/", "https://pb/"), w.urls());
        verify(w.model).clearMultiSelection(anyBoolean());
    }

    // Two pages of selected pinned tabs ask, one after the other: none of the tabs is shown
    // instead of another before both have answered, and the today tab doesn't wait for them.
    @Test
    public void selectedPinnedTabsAreAskedInTurn() {
        useFakes();
        Window w = new Window("Default");
        Tab pa = w.tab("https://pa/", true);
        Tab pb = w.tab("https://pb/", true);
        Tab today = w.tab("https://today/", false);
        Tab other = w.tab("https://other/", false);
        doReturn(90L).when(pb).getTimestampMillis();
        w.restored(pa, pb, today, other).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        w.remover.closeTabs(TabClosureParams.closeTabs(List.of(pa, pb, today)).build(), true);
        assertEquals(List.of("https://pa/", "https://pb/", "https://other/"), w.urls());
        verify(pb.getWebContents(), never()).dispatchBeforeUnload(anyBoolean());
        PinnedPages.answer(pa, /* leave= */ true);
        verify(pa, never()).discard();
        assertSame(pa, w.shown());
        w.select(1);
        PinnedPages.answer(pb, /* leave= */ true);
        verify(pa).discard();
        verify(pb).discard();
        assertSame(other, w.shown());
    }

    // While one pinned page is asked, another tab goes to sleep: the one about to sleep isn't shown
    // in its place, though it was shown last.
    @Test
    public void aTabAboutToSleepIsNotShownInstead() {
        useFakes();
        Window w = new Window("Default");
        Tab asked = w.tab("https://asked/", true);
        Tab quiet = w.tab("https://quiet/", true);
        Tab other = w.tab("https://other/", false);
        doReturn(90L).when(asked).getTimestampMillis();
        w.restored(asked, quiet, other).closesAsChromium().start();
        WebContents page = asked.getWebContents();
        doReturn(TabRules.ASKS_BEFORE_LEAVING | TabRules.HAD_USER_EDITS)
                .when(mRules)
                .pageInput(page);
        w.select(1);
        w.shell.closeFromHome(asked.getId(), /* incognito= */ false);
        w.shell.closeFromHome(quiet.getId(), /* incognito= */ false);
        verify(quiet).discard();
        assertSame(other, w.shown());
    }

    /** {@code front} is the window the user is in, {@code behind} one they left. */
    private static void inFront(Window front, Window behind) {
        ApplicationStatus.onStateChangeForTesting(behind.activity, ActivityState.STOPPED);
        ApplicationStatus.onStateChangeForTesting(front.activity, ActivityState.RESUMED);
    }

    // Closed from another window's home, a pinned tab's page is asked as in its own window, which
    // Chromium brings to the front for it. Once the page is left, the window the tab was closed
    // from is back in front; staying on the page, the user stays with it.
    @Test
    public void aPinnedPageInAWindowBehindIsAskedToo() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab pin = other.tab("https://pin/", true);
        other.restored(pin, other.tab("https://theirs/", false)).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        String space = other.shell.currentSpaceId();
        for (boolean leave : new boolean[] {false, true}) {
            inFront(w, other);
            w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
            verify(pin, never()).discard();
            assertEquals(List.of(), mMoves);
            inFront(other, w);
            PinnedPages.answer(pin, leave);
        }
        verify(pin.getWebContents(), times(2)).dispatchBeforeUnload(false);
        verify(pin).discard();
        assertTrue(other.tabs.contains(pin));
        assertEquals(List.of(w.activity.getTaskId()), mMoves);
        // Saved: leaving the app saves only the window in front.
        assertTrue(mFakeStore.urls(space).contains("https://pin/"));
    }

    // One with nothing to ask sleeps where it is: no window comes to the front, nor does one if the
    // page is left without a question shown, or both windows are in view, side by side.
    @Test
    public void closingInAnotherWindowMovesNone() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://mine/", false)).start();
        Window other = new Window("Profile 1");
        Tab quiet = other.tab("https://quiet/", true);
        Tab unasked = other.tab("https://unasked/", true);
        Tab beside = other.tab("https://beside/", true);
        other.restored(quiet, unasked, beside, other.tab("https://theirs/", false));
        other.closesAsChromium().start();
        String space = other.shell.currentSpaceId();
        inFront(w, other);
        w.shell.closeInSpace(space, 0, w.shell.tabsOfSpace(space).get(0));
        verify(quiet).discard();
        PinnedPages.holdTypedInput(mRules);
        w.shell.closeInSpace(space, 1, w.shell.tabsOfSpace(space).get(1));
        PinnedPages.answer(unasked, /* leave= */ true);
        verify(unasked).discard();
        ApplicationStatus.onStateChangeForTesting(other.activity, ActivityState.RESUMED);
        w.shell.closeInSpace(space, 2, w.shell.tabsOfSpace(space).get(2));
        PinnedPages.answer(beside, /* leave= */ true);
        verify(beside).discard();
        assertEquals(List.of(), mMoves);
    }

    // The window goes while a page of it is asked, or waits to be: nothing more is done in it, and
    // another window's page gets its turn.
    @Test
    public void aWindowGoneWhileItsPageIsAskedHoldsUpNoOther() {
        useFakes();
        Window w = new Window("Default");
        Tab mine = w.tab("https://mine/", true);
        w.restored(mine, w.tab("https://t/", false)).closesAsChromium().start();
        Window other = new Window("Profile 1");
        Tab asked = other.tab("https://asked/", true);
        Tab waits = other.tab("https://waits/", true);
        other.restored(asked, waits, other.tab("https://t/", false)).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        assertTrue(LbPhoneShell.showAllTabs(other.activity));
        other.shell.closeFromHome(asked.getId(), /* incognito= */ false);
        other.shell.closeFromHome(waits.getId(), /* incognito= */ false);
        w.shell.closeFromHome(mine.getId(), /* incognito= */ false);
        for (TabModelSelectorObserver o : new ArrayList<>(other.selectorObservers)) {
            o.onDestroyed();
        }
        other.shell.destroy();
        other.shell = null;
        for (TabObserver o : observersOf(asked)) o.onDestroyed(asked);
        RobolectricUtil.runAllBackgroundAndUi();
        verify(asked, never()).discard();
        verify(waits, never()).discard();
        verify(waits.getWebContents(), never()).dispatchBeforeUnload(anyBoolean());
        PinnedPages.answer(mine, /* leave= */ true);
        verify(mine).discard();
    }

    // Ctrl+W puts a shown pinned tab to sleep at once, where Chromium asks for the keys to be
    // pressed again before it closes one, along with those selected with it. Any other tab's
    // Ctrl+W is Chromium's.
    @Test
    public void ctrlWPutsAPinnedTabToSleep() {
        useFakes();
        Window w = new Window("Default");
        Tab pinned = w.tab("https://pin/", true);
        Tab today = w.tab("https://today/", false);
        Tab secret = w.tab("https://secret/", true);
        doReturn(true).when(secret).isIncognito();
        w.restored(pinned, today).switchesModels(secret).closesAsChromium().start();
        doReturn(List.of(pinned)).when(w.model).getOrderedMultiSelectedTabs();
        int ctrlW = chromiumId(w.activity, "close_tab");
        assertNotEquals(0, ctrlW);
        assertTrue(LbPhoneShell.onMenuItem(w.activity, ctrlW));
        verify(pinned).discard();
        assertSame(today, w.shown());
        assertFalse(LbPhoneShell.onMenuItem(w.activity, ctrlW));
        w.selector.selectModel(true);
        assertFalse(LbPhoneShell.onMenuItem(w.activity, ctrlW));
        assertEquals(List.of("https://pin/", "https://today/"), w.urls());
    }

    // Shown after a switch, a pinned tab is awake at once: closing it puts it to sleep, rather
    // than closing it for good, before its page has loaded.
    @Test
    public void aPinnedTabShownAfterASwitchSleepsWhenClosed() {
        useFakes();
        SpaceStore.SavedTab mail = saved("https://mail/", true);
        mail.active = true;
        mFakeStore.of("c").add(mail);
        mFakeStore.of("c").add(saved("https://t/", false));
        Window w = new Window("Default").start();
        w.shell.switchTo("c");
        Tab pinned = w.shown();
        assertEquals("https://mail/", pinned.getUrl().getSpec());
        assertTrue(
                LbPhoneShell.interceptClose(
                        w.model, TabClosureParams.closeTab(pinned).build(), true));
        verify(pinned).discard();
    }

    // Adding a pinned tab to a group puts it after the group's tabs: one group, one header.
    @Test
    public void aPinnedTabJoiningAGroupGoesToIt() {
        useFakes();
        SpaceStore.SavedTab a = saved("https://pa/", true);
        a.groupId = "g";
        a.groupTitle = "Work";
        mFakeStore.of("a").add(a);
        mFakeStore.of("a").add(saved("https://pb/", true));
        mFakeStore.of("a").add(saved("https://pc/", true));
        Window w = new Window("Default");
        Tab pa = w.tab("https://pa/", true);
        Tab pb = w.tab("https://pb/", true);
        Tab pc = w.tab("https://pc/", true);
        w.restored(pa, pb, pc).start();
        w.shell.onHoldMenu(pc.getId(), HoldMenu.Action.ADD_TO_GROUP, "g");
        assertEquals(List.of("https://pa/", "https://pc/", "https://pb/"), w.urls());
        assertEquals(List.of("g", "g", ""), groupsOf(w.shell));
        assertEquals("Work", w.shell.snapshot().get(1).groupTitle);
    }

    // Pinned tabs synced from another device: the window's pinned tabs become them, in their
    // order. One no device has any more closes, a new one comes asleep at its link, and names and
    // groups follow; the today tabs and the page a kept tab shows stay.
    @Test
    public void syncedPinnedTabsReplaceTheWindowsOwn() {
        useFakes();
        mFakeStore.of("a").add(saved("https://pa/", true));
        mFakeStore.of("a").add(saved("https://pb/", true));
        mFakeStore.of("a").add(saved("https://gone/", true));
        mFakeStore.of("a").add(saved("https://t/", false));
        Window w = new Window("Default");
        Tab pa = w.tab("https://pa/", true);
        Tab pb = w.tab("https://pb/", true);
        Tab gone = w.tab("https://gone/", true);
        Tab t = w.tab("https://t/", false);
        w.restored(pa, pb, gone, t).start();
        w.shell.saveNow();
        String todayId = syncIdOf("a", "https://t/");
        // What tab sync wrote: pb, a new pc, then pa named and in a group; the today tab as it is.
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        synced.clear();
        synced.add(saved("https://pb/", true));
        SpaceStore.SavedTab pc = saved("https://pc/", true);
        pc.pinnedUrl = "https://pc/";
        synced.add(pc);
        SpaceStore.SavedTab named = saved("https://pa/", true);
        named.name = "Mail";
        named.groupId = "g";
        named.groupTitle = "Work";
        synced.add(named);
        synced.add(looseSaved("https://t/", todayId));
        w.shell.showSyncedTabs();
        assertEquals(
                List.of("https://pb/", "https://pc/", "https://pa/", "https://t/"), w.urls());
        List<TabInfo> tabs = w.shell.snapshot();
        assertTrue(tabs.get(1).pinned);
        assertTrue(tabs.get(1).asleep);
        assertEquals("Mail", tabs.get(2).custom.name);
        assertEquals(List.of("", "", "g", ""), groupsOf(w.shell));
        assertEquals("Work", tabs.get(2).groupTitle);
        assertEquals(
                List.of("https://pb/", "https://pc/", "https://pa/", "https://t/"),
                mFakeStore.urls("a"));
    }

    // A tab pinned on another device moves among the pinned tabs, the same tab on the page it
    // shows; it isn't closed and opened again. The same as it is unpinned.
    @Test
    public void aTabPinnedOnAnotherDeviceMovesAsItIs() {
        useFakes();
        Window w = new Window("Default");
        Tab p = w.tab("https://p/", true);
        Tab t = w.tab("https://t/", false);
        w.restored(p, w.tab("https://shown/", false), t).start();
        w.shell.extra(p).syncId = "p1";
        w.shell.extra(t).syncId = "t1";
        w.shell.saveNow();
        String shownId = syncIdOf("a", "https://shown/");
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        synced.clear();
        SpaceStore.SavedTab pinned = saved("https://t/", true);
        pinned.syncId = "t1";
        synced.add(pinned);
        synced.add(looseSaved("https://p/", "p1"));
        synced.add(looseSaved("https://shown/", shownId));
        w.shell.showSyncedTabs();
        assertEquals(List.of("https://t/", "https://p/", "https://shown/"), w.urls());
        assertSame(t, w.tabs.get(0));
        assertTrue(t.getIsPinned());
        assertSame(p, w.tabs.get(1));
        assertFalse(p.getIsPinned());
        verify(w.remover, never()).forceCloseTabs(any());
    }

    // A synced tab that went to a blank page is still that tab: it stays saved. Closed on another
    // device, it stays here as a tab of its own.
    @Test
    public void aSyncedTabOnABlankPageStaysTheSameTab() {
        useFakes();
        Window w = new Window("Default");
        Tab t = w.tab("chrome-native://newtab/", false);
        w.restored(w.tab("https://shown/", false), t).start();
        w.shell.extra(t).syncId = "t1";
        w.shell.saveNow();
        assertEquals("t1", syncIdOf("a", "chrome-native://newtab/"));
        w.shell.showSyncedTabs();
        assertSame(t, w.tabs.get(1));
        assertEquals("t1", w.shell.extra(t).syncId);
        mFakeStore.of("a").removeIf(tab -> tab.syncId.equals("t1"));
        w.shell.showSyncedTabs();
        assertTrue(w.tabs.contains(t));
        assertEquals("", w.shell.extra(t).syncId);
    }

    // A tab closed on another device while the app was gone closes as Chromium restores it: it
    // doesn't come back as a new tab, here and then on every device. One the window never saved
    // stays.
    @Test
    public void aTabClosedElsewhereWhileTheAppWasGoneDoesntComeBack() {
        useFakes();
        Window w = new Window("Default");
        Tab kept = w.tab("https://kept/", false);
        Tab closed = w.tab("https://closed/", false);
        Tab fresh = w.tab("https://fresh/", false);
        mFakeStore.of("a").add(looseSaved("https://kept/", "k1"));
        mFakeStore.windowTabs.put("a", Map.of(kept.getId(), "k1", closed.getId(), "c1"));
        w.restored(kept, closed, fresh).start();
        assertFalse(w.tabs.contains(closed));
        assertTrue(w.tabs.contains(kept));
        assertTrue(w.tabs.contains(fresh));
        assertFalse(mFakeStore.urls("a").contains("https://closed/"));
    }

    // The app's icon can open an older window of the profile: another has saved the space since,
    // and the tabs it had are none of the space's now. It opens the saved ones, rather than add
    // its own, which are another space's or closed since, to them.
    @Test
    public void anOlderWindowOpensTheSpacesTabsNotItsOwn() {
        useFakes();
        Window w = new Window("Default");
        Tab same = w.tab("https://a1/", false);
        Tab others = w.tab("https://others/", false);
        mFakeStore.of("a").add(looseSaved("https://a1/", "a1"));
        mFakeStore.of("a").add(looseSaved("https://a2/", "a2"));
        mFakeStore.windowTabs.put("a", Map.of(7, "a1", 8, "a2"));
        w.restored(same, others).start();
        assertEquals(List.of("https://a1/", "https://a2/"), w.urls());
        assertEquals(List.of("https://a1/", "https://a2/"), mFakeStore.urls("a"));
    }

    // The tabs a window opens from the space's saved ones are on the disk at once, by Chromium's
    // new ids: after a crash they aren't an older window's, and one opened since stays.
    @Test
    public void tabsOpenedFromTheSavedOnesAreKnownAfterACrash() {
        useFakes();
        mFakeStore.of("a").add(looseSaved("https://a1/", "a1"));
        mFakeStore.of("c").add(looseSaved("https://c1/", "c1"));
        mFakeStore.windowTabs.put("a", Map.of(7, "a1"));
        mFakeStore.windowTabs.put("c", Map.of(8, "c1"));
        Window w = new Window("Default");
        w.restored(w.tab("chrome-native://newtab/", false)).start();
        assertEquals(List.of("https://a1/"), w.urls());
        assertEquals(Map.of(w.tabs.get(0).getId(), "a1"), mOnDisk.get("a"));
        w.shell.switchTo("c");
        assertEquals(List.of("https://c1/"), w.urls());
        Tab c1 = w.tabs.get(0);
        assertEquals(Map.of(c1.getId(), "c1"), mOnDisk.get("c"));

        // Crashed, with a tab opened since the last save.
        mFakeStore.windowTabs.clear();
        mFakeStore.windowTabs.putAll(mOnDisk);
        w.shell.destroy();
        w.shell = null;
        doReturn(TabLaunchType.FROM_RESTORE).when(c1).getLaunchType();
        Window after = new Window("Default");
        after.restored(c1, after.tab("https://since/", false)).start();
        assertEquals("c", after.shell.currentSpaceId());
        assertEquals(List.of("https://c1/", "https://since/"), after.urls());
    }

    // The same when that was the space's last tab: a new tab opens in its place.
    @Test
    public void theLastTabClosedElsewhereWhileTheAppWasGoneLeavesANewTab() {
        useFakes();
        Window w = new Window("Default");
        Tab closed = w.tab("https://closed/", false);
        mFakeStore.windowTabs.put("a", Map.of(closed.getId(), "c1"));
        w.restored(closed).start();
        assertEquals(List.of("chrome-native://newtab/"), w.urls());
        assertTrue(mFakeStore.of("a").isEmpty());
    }

    // A restored tab is its record by Chromium's tab id, though it went to another page after the
    // last save.
    @Test
    public void aRestoredTabIsItsRecordWhateverPageItShows() {
        useFakes();
        Window w = new Window("Default");
        Tab t = w.tab("https://next/", false);
        mFakeStore.of("a").add(looseSaved("https://t/", "t1"));
        mFakeStore.windowTabs.put("a", Map.of(t.getId(), "t1"));
        w.restored(t).start();
        assertEquals(List.of("https://next/"), w.urls());
        assertEquals("t1", w.shell.extra(t).syncId);
        assertEquals("t1", syncIdOf("a", "https://next/"));
    }

    private static SpaceStore.SavedTab grouped(String url, Token group, String title) {
        return grouped(url, group, title, "");
    }

    private static SpaceStore.SavedTab grouped(
            String url, Token group, String title, String syncId) {
        SpaceStore.SavedTab tab = saved(url, false);
        tab.groupId = group.toString();
        tab.groupTitle = title;
        tab.groupColor = 3;
        tab.syncId = syncId;
        return tab;
    }

    private String syncIdOf(String spaceId, String url) {
        for (SpaceStore.SavedTab tab : mFakeStore.of(spaceId)) {
            if (tab.url.equals(url)) return tab.syncId;
        }
        return "";
    }

    // Saving gives each tab a sync id of its own, pinned or not, in a group or not, which it keeps.
    @Test
    public void savingGivesTabsSyncIdsTheyKeep() {
        useFakes();
        Window w = new Window("Default");
        Tab p = w.tab("https://p/", true);
        Tab loose = w.tab("https://loose/", false);
        Tab a = w.tab("https://a/", false);
        Tab b = w.tab("https://b/", false);
        w.groupOf.put(a, new Token(1, 1));
        w.groupOf.put(b, new Token(1, 1));
        w.restored(p, loose, a, b).start();
        w.shell.saveNow();
        String aId = syncIdOf("a", "https://a/");
        String bId = syncIdOf("a", "https://b/");
        assertEquals(36, aId.length());
        assertEquals(36, bId.length());
        assertNotEquals(aId, bId);
        String pinnedId = syncIdOf("a", "https://p/");
        assertEquals(36, pinnedId.length());
        String looseId = syncIdOf("a", "https://loose/");
        assertEquals(36, looseId.length());
        assertNotEquals(aId, looseId);
        w.shell.saveNow();
        assertEquals(aId, syncIdOf("a", "https://a/"));
        assertEquals(looseId, syncIdOf("a", "https://loose/"));
        assertEquals(pinnedId, syncIdOf("a", "https://p/"));
    }

    // A today tab here that lost its sync id (or never went up) is the synced tab on its address,
    // and takes that tab's id: it isn't doubled by a new tab, nor closed.
    @Test
    public void aTodayTabWithoutItsIdIsTheSyncedTabOnItsAddress() {
        useFakes();
        Window w = new Window("Default");
        Tab t = w.tab("https://t/", false);
        w.restored(w.tab("https://shown/", false), t).start();
        w.shell.saveNow();
        String shownId = syncIdOf("a", "https://shown/");
        w.shell.extra(t).syncId = "";
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        synced.clear();
        synced.add(looseSaved("https://shown/", shownId));
        synced.add(looseSaved("https://t/", "r1"));
        w.shell.showSyncedTabs();
        assertEquals(Arrays.asList("https://shown/", "https://t/"), w.urls());
        assertSame(t, w.tabs.get(1));
        assertEquals("r1", w.shell.extra(t).syncId);
    }

    // A pinned tab takes the id of its record, which it keeps as it is unpinned.
    @Test
    public void aSyncedPinnedTabTakesItsRecordsId() {
        useFakes();
        Window w = new Window("Default");
        Tab p = w.tab("https://p/", true);
        w.restored(p, w.tab("https://shown/", false)).start();
        w.shell.saveNow();
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        for (SpaceStore.SavedTab tab : synced) {
            if (tab.pinned) tab.syncId = "pin-1";
        }
        w.shell.showSyncedTabs();
        assertEquals("pin-1", w.shell.extra(p).syncId);
        w.pinned.remove(p);
        for (TabModelObserver o : new ArrayList<>(w.observers)) o.didChangePinState(p);
        w.shell.saveNow();
        assertEquals("pin-1", syncIdOf("a", "https://p/"));
    }

    // A pinned tab whose link was edited on another device stays the same tab, by its id, and
    // takes the new link; it isn't closed and opened again.
    @Test
    public void aPinnedTabWhoseLinkWasEditedElsewhereStaysTheSameTab() {
        useFakes();
        Window w = new Window("Default");
        Tab p = w.tab("https://p/", true);
        w.restored(p, w.tab("https://shown/", false)).start();
        w.shell.extra(p).syncId = "pin-1";
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        synced.clear();
        SpaceStore.SavedTab edited = saved("https://q/", true);
        edited.pinnedUrl = "https://q/";
        edited.syncId = "pin-1";
        synced.add(edited);
        synced.add(saved("https://shown/", false));
        w.shell.showSyncedTabs();
        assertSame(p, w.tabs.get(0));
        assertEquals("https://q/", w.shell.extra(p).custom.pinnedUrl);
        assertEquals("pin-1", w.shell.extra(p).syncId);
    }

    private static SpaceStore.SavedTab looseSaved(String url, String syncId) {
        SpaceStore.SavedTab tab = saved(url, false);
        tab.syncId = syncId;
        return tab;
    }

    // Today tab sync: the window's today tabs become the synced ones in their order, each in its
    // group (a tab leaves one it isn't in any more), a new one asleep; one gone from the records
    // closes; pinned tabs stay.
    @Test
    public void syncedTodayTabsReplaceTheWindowsTodayTabsInTheirOrder() {
        useFakes();
        Window w = new Window("Default");
        Token g1 = new Token(1, 1);
        Token g2 = new Token(2, 2);
        Token g3 = new Token(3, 3);
        Tab p = w.tab("https://p/", true);
        Tab loose = w.tab("https://loose/", false);
        Tab a = w.tab("https://a/", false);
        Tab gone = w.tab("https://gone/", false);
        Tab x = w.tab("https://x/", false);
        Tab loose2 = w.tab("https://loose2/", false);
        w.groupOf.put(a, g1);
        w.groupOf.put(gone, g1);
        w.groupOf.put(x, g2);
        w.restored(p, loose, a, gone, x, loose2).start();
        w.shell.saveNow();
        String aId = syncIdOf("a", "https://a/");
        String xId = syncIdOf("a", "https://x/");
        String looseId = syncIdOf("a", "https://loose/");
        String loose2Id = syncIdOf("a", "https://loose2/");
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        synced.clear();
        synced.add(saved("https://p/", true));
        // x left its group on another device, and went first.
        synced.add(looseSaved("https://x/", xId));
        // Tab a followed a link on another device: it is still tab a here, showing its own page.
        synced.add(grouped("https://a/next", g1, "Holiday", aId));
        synced.add(grouped("https://new/", g1, "Holiday", "n1"));
        synced.add(looseSaved("https://loose/", looseId));
        // G3 is new here: sync's records have it collapsed (pinned_records.cc).
        SpaceStore.SavedTab c = grouped("https://c/", g3, "Shop", "c1");
        c.groupCollapsed = true;
        synced.add(c);
        SpaceStore.SavedTab inG3 = grouped("https://loose2/", g3, "Shop", loose2Id);
        inG3.groupCollapsed = true;
        synced.add(inG3);
        w.shell.showSyncedTabs();
        assertEquals(
                List.of(
                        "https://p/",
                        "https://x/",
                        "https://a/",
                        "https://new/",
                        "https://loose/",
                        "https://c/",
                        "https://loose2/"),
                w.urls());
        assertEquals(
                List.of("", "", g1.toString(), g1.toString(), "", g3.toString(), g3.toString()),
                groupsOf(w.shell));
        verify(w.ungrouper).ungroupTabs(eq(List.of(x)), eq(true), eq(false));
        assertEquals(aId, w.shell.snapshot().get(2).syncId);
        assertEquals("n1", w.shell.snapshot().get(3).syncId);
        assertEquals("c1", w.shell.snapshot().get(5).syncId);
        assertEquals("Holiday", w.groupTitles.get(g1));
        assertEquals("Shop", w.groupTitles.get(g3));
        assertTrue(w.shell.snapshot().get(3).asleep);
        assertTrue(w.tabs.contains(a));  // the same tab, still open here
        assertFalse(w.tabs.contains(gone));
        // The group new here comes collapsed; one that was here keeps its own state.
        verify(w.model).setTabGroupCollapsed(g3, true);
        verify(w.model).setTabGroupCollapsed(g1, false);
    }

    // A group collapsed here stays collapsed when a synced tab joins it, though Chromium expands
    // a group as a tab joins it.
    @Test
    public void aCollapsedGroupStaysCollapsedWhenASyncedTabJoinsIt() {
        useFakes();
        Window w = new Window("Default");
        Token g1 = new Token(1, 1);
        Tab p = w.tab("https://p/", true);
        Tab a = w.tab("https://a/", false);
        w.groupOf.put(a, g1);
        doReturn(true).when(w.model).getTabGroupCollapsed(g1);
        w.restored(p, a).start();
        w.shell.saveNow();
        String aId = syncIdOf("a", "https://a/");
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        synced.clear();
        synced.add(saved("https://p/", true));
        synced.add(grouped("https://a/", g1, "Holiday", aId));
        synced.add(grouped("https://new/", g1, "Holiday", "n1"));
        w.shell.showSyncedTabs();
        assertEquals(List.of("https://p/", "https://a/", "https://new/"), w.urls());
        verify(w.model).setTabGroupCollapsed(g1, true);
        verify(w.model, never()).setTabGroupCollapsed(g1, false);
    }

    // When the sync closes the shown tab, Chromium shows its right neighbour; a new group that
    // holds it comes expanded, so the tab shown isn't hidden, though the records (with the
    // pinned tab first, for want of the closed one) have the group collapsed.
    @Test
    public void aNewGroupHoldingTheTabShownAfterTheSyncsClosesComesExpanded() {
        useFakes();
        Window w = new Window("Default");
        Token g = new Token(4, 4);
        Tab p = w.tab("https://p/", true);
        Tab x = w.tab("https://x/", false);
        w.restored(p, x).start();
        w.select(1);
        w.shell.saveNow();
        // Chromium's next tab after a close: the one to the right, here the tab the sync added.
        doAnswer(
                        i -> {
                            TabClosureParams params = i.getArgument(0);
                            int at = w.tabs.indexOf(params.tabs.get(0));
                            w.close(params.tabs);
                            w.index = Math.min(at, w.tabs.size() - 1);
                            return null;
                        })
                .when(w.remover)
                .forceCloseTabs(any());
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        synced.clear();
        synced.add(saved("https://p/", true));
        SpaceStore.SavedTab m = grouped("https://m/", g, "Trip", "m1");
        m.groupCollapsed = true;
        synced.add(m);
        w.shell.showSyncedTabs();
        assertEquals(List.of("https://p/", "https://m/"), w.urls());
        assertEquals(1, w.index);
        verify(w.model).setTabGroupCollapsed(g, false);
        verify(w.model, never()).setTabGroupCollapsed(g, true);
    }

    // A tab keeps the later of its own last use and its record's (another device's), so
    // auto-archive here doesn't take a tab used there.
    @Test
    public void aSyncedTabKeepsTheLaterOfItsOwnLastUseAndTheRecords() {
        useFakes();
        Window w = new Window("Default");
        Tab here = w.tab("https://here/", false);
        Tab there = w.tab("https://there/", false);
        doReturn(9_000_000L).when(here).getTimestampMillis();
        doReturn(1_000_000L).when(there).getTimestampMillis();
        w.restored(here, there).start();
        w.shell.saveNow();
        List<SpaceStore.SavedTab> synced = mFakeStore.of("a");
        String hereId = syncIdOf("a", "https://here/");
        String thereId = syncIdOf("a", "https://there/");
        synced.clear();
        SpaceStore.SavedTab hereRecord = looseSaved("https://here/", hereId);
        hereRecord.lastUsedMs = 3_600_000L;
        SpaceStore.SavedTab thereRecord = looseSaved("https://there/", thereId);
        thereRecord.lastUsedMs = 7_200_000L;
        synced.add(hereRecord);
        synced.add(thereRecord);
        w.shell.showSyncedTabs();
        assertEquals(9_000_000L, w.shell.snapshot().get(0).lastUsedMs);
        assertEquals(7_200_000L, w.shell.snapshot().get(1).lastUsedMs);
    }

    // Send to device: a page another device sent opens asleep at the end of its space, with a new
    // sync id; its notice's Show brings it up. The last window to go lets go of sent pages.
    @Test
    public void aSentPageOpensAtTheEndOfItsSpace() {
        useFakes();
        Sync.setSentTabsShell(null); // another test's window may have left it set
        Window w = new Window("Default");
        w.restored(w.tab("https://here/", false)).start();
        verify(mSync).connectSentTabs(true);
        LbPhoneShell.SENT_TABS_SHELL.openSentTab("Mac", "https://sent/", "Sent", "a", "");
        assertEquals(2, w.tabs.size());
        Tab sent = w.tabs.get(1);
        assertEquals("https://sent/", sent.getUrl().getSpec());
        assertEquals("https://here/", w.shown().getUrl().getSpec());
        String id = w.shell.extra(sent).syncId;
        assertFalse(id.isEmpty());
        w.shell.showTabWithSyncId(id);
        assertEquals(sent, w.shown());
        // Not a web page: nothing opens.
        LbPhoneShell.SENT_TABS_SHELL.openSentTab("Mac", "chrome://history/", "", "a", "");
        assertEquals(2, w.tabs.size());
        w.shell.destroy();
        verify(mSync).connectSentTabs(false);
    }

    // A page from a space no window shows goes into that space's saved tabs; one from a space
    // this device doesn't have opens in the shown space.
    @Test
    public void aSentPageGoesToItsSpaceOrTheShownOne() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://here/", false)).start();
        w.shell.openSentTab("Mac", "https://saved/", "Saved", "c", "");
        assertEquals(1, w.tabs.size());
        List<SpaceStore.SavedTab> c = mFakeStore.of("c");
        assertEquals("https://saved/", c.get(c.size() - 1).url);
        assertFalse(c.get(c.size() - 1).syncId.isEmpty());
        w.shell.openSentTab("", "https://elsewhere/", "Elsewhere", "gone", "");
        assertEquals("https://elsewhere/", w.tabs.get(1).getUrl().getSpec());
        // The saved one's Show switches to its space and brings it up.
        w.shell.showTabWithSyncId(c.get(c.size() - 1).syncId);
        assertEquals("c", w.shell.currentSpaceId());
        assertEquals("https://saved/", w.shown().getUrl().getSpec());
    }

    // A tab this device already mirrors, showing the sent page, isn't opened again: the notice
    // brings it up.
    @Test
    public void aSentPageThisDeviceMirrorsOnlyShowsItsNotice() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://here/", false), w.tab("https://there/", false)).start();
        w.shell.saveNow();
        String there = syncIdOf("a", "https://there/");
        assertFalse(there.isEmpty());
        assertEquals("https://there/", LbPhoneShell.mirrorUrl(there));
        w.shell.openSentTab("Mac", "https://there/", "There", "a", there);
        assertEquals(2, w.tabs.size());
        w.shell.showTabWithSyncId(there);
        assertEquals("https://there/", w.shown().getUrl().getSpec());
        assertNull(LbPhoneShell.mirrorUrl("nobody"));
    }

    // A page sent before the sender's own tab synced here opens in a tab of its own; once sync
    // gives that tab the sender's tab's id (it took over that record on the same page), the
    // notice's Show brings it up all the same. A sender's tab showing another page isn't shown.
    @Test
    public void aSentPagesNoticeFollowsItsTabIntoTheSendersRecord() {
        useFakes();
        NoticeActivity activity =
                Robolectric.buildActivity(NoticeActivity.class, intent("Default", null))
                        .setup()
                        .get();
        Window w = new Window(activity);
        w.restored(w.tab("https://here/", false)).start();
        w.shell.openSentTab("Mac", "https://sent/", "Sent", "a", "sender");
        assertEquals(2, w.tabs.size());
        Tab sent = w.tabs.get(1);
        w.shell.extra(sent).syncId = "sender";
        ArgumentCaptor<Snackbar> notice = ArgumentCaptor.forClass(Snackbar.class);
        verify(activity.mManager).showSnackbar(notice.capture());
        assertEquals("https://here/", w.shown().getUrl().getSpec());
        ((Runnable) notice.getValue().getActionData()).run();
        assertEquals(sent, w.shown());

        w.shell.openSentTab("Mac", "https://other/", "Other", "a", "elsewhere");
        Tab other = w.tabs.get(2);
        Tab moved = w.tab("https://moved/", false);
        w.add(moved);
        w.shell.extra(other).syncId = "gone";
        w.shell.extra(moved).syncId = "elsewhere";
        verify(activity.mManager, org.mockito.Mockito.atLeast(2)).showSnackbar(notice.capture());
        ((Runnable) notice.getValue().getActionData()).run();
        assertEquals(sent, w.shown());
    }

    // Open tabs sync leaves the page each device's tab shows alone: when the mirror here shows
    // another page than the one sent, the sent page opens in a tab of its own, and its notice
    // brings that one up.
    @Test
    public void aSentPageWhoseMirrorShowsAnotherPageOpensItsOwnTab() {
        useFakes();
        Window w = new Window("Default");
        w.restored(w.tab("https://here/", false), w.tab("https://first/", false)).start();
        w.shell.saveNow();
        String mirror = syncIdOf("a", "https://first/");
        w.shell.openSentTab("Pixel", "https://later/", "Later", "a", mirror);
        assertEquals(3, w.tabs.size());
        Tab sent = w.tabs.get(2);
        assertEquals("https://later/", sent.getUrl().getSpec());
        w.shell.saveNow();
        String own = syncIdOf("a", "https://later/");
        assertFalse(own.isEmpty());
        assertNotEquals(mirror, own);
        w.shell.showTabWithSyncId(own);
        assertEquals("https://later/", w.shown().getUrl().getSpec());
    }

    // Send to device, for a web page with another device in the group, sends the shown tab's
    // page with its space and sync id.
    @Test
    public void sendToDeviceSendsTheTabsPage() {
        useFakes();
        LbPhoneShell.setPageFactsForTesting(new FakeFacts());
        Window w = new Window("Default");
        Tab page = w.tab("https://page/", false);
        doReturn("Page").when(page).getTitle();
        w.restored(page).start();
        w.shell.saveNow();
        assertFalse(w.shell.panelState().canSend);
        doReturn(new String[] {"pixel", "Pixel"}).when(mSync).sendTargets();
        // The page panel and the hold menu (home's, the tablet sidebar's rows') offer it, and ask
        // which device.
        assertTrue(w.shell.panelState().canSend);
        assertTrue(
                PagePanel.tabItems(w.shell.panelState())
                        .contains(PagePanel.Action.SEND_TO_DEVICE));
        w.shell.onPanelAction(PagePanel.Action.SEND_TO_DEVICE);
        verify(mDialogs).showDialog(any(), anyInt());
        w.shell.onHoldMenu(page.getId(), HoldMenu.Action.SEND_TO_DEVICE, "");
        verify(mDialogs, times(2)).showDialog(any(), anyInt());
        w.shell.sendTo(page.getId(), "pixel");
        verify(mSync)
                .sendTab("pixel", "https://page/", "Page", "a", syncIdOf("a", "https://page/"));
        // A browser page isn't offered.
        assertTrue(LbPhoneShell.canSendPage("https://page/"));
        assertFalse(LbPhoneShell.canSendPage("chrome://history/"));
    }

    // A today group keeps its id when its tabs are made again (a restart, a space shown again), so
    // sync knows it; one whose id another window has takes a new one.
    @Test
    public void aRestoredTodayGroupKeepsItsId() {
        useFakes();
        Token g1 = new Token(7, 7);
        mFakeStore.of("c").add(grouped("https://a/", g1, "Trip"));
        mFakeStore.of("c").add(grouped("https://b/", g1, "Trip"));
        Window w = new Window("Default");
        w.restored(w.tab("https://t/", false)).start();
        w.shell.switchTo("c");
        verify(w.model).createTabGroupForTabGroupSync(any(), eq(g1));
        assertEquals("Trip", w.groupTitles.get(g1));
    }

    // Pin Group pins a today group's tabs in order as one pinned group, with its name and
    // collapsed state; Chromium telling of each pin (which takes a tab out of its group) doesn't
    // undo it.
    @Test
    public void pinGroupPinsATodayGroupWhole() {
        useFakes();
        Window w = new Window("Default");
        Tab loose = w.tab("https://t/", false);
        Tab g1 = w.tab("https://g1/", false);
        Tab g2 = w.tab("https://g2/", false);
        org.chromium.base.Token group = new org.chromium.base.Token(1, 2);
        doReturn(group).when(g1).getTabGroupId();
        doReturn(group).when(g2).getTabGroupId();
        doReturn("Work").when(w.model).getTabGroupTitle(group);
        doReturn(true).when(w.model).getTabGroupCollapsed(group);
        w.restored(loose, g1, g2).start();
        doAnswer(
                        i -> {
                            Tab tab = w.byId(i.getArgument(0));
                            w.pinned.add(tab);
                            doReturn(null).when(tab).getTabGroupId();
                            w.tabs.remove(tab);
                            int at = 0;
                            while (at < w.tabs.size() && w.pinned.contains(w.tabs.get(at))) at++;
                            w.tabs.add(at, tab);
                            for (TabModelObserver o : new ArrayList<>(w.observers)) {
                                o.didChangePinState(tab);
                            }
                            return null;
                        })
                .when(w.model)
                .pinTab(anyInt(), anyBoolean());
        TabInfo first = w.shell.snapshot().get(1);
        assertEquals(group.toString(), first.groupId);
        w.shell.onGroupMenu(first, GroupMenu.Action.PIN, "");
        assertEquals(List.of("https://g1/", "https://g2/", "https://t/"), w.urls());
        List<TabInfo> tabs = w.shell.snapshot();
        assertTrue(tabs.get(0).pinned && tabs.get(1).pinned);
        assertFalse(tabs.get(0).groupId.isEmpty());
        assertEquals(tabs.get(0).groupId, tabs.get(1).groupId);
        assertEquals("Work", tabs.get(1).groupTitle);
        assertTrue(tabs.get(1).groupCollapsed);
        assertEquals("", tabs.get(2).groupId);
    }

    // A tablet's group menu (Chromium's) gets Pin Group, which pins the group as home's does;
    // incognito, a phone and a window without the shell keep Chromium's menu.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "sw800dp")
    public void aTabletsGroupMenuHasPinGroup() {
        useFakes();
        Activity other = Robolectric.buildActivity(Activity.class).setup().get();
        assertNull(LbPhoneShell.pinGroupLabel(other, false));
        Window w = new Window("Default");
        Tab g1 = w.tab("https://g1/", false);
        org.chromium.base.Token group = new org.chromium.base.Token(7, 8);
        doReturn(group).when(g1).getTabGroupId();
        w.restored(w.tab("https://t/", false), g1).start();
        assertEquals(
                w.activity.getString(R.string.lb_pin_group),
                LbPhoneShell.pinGroupLabel(w.activity, false));
        assertNull(LbPhoneShell.pinGroupLabel(w.activity, true));
        // Another item stays Chromium's.
        assertFalse(LbPhoneShell.onGroupMenuItem(w.activity, R.id.lb_menu_pin, group));
        assertTrue(
                LbPhoneShell.onGroupMenuItem(w.activity, LbPhoneShell.pinGroupMenuId(), group));
        verify(w.model).pinTab(g1.getId(), false);
    }

    // Where the shell runs, Chromium's group strip stays hidden (home shows the groups) and its
    // background-tab toast gives way to the shell's notice; elsewhere both stay Chromium's.
    @Test
    public void theShellsWindowHasNoGroupStripOrToast() {
        Activity other = Robolectric.buildActivity(Activity.class).setup().get();
        TabModelSelector otherSelector = mock(TabModelSelector.class);
        assertFalse(LbPhoneShell.hidesGroupStrip(mSelector));
        assertFalse(LbPhoneShell.announcesBackgroundTabs(mActivity));
        LbPhoneShell shell =
                LbPhoneShell.create(mActivity, mSelector, mSheets, mDialogs, null, () -> null);
        assertTrue(LbPhoneShell.hidesGroupStrip(mSelector));
        assertTrue(LbPhoneShell.announcesBackgroundTabs(mActivity));
        assertFalse(LbPhoneShell.hidesGroupStrip(otherSelector));
        assertFalse(LbPhoneShell.announcesBackgroundTabs(other));
        shell.destroy();
        assertFalse(LbPhoneShell.hidesGroupStrip(mSelector));
    }

    @Test
    public void aPhonesGroupMenuStaysChromiums() {
        useFakes();
        Window w = new Window("Default").start();
        assertNull(LbPhoneShell.pinGroupLabel(w.activity, false));
    }

    // Unpin Group makes a pinned group a today group again, its tabs in order, with its name;
    // collapsed, unless it holds the shown tab. Rename Group names it.
    @Test
    public void unpinGroupMakesATodayGroupAgain() {
        useFakes();
        for (String url : new String[] {"https://pa/", "https://pb/"}) {
            SpaceStore.SavedTab tab = saved(url, true);
            tab.groupId = "g";
            tab.groupCollapsed = true;
            mFakeStore.of("a").add(tab);
        }
        mFakeStore.of("a").add(saved("https://t/", false));
        Window w = new Window("Default");
        Tab pa = w.tab("https://pa/", true);
        Tab pb = w.tab("https://pb/", true);
        Tab loose = w.tab("https://t/", false);
        w.restored(pa, pb, loose).start();
        w.select(2);
        w.shell.onGroupMenu(w.shell.snapshot().get(0), GroupMenu.Action.RENAME, " Read ");
        assertEquals("Read", w.shell.snapshot().get(1).groupTitle);
        org.chromium.base.Token made = new org.chromium.base.Token(3, 4);
        doAnswer(
                        i -> {
                            doReturn(made).when((Tab) i.getArgument(0)).getTabGroupId();
                            return null;
                        })
                .when(w.model)
                .createSingleTabGroup(any(Tab.class));
        w.shell.onGroupMenu(w.shell.snapshot().get(0), GroupMenu.Action.UNPIN, "");
        org.mockito.InOrder order = org.mockito.Mockito.inOrder(w.model);
        order.verify(w.model).unpinTab(pb.getId());
        order.verify(w.model).unpinTab(pa.getId());
        verify(w.model).createSingleTabGroup(pa);
        verify(w.model)
                .mergeListOfTabsToGroup(
                        eq(List.of(pb)),
                        eq(pa),
                        eq(org.chromium.chrome.browser.tabmodel.TabGroupMergeNotificationType
                                .DONT_NOTIFY));
        verify(w.model).setTabGroupTitle(made, "Read");
        verify(w.model).setTabGroupCollapsed(made, true);

        // Holding the shown tab, it comes back expanded.
        Window v = new Window("Profile 1");
        Tab shown = v.tab("https://pw/", true);
        v.restored(shown).start();
        v.shell.onHoldMenu(shown.getId(), HoldMenu.Action.ADD_TO_NEW_GROUP, "");
        v.shell.toggleGroup(v.shell.snapshot().get(0));
        assertTrue(v.shell.snapshot().get(0).groupCollapsed);
        doAnswer(
                        i -> {
                            doReturn(made).when((Tab) i.getArgument(0)).getTabGroupId();
                            return null;
                        })
                .when(v.model)
                .createSingleTabGroup(any(Tab.class));
        v.shell.onGroupMenu(v.shell.snapshot().get(0), GroupMenu.Action.UNPIN, "");
        verify(v.model).setTabGroupCollapsed(made, false);
    }

    // Ungroup frees a group's tabs; a pinned group's Close Group puts its awake tabs to sleep, and
    // a today group's Delete Group closes its tabs for good, in one go.
    @Test
    public void ungroupCloseAndDeleteActOnTheWholeGroup() {
        useFakes();
        for (String url : new String[] {"https://pa/", "https://pb/"}) {
            SpaceStore.SavedTab tab = saved(url, true);
            tab.groupId = "g";
            mFakeStore.of("a").add(tab);
        }
        Window w = new Window("Default");
        Tab pa = w.tab("https://pa/", true);
        Tab pb = w.tab("https://pb/", true);
        Tab g1 = w.tab("https://g1/", false);
        Tab g2 = w.tab("https://g2/", false);
        org.chromium.base.Token group = new org.chromium.base.Token(5, 6);
        doReturn(group).when(g1).getTabGroupId();
        doReturn(group).when(g2).getTabGroupId();
        w.restored(pa, pb, g1, g2).start();
        // Asleep: pb (restored unloaded).
        doReturn(true).when(pb).isFrozen();
        // The menu was drawn once all slept: its Remove Group does nothing while one is awake.
        w.shell.onGroupMenu(w.shell.snapshot().get(0), GroupMenu.Action.REMOVE, "");
        w.shell.onGroupMenu(w.shell.snapshot().get(0), GroupMenu.Action.CLOSE, "");
        verify(w.remover, never()).closeTabs(any(TabClosureParams.class), anyBoolean());
        verify(pa).discard();
        verify(pb, never()).discard();
        ArgumentCaptor<TabClosureParams> closes = ArgumentCaptor.forClass(TabClosureParams.class);

        org.chromium.chrome.browser.tabmodel.TabUngrouper ungrouper =
                mock(org.chromium.chrome.browser.tabmodel.TabUngrouper.class);
        doReturn(ungrouper).when(w.model).getTabUngrouper();
        w.shell.onGroupMenu(w.shell.snapshot().get(2), GroupMenu.Action.UNGROUP, "");
        verify(ungrouper).ungroupTabs(List.of(g1, g2), true, false);

        w.shell.onGroupMenu(w.shell.snapshot().get(2), GroupMenu.Action.DELETE, "");
        verify(w.remover).closeTabs(closes.capture(), eq(false));
        assertEquals(List.of(g1, g2), closes.getValue().tabs);
        assertFalse(closes.getValue().allowUndo);
        assertFalse(closes.getValue().hideTabGroups);

        w.shell.onGroupMenu(w.shell.snapshot().get(0), GroupMenu.Action.UNGROUP, "");
        assertEquals("", w.shell.snapshot().get(0).groupId);
        assertEquals("", w.shell.snapshot().get(1).groupId);
    }

    // A pinned group's Close Group: its pages that may hold typed input are asked one after the
    // other, then its tabs sleep together, none shown instead of another. Remove Group, once all
    // sleep, takes them away; a Close Group from before they slept doesn't.
    @Test
    public void aPinnedGroupClosesTogetherAndIsRemovedOnceItSleeps() {
        useFakes();
        for (String url : new String[] {"https://pa/", "https://pb/"}) {
            SpaceStore.SavedTab tab = saved(url, true);
            tab.groupId = "g";
            mFakeStore.of("a").add(tab);
        }
        Window w = new Window("Default");
        Tab pa = w.tab("https://pa/", true);
        Tab pb = w.tab("https://pb/", true);
        Tab other = w.tab("https://other/", false);
        doReturn(90L).when(pb).getTimestampMillis();
        w.restored(pa, pb, other).closesAsChromium().start();
        PinnedPages.holdTypedInput(mRules);
        TabInfo first = w.shell.snapshot().get(0);
        w.shell.onGroupMenu(first, GroupMenu.Action.CLOSE, "");
        verify(pb.getWebContents(), never()).dispatchBeforeUnload(anyBoolean());
        PinnedPages.answer(pa, /* leave= */ true);
        verify(pa, never()).discard();
        w.select(1);
        PinnedPages.answer(pb, /* leave= */ true);
        verify(pa).discard();
        verify(pb).discard();
        assertSame(other, w.shown());

        w.shell.onGroupMenu(first, GroupMenu.Action.CLOSE, "");
        assertEquals(List.of("https://pa/", "https://pb/", "https://other/"), w.urls());
        w.shell.onGroupMenu(first, GroupMenu.Action.REMOVE, "");
        assertEquals(List.of("https://other/"), w.urls());
    }

    // A split pinned group (an older saved list) is made whole when the space is restored.
    @Test
    public void restoredPinnedGroupsAreMadeWhole() {
        useFakes();
        for (String[] t : new String[][] {{"https://pa/", "g"}, {"https://pb/", ""},
                {"https://pc/", "g"}}) {
            SpaceStore.SavedTab tab = saved(t[0], true);
            tab.groupId = t[1];
            mFakeStore.of("a").add(tab);
        }
        Window w = new Window("Default");
        w.restored(
                        w.tab("https://pa/", true),
                        w.tab("https://pb/", true),
                        w.tab("https://pc/", true))
                .start();
        List<String> groups = groupsOf(w.shell);
        assertEquals("g", groups.get(0));
        assertEquals("", groups.get(1));
        assertNotEquals("g", groups.get(2));
    }

    // A rename to the title the tab shows (a pinned tab's link's) names nothing.
    @Test
    public void renamingToTheShownTitleNamesNothing() {
        useFakes();
        SpaceStore.SavedTab mail = saved("https://mail/", true);
        mail.pinnedUrl = "https://mail/";
        mail.pinnedTitle = "Inbox";
        mFakeStore.of("a").add(mail);
        Window w = new Window("Default");
        Tab pinned = w.tab("https://mail/", true);
        doReturn("Settings").when(pinned).getTitle();
        w.restored(pinned).start();
        w.shell.renameTab(pinned.getId(), "Inbox");
        assertEquals("", w.shell.snapshot().get(0).custom.name);
    }

    // A tab picked in a space's saved list is found by its address after the switch, though
    // the switch put it elsewhere (a pinned tab saved after today tabs goes first).
    @Test
    public void showTabFindsTheTabByItsAddress() {
        useFakes();
        mFakeStore.of("c").add(saved("https://t/", false));
        mFakeStore.of("c").add(saved("https://p/", true));
        Window w = new Window("Default").start();
        w.shell.showTab("c", 1, "https://p/");
        assertEquals("c", w.shell.currentSpaceId());
        assertEquals("https://p/", w.shown().getUrl().getSpec());
    }

    // A tab listed before one above it went (auto-archived, or closed in another window) is still
    // the one shown when picked; one that went itself shows nothing else in its place.
    @Test
    public void showTabFindsTheTabListedBeforeOthersWent() {
        useFakes();
        mFakeStore.of("c").add(saved("https://t1/", false));
        mFakeStore.of("c").add(saved("https://t2/", false));
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        w.shell.showTab("c", 0, "https://t0/");
        assertEquals("a", w.shell.currentSpaceId());
        w.shell.showTab("c", 1, "https://t1/");
        assertEquals("c", w.shell.currentSpaceId());
        assertEquals("https://t1/", w.shown().getUrl().getSpec());
        // An open tab that went on to another page since is still that tab.
        w.shell.showTab("c", 1, "https://before/");
        assertEquals("https://t2/", w.shown().getUrl().getSpec());
    }

    // Auto-archive takes saved tabs of a space home lists: its page no longer shows them.
    @Test
    public void homeDropsTheSavedTabsAutoArchiveTook() {
        useFakes();
        mArchive.setting = ArchiveStore.WEEK;
        mFakeStore.of("c").add(saved("https://stale/", false));
        mFakeStore.of("c").add(saved("https://kept/", false));
        Window w = new Window("Default");
        w.restored(w.tab("https://a1/", false)).start();
        assertTrue(LbPhoneShell.showAllTabs(w.activity));
        AllTabsView home = w.shell.homeForTesting();
        home.scrollToSpace("c");
        AllTabsViewTest.layOut(home);
        int items = AllTabsViewTest.itemsShown(home);
        mArchive.archiveSaved =
                id -> {
                    if (!id.equals("c")) return 0;
                    mFakeStore.of("c").remove(0);
                    return 1;
                };
        w.shell.archiveUnusedTabs();
        AllTabsViewTest.layOut(home);
        assertEquals("c", AllTabsViewTest.pageShown(home));
        assertEquals(items - 1, AllTabsViewTest.itemsShown(home));
    }

    // Search lists the other spaces' tabs in the spaces' order.
    @Test
    public void searchListsTheOtherSpacesInTheirOrder() {

        useFakes();
        mFakeStore.spaces.clear();
        for (String id : new String[] {"a", "z", "b", "y"}) {
            mFakeStore.add(id, "Default");
            mFakeStore.of(id).add(saved("https://" + id + "/", false));
        }
        Window w = new Window("Default");
        w.restored(w.tab("https://a/", false)).start();
        List<String> order = new ArrayList<>();
        for (SearchTabs.Entry entry : w.shell.searchEntries()) order.add(entry.spaceId);
        assertEquals(List.of("a", "z", "b", "y"), order);
    }

    // Another profile's spaces' tabs stay out of search, as on the desktop.
    @Test
    public void searchListsOnlyTheWindowsOwnProfilesSpaces() {
        useFakes();
        for (String id : new String[] {"a", "c", "w", "x"}) {
            mFakeStore.of(id).add(saved("https://" + id + "/", false));
        }
        Window w = new Window("Default");
        w.restored(w.tab("https://a/", false)).start();
        List<String> order = new ArrayList<>();
        for (SearchTabs.Entry entry : w.shell.searchEntries()) order.add(entry.spaceId);
        assertEquals(List.of("a", "c"), order);
    }

    // A tab moved to another window takes its name along.
    @Test
    public void aTabMovedToAnotherWindowKeepsItsName() {
        useFakes();
        Window from = new Window("Default");
        Tab tab = from.tab("https://m/", false);
        from.restored(from.tab("https://a1/", false), tab).start();
        from.shell.renameTab(tab.getId(), "Mine");
        Window to = new Window("Profile 1").start();
        for (TabModelObserver o : from.observers) o.tabRemoved(tab);
        from.tabs.remove(tab);
        to.add(tab);
        TabInfo moved = to.shell.snapshot().get(to.tabs.indexOf(tab));
        assertEquals("Mine", moved.custom.name);
        verify(tab).removeObserver(any());
    }

    // A link opened behind the page shows the notice, in incognito too; its Show selects the
    // tab in its own model, and does nothing once the tab is gone.
    @Test
    public void backgroundTabsShowTheNoticeAndShowSelectsThem() {
        useFakes();
        NoticeActivity activity =
                Robolectric.buildActivity(NoticeActivity.class, intent("Default", null))
                        .setup()
                        .get();
        Window w = new Window(activity).start();
        Tab tab = w.tab("https://private/", false);
        doReturn(true).when(tab).isIncognito();
        assertEquals(1, w.incognitoObservers.size());
        w.incognitoObservers
                .get(0)
                .didAddTab(tab, TabLaunchType.FROM_LONGPRESS_BACKGROUND, 0, false);
        ArgumentCaptor<Snackbar> notice = ArgumentCaptor.forClass(Snackbar.class);
        verify(activity.mManager).showSnackbar(notice.capture());
        doReturn(3).when(w.incognito).indexOf(tab);
        ((Runnable) notice.getValue().getActionData()).run();
        verify(w.selector).selectModel(true);
        verify(w.incognito).setIndex(3, TabSelectionType.FROM_USER);
        // Closed meanwhile.
        doReturn(TabModel.INVALID_TAB_INDEX).when(w.incognito).indexOf(tab);
        ((Runnable) notice.getValue().getActionData()).run();
        verify(w.incognito).setIndex(anyInt(), anyInt());
        // A regular one too, in the regular model.
        Tab regular = w.tab("https://r/", false);
        w.add(regular);
        for (TabModelObserver o : w.observers) {
            o.didAddTab(regular, TabLaunchType.FROM_LONGPRESS_BACKGROUND, 0, false);
        }
        verify(activity.mManager, org.mockito.Mockito.atLeast(2)).showSnackbar(notice.capture());
        ((Runnable) notice.getValue().getActionData()).run();
        assertEquals(regular, w.shown());
    }
}
