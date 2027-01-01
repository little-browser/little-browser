// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Bitmap;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.Menu;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.widget.PopupMenu;

import org.chromium.base.ActivityState;
import org.chromium.base.ApiCompatibilityUtils;
import org.chromium.base.ApplicationStatus;
import org.chromium.base.Callback;
import org.chromium.base.ContextUtils;
import org.chromium.base.IntentUtils;
import org.chromium.base.ResettersForTesting;
import org.chromium.base.ThreadUtils;
import org.chromium.base.Token;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.chrome.browser.profiles.ProfileManagerUtils;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabCreationState;
import org.chromium.chrome.browser.tab.TabLaunchType;
import org.chromium.chrome.browser.tab.TabObscuringHandler;
import org.chromium.chrome.browser.tab.TabObserver;
import org.chromium.chrome.browser.tab.TabSelectionType;
import org.chromium.chrome.browser.tab_ui.TabContentManager;
import org.chromium.chrome.browser.tabmodel.TabClosingSource;
import org.chromium.chrome.browser.tabmodel.TabClosureParams;
import org.chromium.chrome.browser.tabmodel.TabGroupMergeNotificationType;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabModelObserver;
import org.chromium.chrome.browser.tabmodel.TabModelSelector;
import org.chromium.chrome.browser.tabmodel.TabModelSelectorObserver;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetContent;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetController;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetObserver;
import org.chromium.components.prefs.PrefService;
import org.chromium.components.user_prefs.UserPrefs;
import org.chromium.content_public.browser.LoadUrlParams;
import org.chromium.content_public.browser.NavigationHandle;
import org.chromium.content_public.browser.WebContents;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.url.GURL;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.search.Matching;
import app.littlebrowser.lb.search.NewTabSearch;
import app.littlebrowser.lb.search.TabSuggestions;
import app.littlebrowser.lb.spaces.ArchiveStore;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;
import app.littlebrowser.lb.sync.Sync;
import app.littlebrowser.lb.tabs.PinnedGroups;
import app.littlebrowser.lb.tabs.TabNames;
import app.littlebrowser.lb.tabs.TabPreviews;
import app.littlebrowser.lb.tabs.TabRules;
import app.littlebrowser.lb.tabs.TabRules.CloseOutcome;
import app.littlebrowser.lb.toolbar.AddressHint;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.WeakHashMap;
import java.util.function.Supplier;

/**
 * The phone shell (docs/ux.md §10, docs/android-ui.md) of one ChromeTabbedActivity: spaces over
 * Chromium's regular tab model, the space button on the bar, the all-tabs view instead of
 * Chromium's tab switcher, pinned tabs that sleep when closed, and tab names and pinned links.
 * Chromium's code reaches it through the static hooks below (android/patches/phone-shell.patch);
 * the decisions are in the plain classes beside it (SpaceTabs, AllTabsPage, HoldMenu,
 * PinnedClose) and in lb-core. Not final: the views' tests mock it (Chromium's Mockito can't mock
 * final classes).
 */
@NullMarked
public class LbPhoneShell {
    private static final String ACTIVE_SPACE_PREF = "lb.active_space";
    private static final long SAVE_DELAY_MS = 1000;
    // How long after a tab is shown, or its page loads, its preview is taken, so it has drawn.
    private static final long PREVIEW_DELAY_MS = 1500;
    private static final Map<Activity, LbPhoneShell> sShells = new WeakHashMap<>();

    /** The intent extra naming the space a profile's window opens on. */
    public static final String SPACE_EXTRA = "app.littlebrowser.lb.SPACE";

    /**
     * Opens a new browser window for a profile, on a space (docs/android-ui.md, Multi-profile):
     * Chromium's multi-window code does it (phone-shell.patch sets it).
     */
    public interface ProfileWindowOpener {
        void openWindow(Activity from, String profileDir, String spaceId);
    }

    private static @Nullable ProfileWindowOpener sWindowOpener;

    public static void setProfileWindowOpener(@Nullable ProfileWindowOpener opener) {
        sWindowOpener = opener;
    }

    /** Brings the browser window in task {@code taskId} to the front: Android does, or a fake. */
    interface WindowMover {
        void moveToFront(Activity from, int taskId);
    }

    private static final WindowMover ANDROID_MOVER =
            (from, taskId) -> ApiCompatibilityUtils.moveTaskToFront(from, taskId, 0);
    private static WindowMover sWindowMover = ANDROID_MOVER;
    // When each profile whose window is on its way was asked for (ProfileWindows.stillOpening).
    private static final Map<String, Long> sOpening = new HashMap<>();
    // The spaces whose window, on its way, starts the search for a new tab as it comes up, and
    // when that was asked for (ProfileWindows.stillOpening).
    private static final Map<String, Long> sSearchOnOpen = new HashMap<>();

    static void setWindowMoverForTesting(WindowMover mover) {
        sWindowMover = mover;
        ResettersForTesting.register(
                () -> {
                    sWindowMover = ANDROID_MOVER;
                    sOpening.clear();
                    sSearchOnOpen.clear();
                });
    }

    /** Chromium's id for a browser window (TabWindowManager's), set by profile-windows.patch. */
    public interface WindowIdLookup {
        int windowIdOf(Activity activity);
    }

    private static @Nullable WindowIdLookup sWindowIds;

    public static void setWindowIdLookup(@Nullable WindowIdLookup lookup) {
        sWindowIds = lookup;
    }

    /** Has Chromium forget windows and their tabs, set by profile-windows.patch. */
    public interface WindowCloser {
        /** Does so to {@code windowIds} from {@code from}, a window; false if it can't. */
        boolean close(Activity from, List<Integer> windowIds);
    }

    private static @Nullable WindowCloser sWindowCloser;

    public static void setWindowCloser(@Nullable WindowCloser closer) {
        sWindowCloser = closer;
    }

    /**
     * The Chromium window profile {@code dir} last had, to open it again with its tabs, or
     * ProfileWindows.NONE; never one an open window of another profile has.
     */
    public static int rememberedWindow(String dir) {
        Set<Integer> takenByOthers = new HashSet<>();
        if (sWindowIds != null) {
            for (LbPhoneShell shell : sShells.values()) {
                if (!shell.mWindowProfile.equals(dir)) {
                    takenByOthers.add(sWindowIds.windowIdOf(shell.mActivity));
                }
            }
        }
        return ProfileWindows.windowOf(
                ContextUtils.getAppSharedPreferences(), dir, takenByOthers);
    }

    /**
     * Browser window {@code window} starts, as Chromium's window {@code windowId}: one there was
     * before, whose tabs it gets ({@code hadTabs}), or a new one, which may take the id of one
     * that is gone. {@code only}: the device has no other, so it is the default profile's. {@code
     * madeAgain}: from its saved state. Returns the profile it is of (profile-windows.patch).
     */
    public static String startWindow(
            Activity window, int windowId, boolean only, boolean hadTabs, boolean madeAgain) {
        SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        Intent intent = window.getIntent();
        String last = hadTabs ? ProfileWindows.profileOf(prefs, windowId) : null;
        String dir =
                only
                        ? Profiles.DEFAULT
                        : Profiles.startingProfile(
                                intent, IntentUtils.isTrustedIntentFromSelf(intent), last);
        Profiles.setWindowProfile(window, dir);
        // Tabs of another profile, a deleted one too, never open in it.
        if (!hadTabs || (last != null && !last.equals(dir))) ProfileWindows.forgetTabs(windowId);
        ProfileWindows.starts(prefs, dir, windowId);
        // It shows the space it showed, not the one it was first opened for. One asked for from
        // here on counts.
        if (madeAgain && intent != null) IntentUtils.safeRemoveExtra(intent, SPACE_EXTRA);
        return dir;
    }

    /**
     * Whether {@code tab}, which Chromium gives back to a window made again, slept there: it sleeps
     * on, where Chromium would load it at once (asleep-tabs-stay.patch).
     */
    public static boolean sleepsOn(Tab tab) {
        return RemadeWindows.sleeps(tab.getId());
    }

    private final Activity mActivity;
    private final TabModelSelector mSelector;
    private final BottomSheetController mSheets;
    private final ModalDialogManager mDialogs;
    private final @Nullable View mSpaceButton;
    private final Supplier<@Nullable TabContentManager> mPreviews;
    private final @Nullable TabObscuringHandler mObscuring;
    // The profile this window shows (startWindow), and so the spaces it shows.
    private final String mWindowProfile;
    // The ⋯ menu's Import bookmarks…, into this window's profile.
    private final ImportBookmarks mImportBookmarks;
    private final Runnable mCaptureShown = this::captureUnlessListedBeside;
    // First run's questions for this window's profile, the search engine and then the password
    // manager, asked once the window has focus: after Chromium's first-run screens, which are an
    // activity of their own (docs/ux.md §12, On phones).
    private final ViewTreeObserver.OnWindowFocusChangeListener mFocusListener =
            hasFocus -> {
                if (!hasFocus) return;
                // The window in front is the last used profile's (Profiles.setLastUsed).
                if (profilePrefs() != null) Profiles.setLastUsed(windowProfile());
                onInFront();
                maybeAskFirstRunQuestions();
            };
    // The bar's address typed in (the search screen up): home steps aside meanwhile, and comes back
    // if the search is left (Cancel, Back); what it opens shows another tab, which takes home away
    // unless it is a new tab (Home.staysWhenShownTabChanges).
    // A search for a new tab (NewTabSearch) starts blank, and ends with the typing.
    private final ViewTreeObserver.OnGlobalFocusChangeListener mTypingListener =
            this::onFocusMoved;
    // The address has the focus. Android tells of a focus that moves on by itself (a keyboard in
    // use, not touch) as coming from no view.
    private boolean mTyping;

    private void onFocusMoved(View oldFocus, View newFocus) {
        AllTabsView home = mAllTabs;
        boolean typing = isAddress(newFocus);
        boolean wasTyping = mTyping || isAddress(oldFocus);
        mTyping = typing;
        if (typing && !isAddress(oldFocus)) {
            captureBeforeLeaving();
            // Begun before the window was made again (a theme change): what was typed is back too.
            boolean resumed = NewTabSearch.takeResumed(mActivity);
            boolean forNewTab =
                    Home.typingIsForNewTab(
                            resumed || NewTabSearch.isOn(mActivity),
                            home != null && home.isShown(),
                            home != null && home.isForNewTab());
            String space = spaceOnScreen();
            if (!space.equals(mSpaceId)) {
                // Home is swiped to another space's page: the search is for a new tab there, as
                // that page's ＋ starts it, once the address has let go of this space's.
                mActivity
                        .getWindow()
                        .getDecorView()
                        .post(
                                () -> {
                                    newFocus.clearFocus();
                                    searchForNewTab(space);
                                });
            } else if (Home.typingOpensTabFirst(forNewTab, mSelector.getCurrentTab() != null)) {
                // The incognito tabs' page with none open: no tab to search from, so a new one,
                // as its ＋ makes, and the address is typed in there.
                openNewTab(mSelector.isIncognitoSelected());
                mActivity.getWindow().getDecorView().post(this::focusAddress);
            } else if (forNewTab) {
                NewTabSearch.start(mActivity);
                if (!resumed) ((android.widget.EditText) newFocus).setText("");
            }
        } else if (!typing && wasTyping) {
            NewTabSearch.end(mActivity);
            endPanelIncognito();
        }
        updateBarButtons(typing);
        SidebarSpaces sidebar = SidebarSpaces.of(mActivity);
        if (sidebar != null) sidebar.setNewTabPending(typing && NewTabSearch.isOn(mActivity));
        if (home == null) return;
        home.setTyping(typing);
    }

    // A bottom sheet open (the spaces sheet, a Peek) over home: Back is the sheet's.
    private final BottomSheetObserver mSheetObserver =
            new BottomSheetObserver() {
                @Override
                public void onSheetOpened(int reason) {
                    if (mAllTabs != null) mAllTabs.setSheetOpen(true);
                }

                @Override
                public void onSheetClosed(int reason) {
                    if (mAllTabs != null) mAllTabs.setSheetOpen(false);
                    mSyncNotices.look(); // one may have waited for it
                }
            };
    private boolean mFirstRunAsked;
    private @Nullable SearchEngineScreen mSearchEngineScreen;
    private @Nullable AutoArchiveScreen mAutoArchiveScreen;
    private @Nullable AutoPipScreen mAutoPipScreen;
    private @Nullable BrowserLockScreen mBrowserLockScreen;
    private final SyncNotices mSyncNotices;
    private @Nullable ArchivedTabsScreen mArchivedTabs;
    private final Handler mHandler = new Handler(Looper.getMainLooper());
    // Auto-archive looks again this often while the window is open, and on each space switch.
    static final long ARCHIVE_EVERY_MS = 10 * 60 * 1000;
    private final Runnable mArchiveTick =
            () -> {
                archiveUnusedTabs();
                scheduleArchive();
            };

    /** Per tab id: what Chromium doesn't keep (name and link, pinned group, sleep state). */
    private final Map<Integer, TabExtra> mExtras = new HashMap<>();

    /**
     * What tabs taken out of a window's tab model without closing (moved to another window) kept,
     * until the window they go to adds them (tab ids are the app's, not a window's).
     */
    private static final Map<Integer, TabExtra> sMovingExtras = new HashMap<>();

    private final Set<Tab> mObservedTabs = new HashSet<>();
    private String mSpaceId = "";
    private boolean mRestored;
    // The window opened with no space free and is closing (handOverTo): it isn't the profile's.
    private boolean mHandingOver;
    private boolean mSwitching;
    // Chromium has destroyed the window's tab models, or its profile is deleted: there is nothing
    // left to save.
    private boolean mModelsGone;
    // The shell is moving pinned tabs itself (a pinned group's tabs side by side).
    private boolean mArranging;
    private @Nullable AllTabsView mAllTabs;

    // Puts the pinned tabs the user closes to sleep.
    private final PinnedSleeper mSleeper =
            new PinnedSleeper(
                    new PinnedSleeper.Window() {
                        @Override
                        public @Nullable TabInfo closing(Tab tab) {
                            return LbPhoneShell.this.closing(tab);
                        }

                        @Override
                        public void sleep(List<Tab> tabs) {
                            putToSleep(tabs);
                        }

                        @Override
                        public void closeForGood(Tab tab) {
                            LbPhoneShell.this.closeForGood(tab);
                        }
                    });

    /** What a tab keeps besides Chromium's state. */
    static final class TabExtra {
        TabNames.Custom custom = TabNames.Custom.NONE;
        String pinnedGroupId = "";
        String pinnedGroupTitle = "";
        int pinnedGroupColor;
        boolean pinnedGroupCollapsed;
        boolean asleep;
        // The id sync knows the tab by, and TabPreviews its picture: from giveTabsSyncIds, or its
        // record's; kept as the tab is pinned or unpinned.
        String syncId = "";
        // When it was last shown (auto-archive): Chromium's timestamp once it is shown; until
        // then, for a tab made from a saved one, the saved tab's, or the later one its sync
        // record has (another device's use). 0: Chromium's (lastUsedMs).
        long lastUsedMs;
    }

    /** When {@code tab} was last shown, in milliseconds since the Unix epoch. */
    private long lastUsedMs(Tab tab) {
        long known = extra(tab).lastUsedMs;
        return known != 0 ? known : tab.getTimestampMillis();
    }

    private final Runnable mSave = this::saveNow;

    /** The sync ids of the tabs saved last; null before the first save. */
    private @Nullable Set<String> mSavedIds;

    private final TabObserver mTabObserver =
            new TabObserver() {
                @Override
                public void onUrlUpdated(Tab tab) {
                    TabExtra extra = extra(tab);
                    extra.custom =
                            TabNames.settle(extra.custom, tab.getIsPinned(), tab.getUrl().getSpec());
                    scheduleSave();
                    if (tab == mSelector.getCurrentTab()) updateHome(/* shownTabChanged= */ false);
                }

                @Override
                public void onTitleUpdated(Tab tab) {
                    if (tab.getIsPinned()) {
                        TabExtra extra = extra(tab);
                        extra.custom =
                                TabNames.takePinnedTitle(
                                        extra.custom, tab.getUrl().getSpec(), tab.getTitle());
                    }
                    scheduleSave();
                }

                @Override
                public void onTimestampChanged(Tab tab, long timestampMillis) {
                    // Shown now: auto-archive counts from here.
                    extra(tab).lastUsedMs = timestampMillis;
                    scheduleSave();
                }

                @Override
                public void onPageLoadFinished(Tab tab, GURL url) {
                    // Putting a tab to sleep loads an empty page in the place of its own, which is
                    // to be loaded again: it still sleeps.
                    if (!tab.needsReload()) extra(tab).asleep = false;
                    scheduleSave();
                    if (tab == mSelector.getCurrentTab()) capturePreviewSoon();
                }
            };

    /** Brings up `tab`, added behind the page, if it is still open (the notice's Show). */
    void showAddedTab(Tab tab) {
        TabModel model = mSelector.getModel(tab.isIncognito());
        int index = model.indexOf(tab);
        if (index == TabModel.INVALID_TAB_INDEX) return;
        mSelector.selectModel(tab.isIncognito());
        model.setIndex(index, TabSelectionType.FROM_USER);
    }

    private final TabModelObserver mModelObserver =
            new TabModelObserver() {
                @Override
                public void didAddTab(
                        Tab tab,
                        @TabLaunchType int type,
                        @TabCreationState int creationState,
                        boolean markedForSelection) {
                    TabExtra moved = sMovingExtras.remove(tab.getId());
                    if (moved != null) mExtras.put(tab.getId(), moved);
                    observe(tab);
                    BackgroundTabNotice.maybeShow(mActivity, type, () -> showAddedTab(tab));
                    scheduleSave();
                }

                @Override
                public void didSelectTab(Tab tab, @TabSelectionType int type, int lastId) {
                    if (lastId != tab.getId()) mShownBefore = lastId;
                    TabExtra extra = extra(tab);
                    // Shown, it loads: it no longer sleeps, though its page hasn't loaded yet.
                    extra.asleep = false;
                    if (TabNames.loadsLinkWhenShown(extra.custom)) {
                        tab.loadUrl(new LoadUrlParams(extra.custom.pinnedUrl));
                    }
                    extra.custom = TabNames.shown(extra.custom);
                    scheduleSave();
                    if (!reselectedOnClose(tab, type, lastId)) {
                        boolean fromHome = homeIsShown();
                        boolean inClosedOnesPlace = mShownTabClosing;
                        updateHome(/* shownTabChanged= */ true);
                        if (mSleeper.isAsked(tab)) {
                            noteLeftToAsk(/* homeWent= */ fromHome && !homeIsShown());
                        } else if (!inClosedOnesPlace) {
                            mLeftToAsk = null;
                        }
                    }
                    watchShownTab();
                }

                @Override
                public void didMoveTab(Tab tab, int newIndex, int curIndex) {
                    if (tab.getIsPinned() && !mArranging && !mSwitching) pinnedTabMoved(tab);
                    scheduleSave();
                }

                @Override
                public void didChangePinState(Tab tab) {
                    TabExtra extra = extra(tab);
                    extra.custom =
                            TabNames.settle(extra.custom, tab.getIsPinned(), tab.getUrl().getSpec());
                    // Pinning or unpinning a tab alone takes it out of its group (docs/ux.md §6.1).
                    // It keeps its sync id: pinning changes its one record.
                    extra.pinnedGroupId = "";
                    normalizePinnedGroups();
                    scheduleSave();
                }

                // Taken out without closing: it moves to another window, which keeps what it had.
                @Override
                public void tabRemoved(Tab tab) {
                    TabExtra extra = forget(tab);
                    if (extra != null) sMovingExtras.put(tab.getId(), extra);
                    if (!mSwitching) scheduleSave();
                }

                // Chromium tells of closes with willCloseTabs (TabClosureMethodRefactor), and
                // with willCloseTab where that is off.
                @Override
                public void willCloseTabs(List<Tab> tabs, boolean isAllTabs, boolean allowUndo) {
                    noteClosing(tabs);
                    for (Tab tab : tabs) forget(tab);
                    scheduleSave();
                    refreshHomeAfterClose();
                }

                @Override
                public void willCloseTab(Tab tab, boolean didCloseAlone) {
                    noteClosing(List.of(tab));
                    forget(tab);
                    scheduleSave();
                    refreshHomeAfterClose();
                }
            };

    /**
     * Background tabs opened in incognito: only the notice; incognito tabs belong to no space. An
     * incognito tab shown takes away home, unless the shown one closed (noteClosing).
     */
    private final TabModelObserver mIncognitoObserver =
            new TabModelObserver() {
                @Override
                public void willCloseTabs(List<Tab> tabs, boolean isAllTabs, boolean allowUndo) {
                    noteClosing(tabs);
                    refreshHomeAfterClose();
                }

                @Override
                public void willCloseTab(Tab tab, boolean didCloseAlone) {
                    noteClosing(List.of(tab));
                    refreshHomeAfterClose();
                }

                @Override
                public void didAddTab(
                        Tab tab,
                        @TabLaunchType int type,
                        @TabCreationState int creationState,
                        boolean markedForSelection) {
                    BackgroundTabNotice.maybeShow(mActivity, type, () -> showAddedTab(tab));
                }

                @Override
                public void didSelectTab(Tab tab, @TabSelectionType int type, int lastId) {
                    if (!reselectedOnClose(tab, type, lastId)) {
                        updateHome(/* shownTabChanged= */ true);
                    }
                    watchShownTab();
                }
            };

    /**
     * The shown tab, regular or incognito, as it loads and navigates: the load progress line and
     * the tablet sidebar's toolbar follow it (watchShownTab).
     */
    private final TabObserver mShownTabObserver =
            new TabObserver() {
                @Override
                public void onUrlUpdated(Tab tab) {
                    updateSidebarToolbar();
                    updatePanel();
                }

                @Override
                public void onDidChangeThemeColor(Tab tab, int color) {
                    // Chromium colours the bar for it, perhaps after telling this.
                    mActivity
                            .getWindow()
                            .getDecorView()
                            .post(LbPhoneShell.this::tintBarButtons);
                }

                @Override
                public void onLoadStarted(Tab tab, boolean toDifferentDocument) {
                    updateSidebarToolbar();
                    updateLoadProgress(/* shownTabChanged= */ false);
                }

                @Override
                public void onLoadStopped(Tab tab, boolean toDifferentDocument) {
                    updateSidebarToolbar();
                    updateLoadProgress(/* shownTabChanged= */ false);
                }

                @Override
                public void onLoadProgressChanged(Tab tab, float progress) {
                    updateLoadProgress(/* shownTabChanged= */ false);
                }

                @Override
                public void onDidFinishNavigationInPrimaryMainFrame(
                        Tab tab, NavigationHandle navigation) {
                    updateSidebarToolbar();
                    updatePanel();
                    // Going back, or on within the page, may load nothing. A page that keeps
                    // changing its address (a map does, as it moves) doesn't put it off each time.
                    if (navigation.hasCommitted()
                            && !(navigation.isSameDocument()
                                    && mHandler.hasCallbacks(mCaptureShown))) {
                        capturePreviewSoon();
                    }
                }

                @Override
                public void onDestroyed(Tab tab) {
                    if (tab != mShownTab) return;
                    tab.removeObserver(this);
                    mShownTab = null;
                    // The tab shown now, or none: the line and the toolbar follow.
                    watchShownTab();
                }
            };

    private @Nullable Tab mShownTab;

    /**
     * Another tab is shown (a tab switch, a space switch, incognito or back): the line and the
     * sidebar's toolbar show it straight away, then follow it.
     */
    void watchShownTab() {
        Tab tab = mSelector.getCurrentTab();
        if (tab != mShownTab) {
            if (mShownTab != null) mShownTab.removeObserver(mShownTabObserver);
            mShownTab = tab;
            if (tab != null) tab.addObserver(mShownTabObserver);
            // It may have loaded before it was shown. The other tab's isn't taken from this one.
            capturePreviewSoon();
        }
        updateSidebarToolbar();
        updateLoadProgress(/* shownTabChanged= */ true);
    }

    // The incognito tabs shown, or the regular ones again: home follows.
    private final Callback<TabModel> mModelSelected =
            model -> {
                noteIncognitoLeft();
                updateHome(/* shownTabChanged= */ true, /* modelSwitched= */ true);
                updateSpaceButton();
                watchShownTab();
            };

    private final TabModelSelectorObserver mSelectorObserver =
            new TabModelSelectorObserver() {
                @Override
                public void onTabStateInitialized() {
                    onRestored();
                }

                // Before Chromium empties the tab models (ChromeActivity.onDestroy): the last save.
                @Override
                public void onDestroyed() {
                    saveNow();
                    if (mActivity.isChangingConfigurations()) keepForRemadeWindow();
                    mModelsGone = true;
                    // The other windows' homes list its tabs as saved from here on.
                    refreshHomes();
                }
            };

    // A save that is due is made before the app goes to the background: Chromium writes its prefs
    // and its own list of tabs to disk then, and Android may end the app any time after.
    private final Application.ActivityLifecycleCallbacks mLifecycle =
            new Application.ActivityLifecycleCallbacks() {
                @Override
                public void onActivityPaused(Activity activity) {
                    if (mHandler.hasCallbacks(mSave)) saveNow();
                }

                @Override
                public void onActivityCreated(Activity activity, @Nullable Bundle state) {}

                @Override
                public void onActivityStarted(Activity activity) {}

                @Override
                public void onActivityResumed(Activity activity) {}

                @Override
                public void onActivityStopped(Activity activity) {}

                @Override
                public void onActivitySaveInstanceState(Activity activity, Bundle state) {}

                @Override
                public void onActivityDestroyed(Activity activity) {}
            };

    private LbPhoneShell(
            Activity activity,
            TabModelSelector selector,
            BottomSheetController sheets,
            ModalDialogManager dialogs,
            @Nullable View spaceButton,
            Supplier<@Nullable TabContentManager> previews,
            @Nullable TabObscuringHandler obscuring) {
        mActivity = activity;
        mSelector = selector;
        mSheets = sheets;
        mDialogs = dialogs;
        mSyncNotices = new SyncNotices(activity, dialogs, this::canShowNotice);
        mSpaceButton = spaceButton;
        mPreviews = previews;
        mObscuring = obscuring;
        mWindowProfile = Profiles.ofWindow(activity);
        mImportBookmarks = new ImportBookmarks(activity, () -> regularModel().getProfile());
    }

    /**
     * The shell of {@code activity}, made once its tab model and views exist. On tablets too:
     * spaces work the same there, and Chromium's vertical tabs show them in the sidebar layout
     * (SidebarSpaces; docs/ux.md §10, Tablets). Not in an incognito window, which has no space
     * (phone-shell.patch). {@code previews} captures the cards' page previews; {@code obscuring}
     * is told while home covers the page.
     */
    public static @Nullable LbPhoneShell create(
            Activity activity,
            TabModelSelector selector,
            BottomSheetController sheets,
            ModalDialogManager dialogs,
            @Nullable View spaceButton,
            Supplier<@Nullable TabContentManager> previews,
            @Nullable TabObscuringHandler obscuring) {
        LbPhoneShell shell =
                new LbPhoneShell(
                        activity,
                        selector,
                        sheets,
                        dialogs,
                        spaceButton,
                        previews,
                        obscuring);
        sShells.put(activity, shell);
        Sync.setPinnedTabsShell(PINNED_TABS_SHELL);
        Sync.setProfilesShell(PROFILES_SHELL);
        Sync.setSentTabsShell(SENT_TABS_SHELL);
        sOpening.remove(shell.mWindowProfile);
        // What profiles deleted while loaded left behind, before anything else.
        Profiles.cleanUpDeleted();
        shell.start();
        return shell;
    }

    /** {@link #create} for a window started anew. */
    public static @Nullable LbPhoneShell create(
            Activity activity,
            TabModelSelector selector,
            BottomSheetController sheets,
            ModalDialogManager dialogs,
            @Nullable View spaceButton,
            Supplier<@Nullable TabContentManager> previews) {
        return create(activity, selector, sheets, dialogs, spaceButton, previews, null);
    }

    private void start() {
        mLoadProgressLine = LoadProgressLine.attach(mActivity);
        RemadeWindows.Kept kept = RemadeWindows.of(mActivity, mWindowProfile);
        if (kept != null) mExtras.putAll(kept.mTabs);
        TabModel model = regularModel();
        model.addObserver(mModelObserver);
        mSelector.getModel(/* incognito= */ true).addObserver(mIncognitoObserver);
        mSelector.addObserver(mSelectorObserver);
        var models = mSelector.getCurrentTabModelSupplier();
        if (models != null) models.addSyncObserver(mModelSelected);
        if (mSpaceButton != null) {
            mSpaceButton.setOnLongClickListener(v -> showSpaces());
        }
        TabSuggestions.setProvider(mActivity, this::searchRows);
        // Peek's sheet on a tablet is laid out over the page area (peek-sheet-span.patch).
        BottomSheetContent.LbSpan.sProvider = LbPhoneShell::peekSpan;
        if (mSelector.isTabStateInitialized()) onRestored();
        mActivity.registerActivityLifecycleCallbacks(mLifecycle);
        View decor = mActivity.getWindow().getDecorView();
        decor.getViewTreeObserver().addOnWindowFocusChangeListener(mFocusListener);
        decor.getViewTreeObserver().addOnGlobalFocusChangeListener(mTypingListener);
        mSheets.addObserver(mSheetObserver);
        SpaceStore.addObserver(mSpacesObserver);
        TabPreviews.get().setOnDeleted(LbPhoneShell::refreshHomes);
        // It may have come to the front while it was starting.
        mFocusListener.onWindowFocusChanged(decor.hasWindowFocus());
        // The tab shown already, if any: its load and the sidebar's toolbar follow it.
        watchShownTab();
    }

    /**
     * This window came to the front: it is its profile's window to open again, and the one
     * Recents lists (the other profiles' windows are hidden there); sync checks the store, for
     * what other devices sent meanwhile (docs/design.md §8.8).
     */
    private void onInFront() {
        if (mHandingOver) return;
        Sync.cameToFront();
        mSyncNotices.look();
        if (sWindowIds != null) {
            ProfileWindows.remember(
                    ContextUtils.getAppSharedPreferences(),
                    mWindowProfile,
                    sWindowIds.windowIdOf(mActivity));
        }
        List<Activity> others = new ArrayList<>();
        for (LbPhoneShell shell : sShells.values()) {
            if (shell != this && !shell.mWindowProfile.equals(mWindowProfile)) {
                others.add(shell.mActivity);
            }
        }
        if (!others.isEmpty()) ProfileWindows.listOnlyInRecents(mActivity, others);
    }

    /**
     * Asks first run's questions for this window's profile, if lb-core says to (once per profile):
     * its search engine, then, once that is settled, auto-archive (once per browser), then
     * auto-PiP, then the lock (once per browser), then its password manager, last as it may end in
     * the Play Store. Sync's notices may show from then on.
     */
    private void maybeAskFirstRunQuestions() {
        if (mFirstRunAsked || mHandingOver) return;
        Profile profile = regularModel().getProfile();
        if (profile == null) return;
        mFirstRunAsked = true;
        mSearchEngineScreen =
                SearchEngineScreen.maybeShow(
                        mActivity,
                        profile,
                        () -> {
                            mSearchEngineScreen = null;
                            if (mActivity.isFinishing()) return;
                            askAfterTheSearchEngine(
                                    profile,
                                    () -> {
                                        PrefService prefs = profilePrefs();
                                        if (prefs == null) {
                                            mSyncNotices.start();
                                            return;
                                        }
                                        PasswordManagerScreen.maybeShow(
                                                mActivity,
                                                prefs,
                                                () -> {
                                                    if (!mActivity.isFinishing()) {
                                                        mSyncNotices.start();
                                                    }
                                                });
                                    });
                        });
    }

    /**
     * The questions after the search engine's, each once the last is answered: auto-archive's,
     * then {@code profile}'s auto-PiP, then the browser's lock, then {@code passwordManager}.
     */
    void askAfterTheSearchEngine(Profile profile, Runnable passwordManager) {
        askAutoArchive(() -> askAutoPip(profile, () -> askBrowserLock(passwordManager)));
    }

    /**
     * "Lock Little Browser when you're away?", unless it was asked before or the device has no
     * screen lock; once it is answered (or at once, when it isn't asked), {@code next}.
     */
    void askBrowserLock(Runnable next) {
        mBrowserLockScreen =
                BrowserLockScreen.maybeShow(
                        mActivity,
                        () -> {
                            mBrowserLockScreen = null;
                            if (mActivity.isFinishing()) return;
                            next.run();
                        });
    }

    @Nullable BrowserLockScreen browserLockScreenForTesting() {
        return mBrowserLockScreen;
    }

    /** Sync's notices show over the window in use, with regular tabs, not over a sheet's work. */
    private boolean canShowNotice() {
        return SyncNotices.canShowIn(
                /* going= */ mHandingOver || mActivity.isFinishing(),
                mActivity.getWindow().getDecorView().hasWindowFocus(),
                mSelector.isIncognitoSelected(),
                mSheets.isSheetOpen());
    }

    /**
     * "Tidy up unused tabs?", unless it was asked before; once it is answered (or at once, when
     * it isn't asked), auto-archive's pass by the answer, the first one, then {@code next}.
     */
    void askAutoArchive(Runnable next) {
        mAutoArchiveScreen =
                AutoArchiveScreen.maybeShow(
                        mActivity,
                        () -> {
                            mAutoArchiveScreen = null;
                            if (mActivity.isFinishing()) return;
                            archiveUnusedTabs();
                            next.run();
                        });
    }

    /**
     * "Pop out playing videos when you switch away?", unless {@code profile} was asked before;
     * once it is answered (or at once, when it isn't asked), {@code next}.
     */
    void askAutoPip(Profile profile, Runnable next) {
        mAutoPipScreen =
                AutoPipScreen.maybeShow(
                        mActivity,
                        profile,
                        () -> {
                            mAutoPipScreen = null;
                            if (mActivity.isFinishing()) return;
                            next.run();
                        });
    }

    @Nullable AutoPipScreen autoPipScreenForTesting() {
        return mAutoPipScreen;
    }

    @Nullable AutoArchiveScreen autoArchiveScreenForTesting() {
        return mAutoArchiveScreen;
    }

    /**
     * The window is going. Its tabs were saved when Chromium destroyed its tab models (which
     * happens first); saving here would save none.
     */
    public void destroy() {
        mHandler.removeCallbacksAndMessages(null);
        if (mFavicons != null) {
            mFavicons.destroy();
            mFavicons = null;
        }
        mActivity
                .getWindow()
                .getDecorView()
                .getViewTreeObserver()
                .removeOnWindowFocusChangeListener(mFocusListener);
        mActivity
                .getWindow()
                .getDecorView()
                .getViewTreeObserver()
                .removeOnGlobalFocusChangeListener(mTypingListener);
        mSheets.removeObserver(mSheetObserver);
        SpaceStore.removeObserver(mSpacesObserver);
        regularModel().removeObserver(mModelObserver);
        mSelector.getModel(/* incognito= */ true).removeObserver(mIncognitoObserver);
        mSelector.removeObserver(mSelectorObserver);
        mActivity.unregisterActivityLifecycleCallbacks(mLifecycle);
        var models = mSelector.getCurrentTabModelSupplier();
        if (models != null) models.removeObserver(mModelSelected);
        for (Tab tab : new ArrayList<>(mObservedTabs)) unobserve(tab);
        if (mShownTab != null) {
            mShownTab.removeObserver(mShownTabObserver);
            mShownTab = null;
        }
        if (mAllTabs != null) mAllTabs.dismiss();
        hideAddressStatus(false);
        if (mSearchEngineScreen != null) mSearchEngineScreen.abandon();
        if (mAutoArchiveScreen != null) mAutoArchiveScreen.abandon();
        if (mAutoPipScreen != null) mAutoPipScreen.abandon();
        if (mBrowserLockScreen != null) mBrowserLockScreen.abandon();
        mSyncNotices.stop();
        if (mArchivedTabs != null) mArchivedTabs.dismiss();
        mImportBookmarks.destroy();
        if (mLoadProgressLine != null) mLoadProgressLine.destroy();
        TabSuggestions.setProvider(mActivity, null);
        sShells.remove(mActivity);
        // Pages sent to it before it restored its tabs go to another window, else into saved tabs.
        LbPhoneShell front = frontShell();
        if (front != null) {
            openSentWhileRestoring(front);
        } else {
            keepSentWithoutWindow(mSentWhileRestoring);
            mSentWhileRestoring.clear();
        }
        // Without a window, sent pages wait on the sync store rather than arrive unopened.
        if (sShells.isEmpty()) Sync.setSentTabsShell(null);
    }

    // ------------------------------------------------------------------ hooks from Chromium

    /**
     * Chromium is about to show its tab switcher (the Hub) in {@code activity}: shows the all-tabs
     * view instead and returns true, or false where the shell doesn't run.
     */
    public static boolean showAllTabs(@Nullable Activity activity) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        if (shell == null) return false;
        shell.openAllTabs();
        return true;
    }

    /**
     * Whether the shell covers the shown tab in {@code activity}: home is up over it, so leaving
     * the app would shrink home, not the tab's video, into picture-in-picture (auto-PiP,
     * docs/design.md §7.10).
     */
    public static boolean coversShownTab(@Nullable Activity activity) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        return shell != null && shell.hasHome();
    }

    /**
     * Whether home covers the page in {@code activity} just now, which then takes neither the
     * keyboard nor a screen reader, whatever tab it is (home-covers-page.patch).
     */
    public static boolean homeCoversPage(@Nullable Activity activity) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        return shell != null && shell.mAllTabs != null && shell.mAllTabs.coversPage();
    }

    /** The bar's space button (Chromium's home button) was tapped: the spaces sheet opens. */
    public static boolean onSpaceButton(@Nullable Activity activity) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        return shell != null && shell.showSpaces();
    }

    /**
     * Chromium's tab remover is closing tabs of {@code model}: returns true when the shell took the
     * close (a pinned tab put to sleep instead), false to let Chromium close them.
     */
    public static boolean interceptClose(
            TabModel model, TabClosureParams params, boolean allowDialog) {
        for (LbPhoneShell shell : sShells.values()) {
            if (shell.regularModel() == model) return shell.handleClose(params, allowDialog);
        }
        return false;
    }

    /**
     * The ⋯ / ⋮ menu for {@code context}'s window showing {@code tab} ({@code bookmarked}: the
     * page has a bookmark), as PhoneMenu lays it out: on a tablet the desktop's; on a phone,
     * home's while home is up, else the page's. Null where Chromium's menu stays: no shell.
     */
    public static @Nullable List<PhoneMenu.Entry> phoneMenu(
            @Nullable Context context, @Nullable Tab tab, boolean bookmarked) {
        Activity activity = context == null ? null : ContextUtils.activityFromContext(context);
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        if (shell == null) return null;
        if (!shell.isPhone()) {
            List<String> labels = new ArrayList<>();
            for (Space space : SpaceStore.spaces()) labels.add(spaceLabel(space));
            return PhoneMenu.forTablet(labels, tab != null && tab.isIncognito(), bookmarked);
        }
        AllTabsView home = shell.mAllTabs;
        if (tab == null || (home != null && home.isShown())) return PhoneMenu.forHome();
        String title = tab.getTitle();
        if (tab.isIncognito()) {
            return PhoneMenu.forPage(
                    title, true, false, bookmarked, new ArrayList<>(), new ArrayList<>());
        }
        TabExtra extra = shell.extra(tab);
        boolean pinned = tab.getIsPinned();
        String url = tab.getUrl().getSpec();
        return PhoneMenu.forPage(
                TabNames.titleToShow(extra.custom, title, extra.asleep),
                false,
                pinned,
                bookmarked,
                TabNames.menuItems(pinned, TabNames.hasLeftPinnedUrl(extra.custom, url)),
                shell.otherSpaceLabels());
    }

    /** The spaces Move to Space ▸ lists, in order: every one but the shown. */
    private List<Space> otherSpaces() {
        List<Space> others = new ArrayList<>();
        for (Space space : SpaceStore.spaces()) {
            if (!space.id.equals(mSpaceId)) others.add(space);
        }
        return others;
    }

    private List<String> otherSpaceLabels() {
        List<String> labels = new ArrayList<>();
        for (Space space : otherSpaces()) labels.add(spaceLabel(space));
        return labels;
    }

    /**
     * How a list to pick a space from names {@code space}: with its profile's name, outside the
     * default profile (SpaceStore.label).
     */
    static String spaceLabel(Space space) {
        return SpaceStore.label(
                space, Profiles.DEFAULT.equals(space.profile) ? "" : Profiles.nameOf(space.profile));
    }

    /**
     * Whether {@code context}'s window has the tablet's menu, the desktop's with its submenus
     * (History ▸, Autofill ▸, Share ▸), whatever Chromium's own flags say.
     */
    public static boolean forcesSubmenus(@Nullable Context context) {
        Activity activity = context == null ? null : ContextUtils.activityFromContext(context);
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        return shell != null && !shell.isPhone();
    }

    /** Whether ⋯ menu item {@code id} is Add Bookmark, which Chromium's bookmark star does. */
    public static boolean isAddBookmark(int id) {
        return id == R.id.lb_menu_add_bookmark;
    }

    /** Whether ⋯ menu item {@code id} is Remove Bookmark, every bookmark of the page. */
    public static boolean isRemoveBookmark(int id) {
        return id == R.id.lb_menu_remove_bookmark;
    }

    /**
     * A ⋯ menu item was chosen in {@code activity}, or a key pressed for one: carries out the
     * shell's own (R.id.lb_menu_*) and returns true, false for Chromium's, but for its Ctrl+W on a
     * pinned tab.
     */
    public static boolean onMenuItem(@Nullable Activity activity, int id) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        if (shell != null && id == shell.chromiumId("close_tab")) {
            return shell.closeShownPinnedTab();
        }
        int space = PhoneMenu.spaceIndex(id);
        int goSpace = PhoneMenu.goSpaceIndex(id);
        if (shell != null && goSpace >= 0) {
            List<Space> spaces = SpaceStore.spaces();
            if (goSpace < spaces.size()) {
                shell.mSelector.selectModel(/* incognito= */ false);
                shell.switchTo(spaces.get(goSpace).id);
            }
            return true;
        }
        if (shell != null && id == R.id.lb_menu_new_space) {
            shell.showNewSpaceDialog();
            return true;
        }
        if (shell == null
                || (id != R.id.lb_menu_pin
                        && id != R.id.lb_menu_move_to_space
                        && id != R.id.lb_menu_send_to_device
                        && id != R.id.lb_menu_archived_tabs
                        && id != R.id.lb_menu_archive_now
                        && id != R.id.lb_menu_import_bookmarks
                        && id != R.id.lb_menu_rename
                        && id != R.id.lb_menu_edit_link
                        && id != R.id.lb_menu_use_page_as_link
                        && id != R.id.lb_menu_add_to_new_group
                        && id != R.id.lb_menu_close_tab
                        && space < 0)) {
            return false;
        }
        if (id == R.id.lb_menu_archived_tabs) {
            shell.showArchivedTabs();
            return true;
        }
        if (id == R.id.lb_menu_archive_now) {
            shell.archiveNow();
            return true;
        }
        if (id == R.id.lb_menu_import_bookmarks) {
            shell.mImportBookmarks.start();
            return true;
        }
        Tab tab = shell.mSelector.getCurrentTab();
        if (tab == null) return true;
        int tabId = tab.getId();
        if (id == R.id.lb_menu_close_tab) {
            if (tab.isIncognito()) {
                shell.mSelector
                        .getModel(/* incognito= */ true)
                        .getTabRemover()
                        .closeTabs(TabClosureParams.closeTab(tab).allowUndo(false).build(), false);
            } else {
                shell.onHoldMenu(tabId, HoldMenu.Action.CLOSE, "");
            }
            return true;
        }
        if (tab.isIncognito()) return true;
        if (id == R.id.lb_menu_pin) {
            shell.onHoldMenu(
                    tabId, tab.getIsPinned() ? HoldMenu.Action.UNPIN : HoldMenu.Action.PIN, "");
        } else if (id == R.id.lb_menu_send_to_device) {
            shell.chooseDeviceFor(tabId);
        } else if (id == R.id.lb_menu_move_to_space) {
            shell.chooseSpaceFor(tabId);
        } else if (space >= 0) {
            List<Space> others = shell.otherSpaces();
            if (space < others.size()) {
                shell.onHoldMenu(tabId, HoldMenu.Action.MOVE_TO_SPACE, others.get(space).id);
            }
        } else if (id == R.id.lb_menu_add_to_new_group) {
            shell.onHoldMenu(tabId, HoldMenu.Action.ADD_TO_NEW_GROUP, "");
        } else if (id == R.id.lb_menu_use_page_as_link) {
            shell.onHoldMenu(tabId, HoldMenu.Action.USE_PAGE_AS_LINK, "");
        } else {
            TabExtra extra = shell.extra(tab);
            boolean rename = id == R.id.lb_menu_rename;
            TextPrompt.show(
                    shell.mActivity,
                    shell.mDialogs,
                    shell.mActivity.getString(
                            rename ? R.string.lb_rename_tab : R.string.lb_edit_link),
                    rename
                            ? TabNames.titleToShow(extra.custom, tab.getTitle(), extra.asleep)
                            : extra.custom.pinnedUrl,
                    typed -> {
                        if (!rename) return shell.setTabLink(tabId, typed);
                        shell.renameTab(tabId, typed);
                        return true;
                    });
        }
        return true;
    }

    // ------------------------------------------------------------------ spaces

    TabModel regularModel() {
        return mSelector.getModel(/* incognito= */ false);
    }

    String currentSpaceId() {
        return mSpaceId;
    }

    List<Space> spaces() {
        return SpaceStore.spaces();
    }

    private @Nullable PrefService profilePrefs() {
        Profile profile = regularModel().getProfile();
        return profile == null ? null : UserPrefs.get(profile);
    }

    /** The spaces the other windows show. */
    private Set<String> shownElsewhere() {
        Set<String> shown = new HashSet<>();
        for (LbPhoneShell shell : sShells.values()) {
            if (shell != this && !shell.mSpaceId.isEmpty()) shown.add(shell.mSpaceId);
        }
        return shown;
    }

    /** The other window that shows space {@code id}, if one does. */
    private @Nullable LbPhoneShell otherShowing(String id) {
        for (LbPhoneShell shell : sShells.values()) {
            if (shell != this && shell.mSpaceId.equals(id)) return shell;
        }
        return null;
    }

    /** Makes a space for this window's profile, named like its first. */
    private String newSpaceForWindow() {
        return SpaceStore.create(
                        Profiles.DEFAULT.equals(mWindowProfile)
                                ? mActivity.getString(R.string.lb_first_space_name)
                                : Profiles.nameOf(mWindowProfile),
                        SpaceStore.nextIcon(),
                        SpaceStore.nextHue(),
                        mWindowProfile)
                .id;
    }

    /**
     * This window opened when every space of its profile shows in another window (Android's
     * taskbar offers New window): a profile has one window (docs/android-ui.md, Multi-profile), so
     * it makes no space. The pages it opened with open, the last shown, in {@code other}, which
     * comes to the front, and this window closes, saving nothing.
     */
    private void handOverTo(LbPhoneShell other, RemadeWindows.@Nullable Kept kept) {
        mHandingOver = true;
        TabModel model = regularModel();
        List<TabInfo> pages = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab == null || wasInWindow(tab, kept)) continue;
            if (SpaceStore.isBlankUrl(tab.getUrl().getSpec())) continue;
            TabInfo info = info(tab, false);
            info.pinned = false;
            info.groupId = "";
            pages.add(info);
        }
        if (!pages.isEmpty()) {
            List<Tab> made = other.createTabs(pages);
            other.normalizePinnedGroups();
            if (!made.isEmpty()) {
                TabModel theirs = other.regularModel();
                theirs.setIndex(
                        theirs.indexOf(made.get(made.size() - 1)), TabSelectionType.FROM_USER);
            }
            other.scheduleSave();
        }
        bringToFront(other);
        mActivity.finishAndRemoveTask();
    }

    /**
     * Leaves the window's space and what the shell keeps of its tabs for the window that takes its
     * place (RemadeWindows). Not while it is still taking over from one itself.
     */
    private void keepForRemadeWindow() {
        if (!mRestored || mHandingOver || mModelsGone || mSpaceId.isEmpty()) return;
        Map<Integer, TabExtra> tabs = new HashMap<>();
        TabModel model = regularModel();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null) tabs.put(tab.getId(), extra(tab));
        }
        RemadeWindows.keep(mActivity, new RemadeWindows.Kept(mWindowProfile, mSpaceId, tabs));
    }

    /**
     * Whether {@code tab} was the window's before, and so its space's, not one it was opened with:
     * Chromium restored it, or gave it back, alive, to the window made again, which had {@code
     * kept} (it still says how it was first opened).
     */
    private static boolean wasInWindow(Tab tab, RemadeWindows.@Nullable Kept kept) {
        return tab.getLaunchType() == TabLaunchType.FROM_RESTORE
                || (kept != null && kept.has(tab.getId()));
    }

    /** Whether Chromium restored a tab that space {@code id} had as it was last saved. */
    private boolean restoredTabOf(String id) {
        TabModel model = regularModel();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null && !SpaceStore.windowTabSyncId(id, tab.getId()).isEmpty()) return true;
        }
        return false;
    }

    /**
     * Chromium has restored the window's tabs: give them back their names and links. The window
     * shows a space no other window shows: the one it was opened for, else the one it showed
     * before it was made again (RemadeWindows), else its profile's last.
     * The tabs Chromium restored are that last space's; a tab the window was opened with (a link,
     * a page moved from another window) stays, beside the space's tabs.
     */
    private void onRestored() {
        if (mRestored) return;
        mRestored = true;
        List<Space> spaces = spaces();
        PrefService prefs = profilePrefs();
        RemadeWindows.Kept kept = RemadeWindows.take(mActivity, mWindowProfile);
        String last = prefs == null ? "" : prefs.getString(ACTIVE_SPACE_PREF);
        String saved =
                kept != null
                        ? kept.mSpaceId
                        : ProfileSpaces.shownBefore(
                                spaces, mWindowProfile, last, this::restoredTabOf);
        String requested = null;
        try {
            requested = mActivity.getIntent().getStringExtra(SPACE_EXTRA);
        } catch (RuntimeException e) {
            // A malformed extras bundle from another app.
        }
        Set<String> taken = shownElsewhere();
        Set<String> spokenFor = RemadeWindows.spacesComing(mActivity);
        spokenFor.addAll(taken);
        String initial =
                ProfileSpaces.initialSpace(spaces, mWindowProfile, requested, saved, spokenFor);
        if (initial == null) {
            LbPhoneShell other = profileWindowFor(mWindowProfile, "");
            if (other != null) {
                handOverTo(other, kept);
                openSentWhileRestoring(other);
                return;
            }
            // Only a window still to come back has one: that one hands over to this, back.
            initial = ProfileSpaces.initialSpace(spaces, mWindowProfile, requested, saved, taken);
        }
        boolean madeSpace = initial == null;
        if (initial == null) {
            // The profile's first window, with no space yet (a new profile's): its first space.
            initial = newSpaceForWindow();
        }
        String from =
                kept != null
                        ? kept.mSpaceId
                        : ProfileSpaces.restoredSpace(
                                spaces, mWindowProfile, initial, saved, taken);
        TabModel model = regularModel();
        List<Tab> restored = new ArrayList<>();
        List<Tab> launched = new ArrayList<>();
        List<String> urls = new ArrayList<>();
        List<String> syncIds = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab == null) continue;
            observe(tab);
            TabExtra had = kept == null ? null : kept.mTabs.get(tab.getId());
            extra(tab).asleep = tab.isFrozen() || (had != null && had.asleep);
            if (wasInWindow(tab, kept)) {
                restored.add(tab);
                urls.add(tab.getUrl().getSpec());
                syncIds.add(
                        had != null
                                ? had.syncId
                                : SpaceStore.windowTabSyncId(from, tab.getId()));
            } else if (!SpaceStore.isBlankUrl(tab.getUrl().getSpec())) {
                launched.add(tab);
            }
        }
        List<SpaceStore.SavedTab> records = SpaceStore.tabs(from);
        int[] match = SpaceTabs.matchRestored(records, urls, syncIds);
        boolean opens =
                SpaceTabs.opensSavedTabs(match, records.size())
                        || (kept == null
                                && SpaceTabs.areOutOfDate(syncIds, SpaceStore.hasWindowTabs(from)));
        // One the window had saved that no saved tab is any more: it went while no window showed
        // the space (closed on its page in another window's home or on another device, or
        // archived).
        List<Tab> closed = new ArrayList<>();
        for (int i = 0; i < match.length; i++) {
            if (match[i] < 0 && !syncIds.get(i).isEmpty()) closed.add(restored.get(i));
        }
        if (!from.equals(initial)) {
            // Opened for another space: the restored tabs its own space doesn't have saved yet go
            // there first, after those it has.
            List<TabInfo> infos = new ArrayList<>();
            Tab current = shownTab();
            for (int i = 0; i < match.length && !opens; i++) {
                Tab tab = restored.get(i);
                if (match[i] < 0 && !closed.contains(tab)) infos.add(info(tab, tab == current));
            }
            List<SpaceStore.SavedTab> unsaved = SpaceTabs.toSaved(infos);
            // A space deleted meanwhile took its tabs along; one another window took has them.
            if (!unsaved.isEmpty() && SpaceStore.find(from) != null && !taken.contains(from)) {
                List<SpaceStore.SavedTab> all = new ArrayList<>(records);
                all.addAll(unsaved);
                SpaceStore.writeTabs(from, all);
            }
            opens = true;
        }
        mSpaceId = initial;
        if (opens) {
            // A new window for the space (another profile's, one Android closed, or one opened
            // for another space): it opens the saved tabs rather than saving over them.
            showSavedTabs(initial, launched);
        } else {
            applyRecords(restored, match, records);
            closeForSync(closed);
            normalizePinnedGroups();
            if (!records.isEmpty()) takeSavedRecords(restored, match, records);
        }
        if (prefs != null) prefs.setString(ACTIVE_SPACE_PREF, mSpaceId);
        if (madeSpace) {
            // The other windows list it too.
            spacesChanged();
        } else {
            updateSpaceButton();
        }
        if (opens) {
            saveToDisk();
        } else {
            saveNow();
        }
        closeDeletedWindows(mActivity);
        archiveUnusedTabs();
        scheduleArchive();
        // A new tab shown at startup gets its home.
        updateHome(/* shownTabChanged= */ true);
        // The tab Chromium restored as shown, selected before the shell watched the models.
        watchShownTab();
        openSentWhileRestoring(this);
        // Opened for a new tab in its space (searchForNewTab), lately: its search.
        Long searchAsked = sSearchOnOpen.remove(mSpaceId);
        if (ProfileWindows.stillOpening(searchAsked, SystemClock.uptimeMillis())) {
            searchForNewTabOnceFocused(mSpaceId);
        }
    }

    /** Gives restored tabs their records' names, links and pinned groups ({@code match}). */
    private void applyRecords(List<Tab> tabs, int[] match, List<SpaceStore.SavedTab> records) {
        Tab current = shownTab();
        for (int i = 0; i < tabs.size(); i++) {
            if (match[i] < 0) continue;
            Tab tab = tabs.get(i);
            TabExtra extra = extra(tab);
            SpaceStore.SavedTab record = records.get(match[i]);
            extra.custom =
                    TabNames.restored(
                            new TabNames.Custom(
                                    record.name,
                                    record.pinnedUrl,
                                    record.wakesAtLink,
                                    record.pinnedTitle),
                            tab.getIsPinned(),
                            tab.getUrl().getSpec(),
                            tab == current);
            extra.syncId = record.syncId;
            // Another device may have used it since this one did. Chromium's time of a tab not
            // loaded yet may be when it was made from a saved one, not when it was last shown.
            extra.lastUsedMs =
                    tab.isFrozen() && record.lastUsedMs != 0
                            ? record.lastUsedMs
                            : Math.max(lastUsedMs(tab), record.lastUsedMs);
            if (tab.getIsPinned()) {
                extra.pinnedGroupId = record.groupId;
                extra.pinnedGroupTitle = record.groupTitle;
                extra.pinnedGroupColor = record.groupColor;
                extra.pinnedGroupCollapsed = record.groupCollapsed;
            }
        }
    }

    /**
     * What sync, or a page sent here, wrote to the space's saved tabs {@code records} while no
     * window showed it, which the tabs Chromium restored ({@code restored}, matched to {@code
     * records} by {@code match}) don't have yet: the window takes it before its first save
     * overwrites it, as an open window would have (pinned tabs, then today tabs). A restored tab
     * keeps its record's name as a restored tab does.
     */
    private void takeSavedRecords(
            List<Tab> restored, int[] match, List<SpaceStore.SavedTab> records) {
        takeSyncedTabs(records);
        TabModel model = regularModel();
        Tab current = shownTab();
        for (int i = 0; i < restored.size(); i++) {
            Tab tab = restored.get(i);
            if (match[i] < 0 || model.indexOf(tab) < 0) continue;
            TabExtra extra = extra(tab);
            String url = tab.getUrl().getSpec();
            extra.custom = TabNames.restored(extra.custom, tab.getIsPinned(), url, tab == current);
        }
    }

    /**
     * How many tabs space {@code spaceId} has, as the spaces sheet says: its pages, open (here or
     * in another window) or saved, without new tabs that show nothing yet.
     */
    int tabCountOf(String spaceId) {
        List<TabInfo> tabs = spaceId.equals(mSpaceId) ? snapshot() : tabsOfSpace(spaceId);
        int count = 0;
        for (TabInfo tab : tabs) {
            if (!Home.isNewTabPage(tab.url)) count++;
        }
        return count;
    }

    /** The shown space's tabs, as the rules see them. */
    List<TabInfo> snapshot() {
        TabModel model = regularModel();
        List<TabInfo> tabs = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null) tabs.add(info(tab, i == model.index()));
        }
        return tabs;
    }

    private TabInfo info(Tab tab, boolean active) {
        TabModel model = regularModel();
        TabExtra extra = extra(tab);
        TabInfo info = new TabInfo(tab.getId(), tab.getUrl().getSpec(), tab.getTitle(),
                tab.getIsPinned());
        info.active = active;
        info.asleep = extra.asleep || tab.isFrozen();
        info.custom = extra.custom;
        info.syncId = extra.syncId;
        info.lastUsedMs = lastUsedMs(tab);
        if (tab.getIsPinned()) {
            info.groupId = extra.pinnedGroupId;
            info.groupTitle = extra.pinnedGroupTitle;
            info.groupColor = extra.pinnedGroupColor;
            info.groupCollapsed = extra.pinnedGroupCollapsed;
        } else {
            Token group = tab.getTabGroupId();
            if (group != null) {
                info.groupId = group.toString();
                info.groupTitle = model.getTabGroupTitle(group);
                info.groupColor = model.getTabGroupColor(group);
                info.groupCollapsed = model.getTabGroupCollapsed(group);
            }
        }
        return info;
    }

    /** The window's shown regular tab, if any. */
    private @Nullable Tab shownTab() {
        TabModel model = regularModel();
        int index = model.index();
        return index >= 0 && index < model.getCount() ? model.getTabAt(index) : null;
    }

    private void scheduleSave() {
        if (!mRestored || mSwitching) return;
        mHandler.removeCallbacks(mSave);
        mHandler.postDelayed(mSave, SAVE_DELAY_MS);
    }

    /**
     * Saves the window's tabs, just made from a space's saved ones, on the disk at once. Chromium
     * soon writes its own list of them there: after a crash before ours is, all of them, and those
     * opened since, would be taken for an older window's (SpaceTabs.areOutOfDate).
     */
    private void saveToDisk() {
        saveNow();
        ProfileManagerUtils.flushPersistentDataForAllProfiles();
    }

    void saveNow() {
        mHandler.removeCallbacks(mSave);
        if (!mRestored || mModelsGone || mSpaceId.isEmpty()) return;
        giveTabsSyncIds();
        List<TabInfo> tabs = snapshot();
        SpaceStore.writeTabs(mSpaceId, SpaceTabs.toSaved(tabs));
        // The same tabs by Chromium's ids, for when it restores them (onRestored).
        tabs.removeIf(tab -> tab.syncId.isEmpty());
        int[] tabIds = new int[tabs.size()];
        String[] syncIds = new String[tabs.size()];
        for (int i = 0; i < tabIds.length; i++) {
            tabIds[i] = tabs.get(i).id;
            syncIds[i] = tabs.get(i).syncId;
        }
        SpaceStore.writeWindowTabs(mSpaceId, tabIds, syncIds);
        // Most saves are of a page or a title that changed: no tab went.
        Set<String> saved = new HashSet<>(Arrays.asList(syncIds));
        if (mSavedIds == null || !saved.containsAll(mSavedIds)) deletePreviewsLater();
        mSavedIds = saved;
        // The other windows' homes list these tabs too.
        refreshHomes();
    }

    /**
     * Shows the space with {@code id} (docs/ux.md §5). The current space's tabs are saved and
     * closed; the target's saved tabs come back unloaded, each loading when shown, as after a
     * restart (a phone keeps few pages loaded, §10).
     */
    /**
     * The spaces sheet's space row: the regular tabs, of space {@code id}. Home on the incognito
     * tabs' page shows the space's page instead, even when the space is already the shown one
     * (no model or space changes then to tell it).
     */
    void showSpace(String id) {
        // The space's page first, so home already lists the tabs the switch shows.
        AllTabsView home = mAllTabs;
        if (home != null && home.isShown() && home.isIncognito()) {
            home.show(/* forNewTab= */ false, /* incognito= */ false);
        }
        selectModelUnderHome(/* incognito= */ false);
        switchTo(id);
        // The space picked may be the shown one already, with home swiped to another's page.
        homeBackToOwnSpace();
    }

    /**
     * Home, swiped to another space's page, goes back to this window's own: that one is picked, or
     * another window took the space picked here (for when this window is shown again).
     */
    private void homeBackToOwnSpace() {
        AllTabsView home = mAllTabs;
        if (home != null && home.isShown()) home.scrollToSpace(mSpaceId);
    }

    /**
     * The bar's space button while home is up: the space of the page in view, as swiping between
     * the pages changes it; null for the window's own (or incognito's).
     */
    void showOnBar(@Nullable Space space) {
        if (space == null || mSpaceButton == null || mSelector.isIncognitoSelected()) {
            updateSpaceButton();
            return;
        }
        SpaceButton.show(mSpaceButton, space);
        if (isPhone()) SpaceButton.fitPhoneBar(mSpaceButton);
    }

    /**
     * Chromium's new tab page under a new tab's home: hidden, so that the search screen, which
     * home steps aside for, shows nothing of it.
     */
    void setNewTabPageHidden(boolean hidden) {
        Tab tab = mSelector.getCurrentTab();
        if (tab == null || tab.getNativePage() == null) return;
        View page = tab.getNativePage().getView();
        if (page != null) page.setVisibility(hidden ? View.INVISIBLE : View.VISIBLE);
    }

    void switchTo(String id) {
        if (!mRestored || id.equals(mSpaceId)) return;
        Space target = SpaceStore.find(id);
        if (target == null) return;
        // Two windows never show one space: the one showing it comes to the front instead.
        LbPhoneShell showing = otherShowing(id);
        if (showing != null) {
            bringToFront(showing);
            homeBackToOwnSpace();
            return;
        }
        if (ProfileSpaces.needsOtherWindow(target, mWindowProfile)) {
            showInProfileWindow(target);
            homeBackToOwnSpace();
            return;
        }
        saveNow();
        showSavedTabs(id, new ArrayList<>());
        PrefService prefs = profilePrefs();
        if (prefs != null) prefs.setString(ACTIVE_SPACE_PREF, mSpaceId);
        updateSpaceButton();
        saveToDisk();
        archiveUnusedTabs();
    }

    // ------------------------------------------------------------------ auto-archive

    private void scheduleArchive() {
        mHandler.removeCallbacks(mArchiveTick);
        mHandler.postDelayed(mArchiveTick, ARCHIVE_EVERY_MS);
    }

    /**
     * Auto-archive (docs/ux.md §6): the spaces no window shows lose their unused today tabs from
     * their saved tabs, then this window's space its own, by lb-core's rules: unused for longer
     * than the setting, never the shown tab or one playing audio, a group only whole. Not until
     * "Tidy up unused tabs?" is answered (§12: asked, never assumed); its answer runs the first.
     */
    void archiveUnusedTabs() {
        if (!mRestored || mModelsGone || mSwitching || mSpaceId.isEmpty()) return;
        if (ArchiveStore.shouldAsk()) return;
        Set<String> shown = new HashSet<>();
        for (LbPhoneShell shell : sShells.values()) shown.add(shell.mSpaceId);
        // A window still to come back has its pages alive: it archives its own.
        shown.addAll(RemadeWindows.spacesComing(mActivity));
        int archived = 0;
        for (Space space : spaces()) {
            if (shown.contains(space.id) || windowRestoring(space.id)) continue;
            archived += ArchiveStore.archiveSavedTabs(space.id);
        }
        archiveTabs(/* now= */ false);
        if (archived > 0) {
            deletePreviewsLater();
            refreshHomes();
        }
    }

    /** Every window's home, where it is up, lists the spaces' tabs again. */
    private static void refreshHomes() {
        for (LbPhoneShell shell : sShells.values()) {
            if (shell.mAllTabs != null && !shell.mModelsGone) shell.mAllTabs.refresh();
        }
    }

    /**
     * Archive now (home's page panel): the today tabs of the space on screen go at once, but for
     * those in use and their groups. Of a space no window shows, whose tabs are only saved, none
     * is.
     */
    void archiveNow() {
        String space = spaceOnScreen();
        if (space.isEmpty()) return;
        LbPhoneShell owner = openIn(space);
        if (owner != null) {
            owner.archiveOwnTabsNow();
        } else if (!windowRestoring(space)) {
            ArchiveStore.archiveSavedTabsNow(space);
            deletePreviewsLater();
        }
        refreshHomes();
    }

    /**
     * Whether a window of space {@code id}'s profile is still restoring its tabs: it may be about
     * to show the space, whose saved tabs are left alone until it has.
     */
    private static boolean windowRestoring(String id) {
        Space space = SpaceStore.find(id);
        for (LbPhoneShell shell : sShells.values()) {
            if (space != null
                    && !shell.mRestored
                    && !shell.mModelsGone
                    && shell.mWindowProfile.equals(space.profile)) {
                return true;
            }
        }
        return false;
    }

    private void archiveOwnTabsNow() {
        if (!mRestored || mModelsGone || mSwitching) return;
        archiveTabs(/* now= */ true);
    }

    private void archiveTabs(boolean now) {
        TabModel model = regularModel();
        Tab shown = shownTab();
        List<Tab> today = new ArrayList<>();
        List<String> groups = new ArrayList<>();
        List<Long> used = new ArrayList<>();
        List<Boolean> inUse = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab == null || tab.getIsPinned() || SpaceStore.isBlankUrl(tab.getUrl().getSpec())) {
                continue;
            }
            Token group = tab.getTabGroupId();
            WebContents contents = tab.getWebContents();
            today.add(tab);
            groups.add(group == null ? "" : group.toString());
            used.add(lastUsedMs(tab));
            inUse.add(ArchiveStore.todayTabInUse(contents, tab == shown));
        }
        if (today.isEmpty()) return;
        String[] groupArray = groups.toArray(new String[0]);
        boolean[] inUseArray = new boolean[today.size()];
        long[] usedArray = new long[today.size()];
        for (int i = 0; i < today.size(); i++) {
            inUseArray[i] = inUse.get(i);
            usedArray[i] = used.get(i);
        }
        boolean[] go =
                now
                        ? ArchiveStore.toArchiveNow(groupArray, inUseArray)
                        : ArchiveStore.toArchive(groupArray, usedArray, inUseArray);
        List<Tab> leaving = new ArrayList<>();
        List<TabInfo> archived = new ArrayList<>();
        for (int i = 0; i < go.length && i < today.size(); i++) {
            if (!go[i]) continue;
            leaving.add(today.get(i));
            archived.add(info(today.get(i), /* active= */ false));
        }
        if (leaving.isEmpty()) return;
        ArchiveStore.add(mSpaceId, mWindowProfile, SpaceTabs.toSaved(archived));
        model.getTabRemover()
                .forceCloseTabs(
                        TabClosureParams.closeTabs(leaving)
                                .allowUndo(false)
                                .saveToTabRestoreService(false)
                                .build());
        saveNow();
    }

    /**
     * Restores the archived tabs with {@code ids} (a row of Archived tabs, or a search result):
     * into their space, which this window switches to when it can, else into the shown one; a
     * group comes back as the group. The first is shown. Returns whether any came back: none
     * when they left the archive meanwhile.
     */
    boolean restoreArchived(String[] ids) {
        if (!mRestored || mModelsGone || ids.length == 0) return false;
        Set<String> wanted = new HashSet<>(Arrays.asList(ids));
        List<ArchiveStore.Entry> restoring = new ArrayList<>();
        for (ArchiveStore.Entry entry : ArchiveStore.read()) {
            if (wanted.contains(entry.id)) restoring.add(entry);
        }
        if (restoring.isEmpty()) return false;
        String space = restoring.get(0).space;
        List<SpaceStore.SavedTab> saved = ArchiveStore.restoredTabs(restoring);
        // Used now: the next pass mustn't take them again.
        for (SpaceStore.SavedTab tab : saved) tab.lastUsedMs = System.currentTimeMillis();
        Space target = SpaceStore.find(space);
        if (target != null
                && !space.equals(mSpaceId)
                && otherShowing(space) == null
                && !ProfileSpaces.needsOtherWindow(target, mWindowProfile)) {
            switchTo(space);
        }
        ArchiveStore.remove(ids);
        mSelector.selectModel(/* incognito= */ false);
        Tab before = shownTab();
        List<Tab> created = createTabs(SpaceTabs.fromSaved(saved));
        TabModel model = regularModel();
        if (!created.isEmpty()) {
            model.setIndex(model.indexOf(created.get(0)), TabSelectionType.FROM_USER);
            // A new tab page shown before (an empty space's) held nothing: it goes.
            if (before != null) closeNewTabPage(before.getId());
        }
        saveNow();
        return true;
    }

    @Nullable ArchivedTabsScreen archivedTabsForTesting() {
        return mArchivedTabs;
    }

    /** Opens Archived tabs over the window. */
    void showArchivedTabs() {
        if (mArchivedTabs != null && mArchivedTabs.isShown()) return;
        mArchivedTabs =
                new ArchivedTabsScreen(
                        mActivity, mWindowProfile, spaceNames(), this::restoreArchived);
        mArchivedTabs.show();
    }

    /** Each space's icon and name, by id: where an archived tab goes back to. */
    private Map<String, String> spaceNames() {
        Map<String, String> names = new HashMap<>();
        for (Space space : spaces()) names.put(space.id, space.icon + " " + space.name);
        return names;
    }

    /**
     * Replaces the window's tabs, but {@code keep}, with space {@code id}'s saved ones, each
     * unloaded until shown (a new tab if there is none), and makes it the shown space. The first
     * of {@code keep} (a page the window was opened with) is the one shown, else the space's.
     */
    private void showSavedTabs(String id, List<Tab> keep) {
        TabModel model = regularModel();
        mSwitching = true;
        try {
            List<Tab> leaving = new ArrayList<>();
            for (int i = 0; i < model.getCount(); i++) {
                Tab tab = model.getTabAt(i);
                if (tab != null && !keep.contains(tab)) leaving.add(tab);
            }
            List<TabInfo> saved = SpaceTabs.fromSaved(SpaceStore.tabs(id));
            List<Tab> coming = createTabs(saved);
            int show = Math.max(0, SpaceTabs.activeIndex(saved));
            Tab shown =
                    !keep.isEmpty() ? keep.get(0) : show < coming.size() ? coming.get(show) : null;
            if (shown == null) {
                shown =
                        model.getTabCreator()
                                .createNewTab(
                                        new LoadUrlParams("chrome-native://newtab/"),
                                        TabLaunchType.FROM_CHROME_UI,
                                        null);
            }
            if (shown != null) model.setIndex(model.indexOf(shown), TabSelectionType.FROM_USER);
            if (!leaving.isEmpty()) {
                model.getTabRemover()
                        .forceCloseTabs(
                                TabClosureParams.closeTabs(leaving)
                                        .allowUndo(false)
                                        .saveToTabRestoreService(false)
                                        .build());
            }
            mSpaceId = id;
            normalizePinnedGroups();
        } finally {
            mSwitching = false;
        }
        // Home, shown for the new tab while the switch went on, shows the space switched to.
        if (mAllTabs != null) mAllTabs.scrollToShownSpace();
    }

    /**
     * Makes tabs for a space's saved tabs, at the end of the tab model, unloaded until shown:
     * Chromium makes a tab lazily (no page loaded, its title kept) only for a tab from sync.
     */
    private List<Tab> createTabs(List<TabInfo> tabs) {
        TabModel model = regularModel();
        List<Tab> created = new ArrayList<>();
        Map<String, List<Tab>> groups = new HashMap<>();
        Map<String, TabInfo> groupInfo = new HashMap<>();
        for (TabInfo info : tabs) {
            Tab tab =
                    model.getTabCreator()
                            .createNewTab(
                                    new LoadUrlParams(info.url),
                                    info.title,
                                    TabLaunchType.FROM_SYNC_BACKGROUND,
                                    null,
                                    model.getCount());
            if (tab == null) continue;
            created.add(tab);
            observe(tab);
            TabExtra extra = extra(tab);
            extra.custom = info.custom;
            extra.syncId = info.syncId;
            extra.lastUsedMs = info.lastUsedMs;
            extra.asleep = true;
            if (info.pinned) {
                model.pinTab(tab.getId(), /* showUngroupDialog= */ false);
                extra.pinnedGroupId = info.groupId;
                extra.pinnedGroupTitle = info.groupTitle;
                extra.pinnedGroupColor = info.groupColor;
                extra.pinnedGroupCollapsed = info.groupCollapsed;
            } else if (info.inGroup()) {
                groups.computeIfAbsent(info.groupId, k -> new ArrayList<>()).add(tab);
                groupInfo.putIfAbsent(info.groupId, info);
            }
        }
        for (Map.Entry<String, List<Tab>> entry : groups.entrySet()) {
            List<Tab> members = entry.getValue();
            Tab first = members.get(0);
            // The group keeps its id, which sync knows a today group by, unless a window has a
            // group with it already.
            Token saved = SpaceTabs.groupToken(entry.getKey());
            if (saved != null && !groupIdInUse(saved)) {
                model.createTabGroupForTabGroupSync(members, saved);
            } else {
                model.mergeListOfTabsToGroup(
                        members, first, TabGroupMergeNotificationType.DONT_NOTIFY);
            }
            Token token = first.getTabGroupId();
            TabInfo info = groupInfo.get(entry.getKey());
            if (token == null || info == null) continue;
            model.setTabGroupTitle(token, info.groupTitle);
            model.setTabGroupColor(token, info.groupColor);
            model.setTabGroupCollapsed(token, info.groupCollapsed);
        }
        return created;
    }

    /**
     * Makes a space and shows it: in this window if it is in this window's profile, else in its
     * profile's window. {@code profile} null: a new profile called {@code newProfileName}, once
     * it is made (its window needs it loaded).
     */
    void createSpace(
            String name,
            String icon,
            int hue,
            @Nullable String profile,
            @Nullable String newProfileName) {
        if (profile != null) {
            showNewSpace(SpaceStore.create(name, icon, hue, profile).id);
            return;
        }
        if (newProfileName == null || newProfileName.isEmpty()) return;
        String[] dir = {""};
        dir[0] =
                Profiles.create(
                        newProfileName,
                        ready -> {
                            if (ready == null || !Profiles.isValidDir(dir[0])) return;
                            showNewSpace(SpaceStore.create(name, icon, hue, dir[0]).id);
                        });
    }

    /**
     * Space {@code id} was just made: every window lists it (another profile's opens in that
     * profile's window, so this one wouldn't otherwise), and it is shown.
     */
    private void showNewSpace(String id) {
        spacesChanged();
        switchTo(id);
    }

    /** The profile this window shows. */
    String windowProfile() {
        return mWindowProfile;
    }

    /**
     * Moves space {@code id} to the profile in {@code dir} (docs/ux.md §5): its tabs open in that
     * profile from now on, and it shows in that profile's window; the window that showed it, this
     * or another, shows another of its own spaces.
     */
    void moveSpaceToProfile(String id, String dir) {
        Space space = SpaceStore.find(id);
        if (space == null || !Profiles.isValidDir(dir) || space.profile.equals(dir)) return;
        LbPhoneShell showing = id.equals(mSpaceId) ? this : otherShowing(id);
        if (showing != null) showing.saveNow();
        SpaceStore.setProfile(id, dir);
        if (showing != null) {
            showing.moveOff(id);
            Space moved = SpaceStore.find(id);
            if (moved == null) {
                // Gone meanwhile.
            } else if (moved.profile.equals(mWindowProfile)) {
                switchTo(id);
            } else {
                showInProfileWindow(moved);
            }
        }
        spacesChanged();
        if (mAllTabs != null) mAllTabs.refresh();
    }

    /** This window leaves space {@code id}: for another of its profile's, or a new one. */
    private void moveOff(String id) {
        String next = ProfileSpaces.afterMovingAway(spaces(), mWindowProfile, id, shownElsewhere());
        if (next == null) {
            next =
                    SpaceStore.create(
                                    mActivity.getString(R.string.lb_first_space_name),
                                    SpaceStore.nextIcon(),
                                    SpaceStore.nextHue(),
                                    mWindowProfile)
                            .id;
        }
        switchTo(next);
    }

    /**
     * The other window of {@code profile} to show {@code spaceId} in ("" for none in particular):
     * the one showing it, else any, one that shows a space rather than one still starting. Not one
     * that is handing over, which closes.
     */
    private @Nullable LbPhoneShell profileWindowFor(String profile, String spaceId) {
        LbPhoneShell any = null;
        for (LbPhoneShell other : sShells.values()) {
            if (other == this || other.mHandingOver) continue;
            if (!other.mWindowProfile.equals(profile)) continue;
            if (!spaceId.isEmpty() && other.mSpaceId.equals(spaceId)) return other;
            if (any == null || any.mSpaceId.isEmpty()) any = other;
        }
        return any;
    }

    /** Brings window {@code other} to the front. */
    private void bringToFront(LbPhoneShell other) {
        sWindowMover.moveToFront(mActivity, other.mActivity.getTaskId());
    }

    /**
     * Shows {@code space}, of another profile, in that profile's window: brings an open one to
     * the front on the space, or opens one.
     */
    private void showInProfileWindow(Space space) {
        LbPhoneShell other = profileWindowFor(space.profile, space.id);
        if (other != null) {
            other.switchTo(space.id);
            bringToFront(other);
            return;
        }
        long now = SystemClock.uptimeMillis();
        if (sWindowOpener == null) return;
        if (ProfileWindows.stillOpening(sOpening.get(space.profile), now)) return;
        sOpening.put(space.profile, now);
        sWindowOpener.openWindow(mActivity, space.profile, space.id);
    }

    /** What deleting space {@code id} does to the open windows, in {@link #sShells}' order. */
    private @Nullable List<String> movesForDeleting(String id, List<LbPhoneShell> shells) {
        List<String> shown = new ArrayList<>();
        for (LbPhoneShell shell : sShells.values()) {
            shells.add(shell);
            shown.add(shell.mSpaceId);
        }
        return ProfileSpaces.movesForDeleting(spaces(), id, shown);
    }

    /**
     * Whether space {@code id} can be deleted: not the last, and every window showing it has
     * another space of its profile to go to.
     */
    boolean canDeleteSpace(String id) {
        return movesForDeleting(id, new ArrayList<>()) != null;
    }

    /** Deletes a space and its tabs; every window showing it shows another of its profile's. */
    void deleteSpace(String id) {
        List<LbPhoneShell> shells = new ArrayList<>();
        List<String> moves = movesForDeleting(id, shells);
        if (moves == null) return;
        for (int i = 0; i < moves.size(); i++) {
            if (!moves.get(i).isEmpty()) shells.get(i).switchTo(moves.get(i));
        }
        SpaceStore.remove(id);
        spacesChanged();
    }

    /** The spaces changed (a name, icon or colour, or one gone): every window shows them again. */
    void spacesChanged() {
        changedEverywhere();
    }

    /** {@link #spacesChanged}, from Settings, which has no window of its own. */
    static void changedEverywhere() {
        for (LbPhoneShell shell : new ArrayList<>(sShells.values())) shell.showSpacesAgain();
    }

    /**
     * Shows the spaces again: the space button, a tablet sidebar's spaces, and home's pages, which
     * are the spaces in order. Runs whenever the spaces change, sync bringing one included.
     */
    private final Runnable mSpacesObserver = this::showSpacesAgain;

    private void showSpacesAgain() {
        // One may have gone, with its tabs.
        deletePreviewsLater();
        updateSpaceButton();
        if (mAllTabs != null) mAllTabs.refresh();
    }

    /** A window that is open, for Settings, which acts on the spaces through one; null if none. */
    static @Nullable LbPhoneShell anyShell() {
        for (LbPhoneShell shell : sShells.values()) return shell;
        return null;
    }

    /**
     * The window of the profile in {@code dir}, for its Settings (each window has its profile's
     * Settings); another open window if it has none; null if none is open.
     */
    static @Nullable LbPhoneShell forProfile(String dir) {
        for (LbPhoneShell shell : sShells.values()) {
            if (dir.equals(shell.windowProfile())) return shell;
        }
        return anyShell();
    }

    /**
     * Has Chromium forget the windows of deleted profiles, with their tabs, from {@code from}, a
     * window that is open: else the app's icon would open one of them again, in another profile.
     */
    private static void closeDeletedWindows(@Nullable Activity from) {
        SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        List<Integer> windows = ProfileWindows.deletedWindows(prefs);
        if (windows.isEmpty() || from == null || sWindowCloser == null) return;
        if (!sWindowCloser.close(from, windows)) return;
        for (int id : windows) {
            ProfileWindows.forgetTabs(id);
            ProfileWindows.gone(prefs, id);
        }
    }

    /**
     * Deletes the profile in {@code dir} with its spaces and their tabs (Settings › Profiles): its
     * windows close for good, open or not (if no window is open, when one next opens), its spaces
     * go, then Chromium's profile; the other windows show the spaces left. Nothing if it can't be
     * deleted (Profiles.canDelete).
     */
    static boolean deleteProfile(String dir) {
        if (!Profiles.canDelete(dir)) return false;
        // Those with no shell yet too: still starting, or being made again.
        Map<Activity, String> open = Profiles.openWindows();
        Activity closer = null;
        for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
            boolean goes = dir.equals(shell.windowProfile());
            if (closer == null || !goes) closer = shell.mActivity;
            if (!goes) continue;
            sShells.remove(shell.mActivity);
            shell.mModelsGone = true;
        }
        SpaceStore.removeOfProfile(dir);
        ProfileWindows.profileDeleted(ContextUtils.getAppSharedPreferences(), dir);
        closeDeletedWindows(closer);
        for (Map.Entry<Activity, String> window : open.entrySet()) {
            if (dir.equals(window.getValue())) window.getKey().finishAndRemoveTask();
        }
        Profiles.delete(dir);
        changedEverywhere();
        deletePreviewsLater();
        return true;
    }

    void updateSpaceButton() {
        Space space = SpaceStore.find(mSpaceId);
        // The load progress line takes the shown space's colour.
        if (mLoadProgressLine != null && space != null) {
            mLoadProgressLine.setColor(SpaceStore.tint(space.hue));
        }
        if (mSpaceButton != null && space != null) {
            // On a phone the incognito tabs' bar shows 🕶, not the space they aren't in.
            if (isPhone() && mSelector.isIncognitoSelected()) {
                SpaceButton.showIncognito(mSpaceButton);
            } else {
                SpaceButton.show(mSpaceButton, space);
            }
            if (isPhone()) SpaceButton.fitPhoneBar(mSpaceButton);
        }
        // On a tablet, the sidebar's spaces too.
        SidebarSpaces sidebar = SidebarSpaces.of(mActivity);
        if (sidebar != null) {
            // Incognito tabs take Chromium's colours, with no space tint.
            sidebar.setIncognito(mSelector.isIncognitoSelected());
            sidebar.show(spaces(), mSpaceId);
        }
    }

    /**
     * What the tablet sidebar's toolbar asks of Chromium's (docs/ux.md §10, Tablets), which the
     * window gives the shell (sidebar-toolbar.patch): Chromium's toolbar is folded away above the
     * page, and comes back while the address is typed in.
     */
    public interface SidebarToolbar {
        /** The shown page's security, as the address bar sees it: nothing to warn about. */
        int SECURITY_OK = 0;

        /** A page the address bar calls "Not secure" (plain http, for one). */
        int NOT_SECURE = 1;

        /** A page the address bar calls "Dangerous" (Safe Browsing's warnings). */
        int DANGEROUS = 2;

        /** Shows Chromium's toolbar with the address focused and selected, as Ctrl+L does. */
        void focusAddress();

        /** Opens Chromium's menu at {@code anchor}. */
        void showMenu(View anchor);

        /** Opens the shown page's site information. */
        void showPageInfo();

        /** The shown page's address as Chromium's bar shows it: the domain alone for a web page. */
        CharSequence address();

        /**
         * The shown page's security as Chromium's bar sees it: {@link #SECURITY_OK}, {@link
         * #NOT_SECURE} or {@link #DANGEROUS}.
         */
        int security();
    }

    private @Nullable SidebarToolbar mSidebarToolbar;

    /** Gives the shell the window's toolbar actions, for the tablet sidebar's toolbar. */
    public void setSidebarToolbar(SidebarToolbar toolbar) {
        mSidebarToolbar = toolbar;
        updateSidebarToolbar();
    }

    private @Nullable LoadProgressLine mLoadProgressLine;

    /**
     * Shows the shown tab's load in the load progress line: as it is when {@code shownTabChanged},
     * otherwise as it goes on. A load is the page loading a new document, not a change within it,
     * and its progress the engine's estimate, which starts at 0.1.
     */
    void updateLoadProgress(boolean shownTabChanged) {
        if (mLoadProgressLine == null) return;
        Tab tab = mSelector.getCurrentTab();
        WebContents contents = tab != null ? tab.getWebContents() : null;
        boolean loading = contents != null && contents.shouldShowLoadingUI();
        // The engine's estimate, as on the desktop (WebContents::GetLoadProgress).
        double progress = contents != null ? contents.getLoadProgress() : 0;
        if (shownTabChanged) {
            mLoadProgressLine.show(loading, progress);
        } else {
            mLoadProgressLine.update(loading, progress);
        }
    }

    /**
     * Shows the shown tab's state in the tablet sidebar's toolbar, if the window has one: its
     * address and security as Chromium's bar has them, which the window gives (SidebarToolbar).
     */
    public void updateSidebarToolbar() {
        SidebarSpaces sidebar = SidebarSpaces.of(mActivity);
        if (sidebar == null) return;
        Tab tab = mSelector.getCurrentTab();
        CharSequence address = mSidebarToolbar != null ? mSidebarToolbar.address() : "";
        int security =
                mSidebarToolbar != null
                        ? mSidebarToolbar.security()
                        : SidebarToolbar.SECURITY_OK;
        if (tab == null) {
            sidebar.showToolbar(false, false, false, address, security);
            return;
        }
        sidebar.showToolbar(
                tab.canGoBack(), tab.canGoForward(), tab.isLoading(), address, security);
    }

    void goBack() {
        Tab tab = mSelector.getCurrentTab();
        if (tab != null && tab.canGoBack()) tab.goBack();
    }

    void goForward() {
        Tab tab = mSelector.getCurrentTab();
        if (tab != null && tab.canGoForward()) tab.goForward();
    }

    /** The title row's reload, which is Stop while the page loads. */
    void reloadOrStop() {
        Tab tab = mSelector.getCurrentTab();
        if (tab == null) return;
        if (tab.isLoading()) {
            tab.stopLoading();
        } else {
            tab.reload();
        }
        updateSidebarToolbar();
    }

    /**
     * Brings the address up to type above the page; a slid-in sidebar slides out first, so it
     * doesn't cover the address and its suggestions.
     */
    void focusAddress() {
        SidebarEdge.slideOut(mActivity);
        if (mSidebarToolbar != null) mSidebarToolbar.focusAddress();
    }

    void showMenu(View anchor) {
        SidebarEdge.slideOut(mActivity);
        if (mSidebarToolbar != null) mSidebarToolbar.showMenu(anchor);
    }

    void showPageInfo() {
        SidebarEdge.slideOut(mActivity);
        if (mSidebarToolbar != null) mSidebarToolbar.showPageInfo();
    }

    /**
     * The address up empty for a new tab among the tabs shown, the space's or the incognito ones,
     * made only once its search picks something (docs/ux.md §10): the phone bar's ＋ and the page
     * panel's Incognito, and a tablet's ＋ and menu.
     */
    void openNewTabToType() {
        startNewTabSearch(mSelector.isIncognitoSelected());
        focusAddress();
    }

    /**
     * The tablet menu's New tab ({@code incognito} false) or New incognito tab: as ＋'s New tab,
     * in that kind of tabs. False where Chromium makes the tab: no shell, a phone, or no
     * incognito tab yet to search from.
     */
    public static boolean searchesForNewTab(Activity activity, boolean incognito) {
        LbPhoneShell shell = forActivity(activity);
        if (shell == null || shell.isPhone()) return false;
        if (incognito && shell.mSelector.getModel(/* incognito= */ true).getCount() == 0) {
            return false;
        }
        shell.mSelector.selectModel(incognito);
        shell.openNewTabToType();
        return true;
    }

    /**
     * A search for a new tab among the tabs shown ({@code incognito}'s): with no tab to search
     * from one is made; a shown new tab's search is its own; else the tab is made only once the
     * search picks something (NewTabSearch).
     */
    private void startNewTabSearch(boolean incognito) {
        if (mSelector.getCurrentTab() == null) {
            openNewTab(incognito);
        } else if (!isShownNewTabPage()) {
            NewTabSearch.start(mActivity);
        }
    }

    /** ＋'s New tab group: a new tab in a group of its own, among the tabs shown. */
    void openNewTabGroup() {
        openNewTab(mSelector.isIncognitoSelected());
        Tab tab = mSelector.getCurrentTab();
        if (tab != null) mSelector.getModel(tab.isIncognito()).createSingleTabGroup(tab);
        focusAddress();
    }

    /** ＋'s New space: the new-space dialog, as the spaces sheet's New space. */
    void showNewSpaceDialog() {
        SidebarEdge.slideOut(mActivity);
        NewSpaceDialog.show(
                mActivity, mDialogs, Profiles.list(), windowProfile(), this::createSpace);
    }

    /**
     * Peek's sheet span in {@code container}, {@code width} px wide (BottomSheetContent.LbSpan):
     * on a tablet, PageFrame.peekSpan over the page area within it; null, Chromium's, on a phone
     * or with no shell.
     */
    static int @Nullable [] peekSpan(View container, int width) {
        Activity activity = ContextUtils.activityFromContext(container.getContext());
        LbPhoneShell shell = activity == null ? null : forActivity(activity);
        if (shell == null || shell.isPhone()) return null;
        SidebarEdge edge = SidebarEdge.of(activity);
        int[] at = new int[2];
        container.getLocationInWindow(at);
        return PageFrame.peekSpan(edge == null ? 0 : edge.pageLeft(), at[0], width);
    }

    /**
     * Whether holding a link in {@code activity}'s window gives the phone's link menu, on a
     * tablet too (docs/ux.md §10, Tablets): wherever the shell is, rather than Chromium's popup.
     */
    public static boolean usesPhoneLinkMenu(Activity activity) {
        return forActivity(activity) != null;
    }

    /**
     * The tablet sidebar's group menu (Chromium's, with the group's name and colour) gets "Pin
     * Group" (docs/ux.md §6.1): its label, or null where Chromium's menu stays as it is (no
     * shell, a phone, whose home has its own group menu, or incognito).
     */
    public static @Nullable String pinGroupLabel(Context context, boolean incognito) {
        Activity activity = ContextUtils.activityFromContext(context);
        LbPhoneShell shell = activity == null ? null : forActivity(activity);
        if (shell == null || shell.isPhone() || incognito) return null;
        return activity.getString(R.string.lb_pin_group);
    }

    /**
     * Whether Chromium's group strip (the row of a group's tabs over the bar while one of them
     * shows) stays hidden in the window of {@code selector}: wherever the shell runs, as home
     * shows a space's groups (docs/ux.md §6.1).
     */
    public static boolean hidesGroupStrip(TabModelSelector selector) {
        for (LbPhoneShell shell : sShells.values()) {
            if (shell.mSelector == selector) return true;
        }
        return false;
    }

    /**
     * Whether {@code activity}'s tabs opened behind the page are told of by the shell's own
     * notice (BackgroundTabNotice), in place of Chromium's "Tab opened in background" toast.
     */
    public static boolean announcesBackgroundTabs(Activity activity) {
        return forActivity(activity) != null;
    }

    /** The menu id of the tablet group menu's "Pin Group". */
    public static int pinGroupMenuId() {
        return R.id.lb_menu_pin_group;
    }

    /**
     * Carries out the tablet group menu's item {@code menuId} on group {@code groupId}: true if it
     * was "Pin Group", which pins the group whole as home's does.
     */
    public static boolean onGroupMenuItem(Activity activity, int menuId, Token groupId) {
        LbPhoneShell shell = forActivity(activity);
        if (shell == null || menuId != R.id.lb_menu_pin_group) return false;
        for (TabInfo tab : shell.snapshot()) {
            if (!tab.pinned && tab.groupId.equals(groupId.toString())) {
                shell.onGroupMenu(tab, GroupMenu.Action.PIN, "");
                return true;
            }
        }
        return true;
    }

    /** The shell of {@code activity}'s window, if it has one. */
    static @Nullable LbPhoneShell forActivity(Activity activity) {
        return sShells.get(activity);
    }

    /**
     * Profile sync's shell: a profile from another device is made as New profile makes one, and
     * one deleted there goes as Settings › Profiles deletes one (never the first profile).
     */
    static final Sync.ProfilesShell PROFILES_SHELL =
            new Sync.ProfilesShell() {
                @Override
                public String createProfile(String name) {
                    return Profiles.create(name, profile -> {});
                }

                @Override
                public boolean deleteProfile(String dir) {
                    return LbPhoneShell.deleteProfile(dir);
                }
            };

    /** Send to device's shell: the window in front opens a page another device sent. */
    static final Sync.SentTabsShell SENT_TABS_SHELL =
            (from, url, title, spaceId, tabSyncId) -> {
                LbPhoneShell front = frontShell();
                if (front != null) front.openSentTab(from, url, title, spaceId, tabSyncId);
            };

    /**
     * The window in front: the one with focus, else one that has restored its tabs, else any;
     * never one that is going (its tab models destroyed, or handing over to another window).
     */
    static @Nullable LbPhoneShell frontShell() {
        LbPhoneShell restored = null;
        LbPhoneShell any = null;
        for (LbPhoneShell shell : sShells.values()) {
            if (shell.mModelsGone || shell.mHandingOver) continue;
            if (shell.mActivity.hasWindowFocus()) return shell;
            if (restored == null && shell.mRestored) restored = shell;
            if (any == null) any = shell;
        }
        return restored != null ? restored : any;
    }

    /** A page another device sent, waiting for its window to restore its tabs. */
    private static final class SentPage {
        final String from;
        final String url;
        final String title;
        final String spaceId;
        final String tabSyncId;

        SentPage(String from, String url, String title, String spaceId, String tabSyncId) {
            this.from = from;
            this.url = url;
            this.title = title;
            this.spaceId = spaceId;
            this.tabSyncId = tabSyncId;
        }
    }

    // Pages sent before the window restored its tabs: they open once it has (onRestored).
    private final List<SentPage> mSentWhileRestoring = new ArrayList<>();

    /** Opens the pages sent while the window restored its tabs, in {@code shell}. */
    private void openSentWhileRestoring(LbPhoneShell shell) {
        List<SentPage> pages = new ArrayList<>(mSentWhileRestoring);
        mSentWhileRestoring.clear();
        for (SentPage page : pages) {
            shell.openSentTab(page.from, page.url, page.title, page.spaceId, page.tabSyncId);
        }
    }

    /**
     * A page the device named {@code from} sent (docs/ux.md §15): if a tab of this device mirrors
     * the one it was sent from (sync id {@code tabSyncId}) and shows that page, only the "From
     * ‹device›" notice shows, bringing it up; otherwise it opens as a background today tab at the
     * end of space {@code spaceId} (the shown space, if this device doesn't have that one), asleep,
     * with the notice.
     */
    void openSentTab(String from, String url, String title, String spaceId, String tabSyncId) {
        if (!Sync.canSend(url)) return;
        if (!mRestored) {
            // Its space and tabs aren't known yet: what it wrote now, onRestored would overwrite.
            mSentWhileRestoring.add(new SentPage(from, url, title, spaceId, tabSyncId));
            return;
        }
        String syncId = tabSyncId;
        if (syncId.isEmpty() || !Sync.sentPageHasItsTab(mirrorUrl(syncId), url)) {
            TabInfo info = new TabInfo(-1, url, title, false);
            info.syncId = syncId = UUID.randomUUID().toString();
            String space = Sync.sentTabSpace(spaceId, mSpaceId);
            List<TabInfo> sent = new ArrayList<>();
            sent.add(info);
            LbPhoneShell owner = openIn(space);
            if (owner != null) {
                owner.createTabs(sent);
                owner.scheduleSave();
            } else {
                keepSentInSavedTabs(space, info);
            }
        }
        String shown = syncId;
        // The tab it opened in, or the sender's that tab took over (lb::SentNoticeTabs).
        BackgroundTabNotice.showSent(
                mActivity,
                from,
                () -> {
                    for (String id :
                            Sync.sentNoticeTabs(shown, tabSyncId, mirrorUrl(tabSyncId), url)) {
                        if (showTabWithSyncId(id)) return;
                    }
                });
    }

    /** Adds sent page {@code info} at the end of space {@code space}'s saved tabs, if any. */
    private static void keepSentInSavedTabs(String space, TabInfo info) {
        if (space.isEmpty()) return;
        List<TabInfo> sent = new ArrayList<>();
        sent.add(info);
        SpaceStore.moveTabsIn(space, SpaceTabs.toSaved(sent));
    }

    /**
     * The pages sent to a window that went before it restored its tabs, with no other window to
     * take them: each goes into the saved tabs of its space, else of the first profile's first
     * space (lb::SentTabSpace with no window), never dropped. One a tab here already mirrors and
     * shows needs nothing.
     */
    private static void keepSentWithoutWindow(List<SentPage> pages) {
        for (SentPage page : pages) {
            if (!page.tabSyncId.isEmpty()
                    && Sync.sentPageHasItsTab(mirrorUrl(page.tabSyncId), page.url)) {
                continue;
            }
            TabInfo info = new TabInfo(-1, page.url, page.title, false);
            info.syncId = UUID.randomUUID().toString();
            keepSentInSavedTabs(Sync.sentTabSpace(page.spaceId, ""), info);
        }
    }

    /**
     * The page the tab with sync id {@code syncId} shows, in any window or any space's saved tabs,
     * or null if no tab has it.
     */
    static @Nullable String mirrorUrl(String syncId) {
        for (LbPhoneShell shell : sShells.values()) {
            Tab tab = shell.liveTabWithSyncId(syncId);
            if (tab != null) return tab.getUrl().getSpec();
        }
        for (Space space : SpaceStore.spaces()) {
            for (SpaceStore.SavedTab tab : SpaceStore.tabs(space.id)) {
                if (tab.syncId.equals(syncId)) return tab.url;
            }
        }
        return null;
    }

    private @Nullable Tab liveTabWithSyncId(String syncId) {
        TabModel model = regularModel();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null && syncId.equals(extra(tab).syncId)) return tab;
        }
        return null;
    }

    /**
     * Brings up the tab with sync id {@code syncId} (a sent page's notice): in the window that
     * has it, or, when no window shows its space, in this one switched to that space. False when
     * no tab has that id.
     */
    boolean showTabWithSyncId(String syncId) {
        for (LbPhoneShell shell : sShells.values()) {
            Tab tab = shell.liveTabWithSyncId(syncId);
            if (tab == null) continue;
            if (shell != this) bringToFront(shell);
            shell.showAddedTab(tab);
            return true;
        }
        for (Space space : SpaceStore.spaces()) {
            for (SpaceStore.SavedTab saved : SpaceStore.tabs(space.id)) {
                if (!saved.syncId.equals(syncId)) continue;
                switchTo(space.id);
                Tab tab = liveTabWithSyncId(syncId);
                if (tab != null) showAddedTab(tab);
                return true;
            }
        }
        return false;
    }

    /**
     * Whether page {@code url} can be sent to another device: a web page, with sync on and
     * another device in the group (Send to device, docs/ux.md §15).
     */
    static boolean canSendPage(String url) {
        return Sync.canSend(url) && !Sync.sendTargets().isEmpty();
    }

    /**
     * Asks which device to send tab {@code tabId}'s page to (Send to device: the page panel's,
     * the hold menu's).
     */
    void chooseDeviceFor(int tabId) {
        Tab tab = regularModel().getTabById(tabId);
        List<Sync.SendTarget> targets = Sync.sendTargets();
        if (tab == null || targets.isEmpty()) return;
        List<String> names = new ArrayList<>();
        for (Sync.SendTarget target : targets) names.add(target.name);
        ChoicePrompt.show(
                mActivity,
                mDialogs,
                mActivity.getString(R.string.lb_send_to_device),
                names,
                index -> sendTo(tabId, targets.get(index).id));
    }

    /** Sends tab {@code tabId}'s page to the group's device {@code deviceId}. */
    void sendTo(int tabId, String deviceId) {
        Tab tab = regularModel().getTabById(tabId);
        if (tab == null) return;
        Sync.sendTab(
                deviceId,
                tab.getUrl().getSpec(),
                tab.getTitle(),
                mSpaceId,
                extra(tab).syncId);
    }

    /** Pinned tab sync's shell: every window of the app. */
    static final Sync.PinnedTabsShell PINNED_TABS_SHELL =
            new Sync.PinnedTabsShell() {
                @Override
                public void saveShownSpaces() {
                    for (LbPhoneShell shell : new ArrayList<>(sShells.values())) shell.saveNow();
                    // Sync saves the spaces' tabs next, also of those no window shows: one may
                    // have closed on another device.
                    deletePreviewsLater();
                }

                @Override
                public void showSyncedTabs(String spaceId) {
                    for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
                        if (shell.mSpaceId.equals(spaceId)) shell.showSyncedTabs();
                    }
                }

                @Override
                public void followSpace(String spaceId, String newId) {
                    for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
                        shell.followSpace(spaceId, newId);
                    }
                    RemadeWindows.followSpace(spaceId, newId);
                }
            };

    /**
     * Space {@code id} took the id {@code newId} (it met another device's space, lb/browser/sync/
     * space_sync.h): a window showing it shows it under the new id, its tabs unchanged.
     */
    void followSpace(String id, String newId) {
        if (!mSpaceId.equals(id)) return;
        mSpaceId = newId;
        PrefService prefs = profilePrefs();
        if (prefs != null) prefs.setString(ACTIVE_SPACE_PREF, mSpaceId);
    }

    /**
     * Sync changed the saved tabs of the shown space: the window's tabs become those (docs/ux.md
     * §15). One pinned or unpinned moves; then the pinned tabs take their order, a new one asleep
     * at its link, and the today tabs and groups theirs, a new tab asleep at its address and one
     * gone closed. What stays on this device (the page a tab shows, whether it sleeps, a group
     * collapsed) stays, and a tab keeps the later of its own last use and the record's. A blank
     * tab, or one without its sync id yet, isn't synced and stays.
     */
    void showSyncedTabs() {
        if (!mRestored || mModelsGone || mSwitching) return;
        takeSyncedTabs(SpaceStore.tabs(mSpaceId));
        saveNow();
    }

    /** {@link #showSyncedTabs} from the space's saved tabs {@code records}, unsaved. */
    private void takeSyncedTabs(List<SpaceStore.SavedTab> records) {
        Map<String, Boolean> pinned = new HashMap<>();
        for (SpaceStore.SavedTab tab : records) {
            if (!tab.syncId.isEmpty()) pinned.put(tab.syncId, tab.pinned);
        }
        TabModel model = regularModel();
        List<Tab> tabs = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null) tabs.add(tab);
        }
        mSwitching = true;
        try {
            // One pinned or unpinned on another device is still this tab: it moves, as it is.
            for (Tab tab : tabs) {
                Boolean pin = pinned.get(extra(tab).syncId);
                if (pin == null || pin == tab.getIsPinned()) continue;
                if (pin) {
                    model.pinTab(tab.getId(), /* showUngroupDialog= */ false);
                } else {
                    model.unpinTab(tab.getId());
                }
            }
        } finally {
            mSwitching = false;
        }
        takeSyncedPinnedTabs(records);
        takeSyncedTodayTabs(records);
    }

    /** Closes {@code closing}, which sync closed; a new tab opens first if they are all. */
    private void closeForSync(List<Tab> closing) {
        if (closing.isEmpty()) return;
        TabModel model = regularModel();
        if (closing.size() == model.getCount()) {
            model.getTabCreator()
                    .createNewTab(
                            new LoadUrlParams("chrome-native://newtab/"),
                            TabLaunchType.FROM_CHROME_UI,
                            null);
        }
        model.getTabRemover()
                .forceCloseTabs(
                        TabClosureParams.closeTabs(closing)
                                .allowUndo(false)
                                .saveToTabRestoreService(false)
                                .build());
    }

    /** {@link #takeSyncedTabs}' pinned tabs. */
    private void takeSyncedPinnedTabs(List<SpaceStore.SavedTab> records) {
        TabModel model = regularModel();
        List<SpaceStore.SavedTab> wanted = new ArrayList<>();
        for (SpaceStore.SavedTab tab : records) {
            if (tab.pinned) wanted.add(tab);
        }
        // By their sync ids, then their links: a link edited elsewhere keeps the tab.
        List<Tab> live = pinnedTabs();
        String[] liveIds = new String[live.size()];
        String[] liveLinks = new String[live.size()];
        for (int i = 0; i < liveLinks.length; i++) {
            Tab tab = live.get(i);
            liveIds[i] = extra(tab).syncId;
            liveLinks[i] = SpaceTabs.pinnedLink(tab.getUrl().getSpec(), extra(tab).custom);
        }
        String[] wantedIds = new String[wanted.size()];
        String[] wantedLinks = new String[wanted.size()];
        for (int i = 0; i < wantedLinks.length; i++) {
            wantedIds[i] = wanted.get(i).syncId;
            wantedLinks[i] = SpaceTabs.pinnedLink(wanted.get(i));
        }
        int[] match = Sync.matchSyncedTabs(liveIds, liveLinks, wantedIds, wantedLinks);
        mSwitching = true;
        try {
            // New tabs first, so the window never runs out of tabs.
            List<SpaceStore.SavedTab> toAdd = new ArrayList<>();
            for (int i = 0; i < wanted.size(); i++) {
                if (match[i] < 0) toAdd.add(wanted.get(i));
            }
            List<TabInfo> adding = SpaceTabs.fromSaved(toAdd);
            for (TabInfo info : adding) info.active = false;
            List<Tab> added = createTabs(adding);
            List<Tab> slots = new ArrayList<>();
            List<SpaceStore.SavedTab> wantedOf = new ArrayList<>();
            int nextAdded = 0;
            for (int i = 0; i < wanted.size(); i++) {
                Tab tab =
                        match[i] >= 0
                                ? live.get(match[i])
                                : nextAdded < added.size() ? added.get(nextAdded++) : null;
                if (tab == null) continue;
                slots.add(tab);
                wantedOf.add(wanted.get(i));
            }
            List<Tab> closing = new ArrayList<>();
            for (int i : SpaceTabs.closedBySync(live.size(), match)) closing.add(live.get(i));
            closeForSync(closing);
            // In the synced order, with the synced names, links and groups.
            for (int i = 0; i < slots.size(); i++) {
                Tab tab = slots.get(i);
                if (model.indexOf(tab) != i) moveTabTo(tab, i);
                SpaceStore.SavedTab record = wantedOf.get(i);
                TabExtra extra = extra(tab);
                extra.custom =
                        new TabNames.Custom(
                                record.name,
                                record.pinnedUrl,
                                record.wakesAtLink,
                                record.pinnedTitle);
                extra.syncId = record.syncId;
                extra.pinnedGroupId = record.groupId;
                extra.pinnedGroupTitle = record.groupTitle;
                extra.pinnedGroupColor = record.groupColor;
                extra.pinnedGroupCollapsed = record.groupCollapsed;
            }
            normalizePinnedGroups();
        } finally {
            mSwitching = false;
        }
    }

    /**
     * Gives each tab without a sync id, or with an earlier tab's (a copy), a new one, before the
     * space is saved: sync knows the tab by it, and TabPreviews its picture, whatever page it
     * shows. A blank tab isn't saved, and gets none.
     */
    private void giveTabsSyncIds() {
        TabModel model = regularModel();
        List<Tab> tabs = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null && !SpaceStore.isBlankUrl(tab.getUrl().getSpec())) tabs.add(tab);
        }
        if (tabs.isEmpty()) return;
        String[] ids = new String[tabs.size()];
        for (int i = 0; i < ids.length; i++) ids[i] = extra(tabs.get(i)).syncId;
        boolean[] needs = SpaceStore.needsNewSyncIds(ids);
        for (int i = 0; i < ids.length && i < needs.length; i++) {
            if (needs[i]) extra(tabs.get(i)).syncId = UUID.randomUUID().toString();
        }
    }

    /** Whether a window of the app has a tab group with id {@code id}. */
    private static boolean groupIdInUse(Token id) {
        for (LbPhoneShell shell : sShells.values()) {
            if (!shell.mModelsGone && shell.regularModel().getAllTabGroupIds().contains(id)) {
                return true;
            }
        }
        return false;
    }

    /** {@link #takeSyncedTabs}' today tabs. */
    private void takeSyncedTodayTabs(List<SpaceStore.SavedTab> records) {
        TabModel model = regularModel();
        List<SpaceStore.SavedTab> wanted = new ArrayList<>();
        for (SpaceStore.SavedTab tab : records) {
            if (!tab.pinned && !tab.syncId.isEmpty()) wanted.add(tab);
        }
        // By the ids sync knows them by: whatever page a tab shows, it is the same tab. One that no
        // synced tab is by id (none yet, or one sync replaced as the tab took over a record) is a
        // free synced tab on its address, if there is one, and takes its id. A blank tab is synced
        // only if it has an id (it went to a blank page), and stays.
        List<Tab> live = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null
                    && !tab.getIsPinned()
                    && (!extra(tab).syncId.isEmpty()
                            || !SpaceStore.isBlankUrl(tab.getUrl().getSpec()))) {
                live.add(tab);
            }
        }
        String[] liveIds = new String[live.size()];
        String[] liveLinks = new String[live.size()];
        for (int i = 0; i < live.size(); i++) {
            liveIds[i] = extra(live.get(i)).syncId;
            liveLinks[i] = live.get(i).getUrl().getSpec();
        }
        String[] wantedIds = new String[wanted.size()];
        String[] wantedLinks = new String[wanted.size()];
        for (int i = 0; i < wanted.size(); i++) {
            wantedIds[i] = wanted.get(i).syncId;
            wantedLinks[i] = wanted.get(i).url;
        }
        int[] match = Sync.matchSyncedTabs(liveIds, liveLinks, wantedIds, wantedLinks);
        mSwitching = true;
        try {
            // New tabs first, so the window never runs out of tabs: asleep, in no group yet.
            List<SpaceStore.SavedTab> toAdd = new ArrayList<>();
            for (int i = 0; i < wanted.size(); i++) {
                if (match[i] < 0) toAdd.add(wanted.get(i));
            }
            List<TabInfo> adding = SpaceTabs.fromSaved(toAdd);
            for (TabInfo info : adding) {
                info.active = false;
                info.groupId = "";
            }
            List<Tab> added = createTabs(adding);
            // Each synced tab here, in order, with the record it is.
            List<Tab> slots = new ArrayList<>();
            List<SpaceStore.SavedTab> wantedOf = new ArrayList<>();
            int nextAdded = 0;
            for (int i = 0; i < wanted.size(); i++) {
                Tab tab =
                        match[i] >= 0
                                ? live.get(match[i])
                                : nextAdded < added.size() ? added.get(nextAdded++) : null;
                if (tab == null) continue;
                slots.add(tab);
                wantedOf.add(wanted.get(i));
            }
            List<Tab> closing = new ArrayList<>();
            // One with an id that no record has was closed elsewhere.
            for (int i : SpaceTabs.closedBySync(live.size(), match)) {
                if (SpaceStore.isBlankUrl(liveLinks[i])) {
                    extra(live.get(i)).syncId = "";  // a tab of its own now
                } else if (!liveIds[i].isEmpty()) {
                    closing.add(live.get(i));
                }
            }
            closeForSync(closing);
            // Groups: a tab in another group than its record's leaves it first, then each synced
            // group takes its tabs. A group keeps its id on every device, as long as no other
            // window of the app has a group with it; while one does, its tabs stay in none.
            List<Tab> leaving = new ArrayList<>();
            for (int k = 0; k < slots.size(); k++) {
                Token group = slots.get(k).getTabGroupId();
                if (group != null && !group.toString().equals(wantedOf.get(k).groupId)) {
                    leaving.add(slots.get(k));
                }
            }
            if (!leaving.isEmpty()) {
                model.getTabUngrouper()
                        .ungroupTabs(leaving, /* trailing= */ true, /* allowDialog= */ false);
            }
            Map<String, List<Tab>> members = new LinkedHashMap<>();
            Map<String, SpaceStore.SavedTab> firstOf = new HashMap<>();
            // How each group the sync changes was collapsed here, for Sync.syncedGroupCollapsed:
            // null for one new here. Chromium expands a group as a tab joins it.
            Map<Token, @Nullable Boolean> collapsedBefore = new HashMap<>();
            for (int k = 0; k < slots.size(); k++) {
                SpaceStore.SavedTab record = wantedOf.get(k);
                if (record.groupId.isEmpty()) continue;
                firstOf.putIfAbsent(record.groupId, record);
                members.computeIfAbsent(record.groupId, key -> new ArrayList<>()).add(slots.get(k));
            }
            for (Map.Entry<String, List<Tab>> entry : members.entrySet()) {
                Token token = SpaceTabs.groupToken(entry.getKey());
                if (token == null) continue;
                boolean here = model.getAllTabGroupIds().contains(token);
                if (!here && groupIdInUse(token)) continue;
                List<Tab> joining = new ArrayList<>();
                for (Tab tab : entry.getValue()) {
                    if (!token.equals(tab.getTabGroupId())) joining.add(tab);
                }
                if (joining.isEmpty()) continue;
                if (here) {
                    collapsedBefore.put(token, model.getTabGroupCollapsed(token));
                    model.mergeListOfTabsToExistingGroup(
                            joining, token, null, TabGroupMergeNotificationType.DONT_NOTIFY);
                } else {
                    collapsedBefore.put(token, null);
                    model.createTabGroupForTabGroupSync(joining, token);
                }
            }
            // In the synced order, after the pinned tabs, a group at a time: everything before
            // `pos` is in place, so each move goes left, to the edge between two tabs or groups.
            int pos = 0;
            while (pos < model.getCount() && model.getTabAt(pos).getIsPinned()) pos++;
            Set<Token> placed = new HashSet<>();
            for (int k = 0; k < slots.size(); k++) {
                Tab tab = slots.get(k);
                if (model.indexOf(tab) < 0) continue;
                Token group = tab.getTabGroupId();
                if (group == null) {
                    if (model.indexOf(tab) != pos) moveTabTo(tab, pos);
                    pos++;
                    continue;
                }
                if (!placed.add(group)) continue;
                if (firstIndexOfGroup(group) != pos) moveGroupTo(group, pos);
                int inGroup = pos;
                for (int j = k; j < slots.size(); j++) {
                    Tab member = slots.get(j);
                    if (!group.equals(member.getTabGroupId())) continue;
                    if (model.indexOf(member) != inGroup) moveTabTo(member, inGroup);
                    inGroup++;
                }
                pos += tabsInGroup(group);
            }
            // Names, when the tab was last used, and the groups' names and colours.
            for (int k = 0; k < slots.size(); k++) {
                Tab tab = slots.get(k);
                SpaceStore.SavedTab record = wantedOf.get(k);
                TabExtra extra = extra(tab);
                extra.custom =
                        new TabNames.Custom(
                                record.name,
                                record.pinnedUrl,
                                record.wakesAtLink,
                                record.pinnedTitle);
                extra.syncId = record.syncId;
                extra.lastUsedMs = Math.max(lastUsedMs(tab), record.lastUsedMs);
            }
            // Whether a group the sync made or joined is collapsed goes by the tab Chromium shows now
            // that the sync's closes have picked another.
            Tab shown = shownTab();
            for (Map.Entry<String, SpaceStore.SavedTab> entry : firstOf.entrySet()) {
                Token token = SpaceTabs.groupToken(entry.getKey());
                if (token == null || !model.getAllTabGroupIds().contains(token)) continue;
                model.setTabGroupTitle(token, entry.getValue().groupTitle);
                model.setTabGroupColor(token, entry.getValue().groupColor);
                if (collapsedBefore.containsKey(token)) {
                    boolean holdsShown = shown != null && token.equals(shown.getTabGroupId());
                    model.setTabGroupCollapsed(
                            token,
                            Sync.syncedGroupCollapsed(collapsedBefore.get(token), holdsShown));
                }
            }
        } finally {
            mSwitching = false;
        }
    }

    /** The index of the first tab of group {@code group}, or -1. */
    private int firstIndexOfGroup(Token group) {
        TabModel model = regularModel();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null && group.equals(tab.getTabGroupId())) return i;
        }
        return -1;
    }

    /** How many tabs group {@code group} has. */
    private int tabsInGroup(Token group) {
        TabModel model = regularModel();
        int count = 0;
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null && group.equals(tab.getTabGroupId())) count++;
        }
        return count;
    }

    /** Moves group {@code group} to start at index {@code index}, as the shell's own arranging. */
    private void moveGroupTo(Token group, int index) {
        mArranging = true;
        try {
            regularModel().moveGroupToIndex(group, index);
        } finally {
            mArranging = false;
        }
    }

    /** Opens the spaces sheet (the tablet sidebar's header does). */
    void showSpacesSheet() {
        // A slid-in sidebar slides out first, so it doesn't cover the sheet.
        SidebarEdge.slideOut(mActivity);
        showSpaces();
    }

    // ------------------------------------------------------------------ tabs

    TabExtra extra(Tab tab) {
        TabExtra extra = mExtras.get(tab.getId());
        if (extra == null) {
            extra = new TabExtra();
            mExtras.put(tab.getId(), extra);
        }
        return extra;
    }

    private void observe(Tab tab) {
        if (mObservedTabs.add(tab)) tab.addObserver(mTabObserver);
    }

    private void unobserve(Tab tab) {
        if (mObservedTabs.remove(tab)) tab.removeObserver(mTabObserver);
    }

    /** Drops what the shell keeps for a tab leaving the window; returns its extras, if any. */
    private @Nullable TabExtra forget(Tab tab) {
        unobserve(tab);
        return mExtras.remove(tab.getId());
    }

    /** The pinned tabs, in order. */
    private List<Tab> pinnedTabs() {
        TabModel model = regularModel();
        List<Tab> pinned = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null && tab.getIsPinned()) pinned.add(tab);
        }
        return pinned;
    }

    /**
     * Makes the pinned groups whole (lb-core's normalize): a group's tabs side by side, a split
     * run a group of its own, so each group has one header.
     */
    void normalizePinnedGroups() {
        List<Tab> pinned = pinnedTabs();
        String[] groups = new String[pinned.size()];
        for (int i = 0; i < groups.length; i++) groups[i] = extra(pinned.get(i)).pinnedGroupId;
        String[] whole = PinnedGroups.normalize(groups);
        for (int i = 0; i < groups.length && i < whole.length; i++) {
            extra(pinned.get(i)).pinnedGroupId = whole[i];
        }
    }

    /** A pinned tab was dragged: it joins or leaves a group by where it lands (lb-core's rule). */
    private void pinnedTabMoved(Tab tab) {
        List<Tab> pinned = pinnedTabs();
        int at = pinned.indexOf(tab);
        if (at < 0) return;
        TabExtra mine = extra(tab);
        String before = at > 0 ? extra(pinned.get(at - 1)).pinnedGroupId : "";
        String after = at + 1 < pinned.size() ? extra(pinned.get(at + 1)).pinnedGroupId : "";
        boolean ownHasOthers = false;
        for (Tab other : pinned) {
            if (other != tab && !mine.pinnedGroupId.isEmpty()
                    && extra(other).pinnedGroupId.equals(mine.pinnedGroupId)) {
                ownHasOthers = true;
            }
        }
        String group = PinnedGroups.groupAfterMove(mine.pinnedGroupId, before, after, ownHasOthers);
        if (!group.equals(mine.pinnedGroupId)) joinPinnedGroup(tab, group);
        normalizePinnedGroups();
    }

    /** Puts pinned {@code tab} in pinned group {@code group} ("" for none), taking its look. */
    private void joinPinnedGroup(Tab tab, String group) {
        TabExtra mine = extra(tab);
        mine.pinnedGroupId = group;
        for (Tab other : pinnedTabs()) {
            TabExtra theirs = extra(other);
            if (other != tab && !group.isEmpty() && theirs.pinnedGroupId.equals(group)) {
                mine.pinnedGroupTitle = theirs.pinnedGroupTitle;
                mine.pinnedGroupColor = theirs.pinnedGroupColor;
                mine.pinnedGroupCollapsed = theirs.pinnedGroupCollapsed;
                return;
            }
        }
    }

    /**
     * Takes from the user's close of {@code params}' tabs the pinned ones that go to sleep instead
     * (PinnedClose); any others close as usual. Returns false when there is none to take.
     */
    private boolean handleClose(TabClosureParams params, boolean allowDialog) {
        if (!allowDialog || params.isAllTabs || params.tabs == null) return false;
        List<Tab> sleeping = new ArrayList<>();
        List<Tab> others = new ArrayList<>();
        for (Tab tab : params.tabs) {
            boolean closes = mSleeper.outcomeOf(tab) == CloseOutcome.CLOSE;
            (closes ? others : sleeping).add(tab);
        }
        if (sleeping.isEmpty()) return false;
        TabModel model = regularModel();
        // The others first: Chromium then picks what to show, and that may be one going to sleep.
        if (!others.isEmpty()) {
            model.getTabRemover().closeTabs(params.toBuilder(others).build(), allowDialog);
        }
        // Several selected tabs closed together (a tablet's): none stays selected.
        if (params.tabs.size() > 1) model.clearMultiSelection(/* notifyObservers= */ true);
        sleepClosed(sleeping, () -> {});
        return true;
    }

    /**
     * Puts {@code tabs}, pinned and closed by the user together, to sleep (PinnedSleeper): at once,
     * or, with pages to ask first, once those have answered. Then {@code left} runs, unless the
     * user stayed on one of them: its tab is shown, as Chromium shows a tab to ask its page.
     */
    private void sleepClosed(List<Tab> tabs, Runnable left) {
        boolean done =
                mSleeper.close(
                        tabs,
                        allLeft -> {
                            if (mModelsGone) return;
                            if (allLeft && mLeftToAsk != null) mLeftToAsk.run();
                            mLeftToAsk = null;
                            // Another window's home may list the tabs too.
                            refreshHomes();
                            if (allLeft) left.run();
                        });
        if (done) left.run();
    }

    /** {@code tab} as PinnedClose sees it closing, or null if it isn't one of the regular tabs. */
    private @Nullable TabInfo closing(Tab tab) {
        if (mModelsGone || regularModel().indexOf(tab) < 0) return null;
        TabInfo info = info(tab, /* active= */ false);
        WebContents page = tab.getIsPinned() ? tab.getWebContents() : null;
        if (page != null) {
            int input = TabRules.pageInput(page);
            info.asksBeforeLeaving = (input & TabRules.ASKS_BEFORE_LEAVING) != 0;
            info.hadUserEdits = (input & TabRules.HAD_USER_EDITS) != 0;
        }
        return info;
    }

    /** Puts awake pinned {@code tabs} to sleep, showing another first if one of them is shown. */
    private void putToSleep(List<Tab> tabs) {
        Tab shown = shownTab();
        if (shown != null && tabs.contains(shown)) keepIncognito(() -> showInsteadOf(tabs));
        for (Tab tab : tabs) {
            TabExtra extra = extra(tab);
            extra.custom = TabNames.afterPinnedSleep(extra.custom, tab.getUrl().getSpec());
            extra.asleep = true;
            tab.discard();
        }
        scheduleSave();
    }

    /**
     * Shows a tab instead of the shown one, which goes to sleep with the others of {@code tabs}
     * (tabToShowInstead).
     */
    private void showInsteadOf(List<Tab> tabs) {
        Tab next = tabToShowInstead(tabs);
        if (next != null) {
            showInsteadOfShown(next);
            return;
        }
        noteShownTabClosing();
        // Nothing else to show: a new tab, as the sidebar opens one.
        regularModel()
                .getTabCreator()
                .createNewTab(
                        new LoadUrlParams("chrome-native://newtab/"),
                        TabLaunchType.FROM_CHROME_UI,
                        null);
    }

    /** Shows {@code next} instead of the shown tab, as if that closed: home stays (noteClosing). */
    private void showInsteadOfShown(Tab next) {
        noteShownTabClosing();
        TabModel model = regularModel();
        model.setIndex(model.indexOf(next), TabSelectionType.FROM_USER);
    }

    /**
     * The regular tab to show once {@code tabs} are gone or asleep, but for one whose close still
     * waits for an answer, which may sleep any moment; null if there is none.
     */
    private @Nullable Tab tabToShowInstead(List<Tab> tabs) {
        TabModel model = regularModel();
        List<TabInfo> others = new ArrayList<>();
        List<Tab> otherTabs = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab other = model.getTabAt(i);
            if (other == null || tabs.contains(other) || mSleeper.isLeaving(other)) continue;
            others.add(info(other, false));
            otherTabs.add(other);
        }
        // When each was last shown, as Chromium keeps it (across restarts too).
        long[] lastShown = new long[otherTabs.size()];
        for (int i = 0; i < lastShown.length; i++) {
            lastShown[i] = Math.max(0, otherTabs.get(i).getTimestampMillis());
        }
        int show = PinnedClose.tabToShow(others, lastShown);
        return show >= 0 && show < otherTabs.size() ? otherTabs.get(show) : null;
    }

    /** Closes regular {@code tab} for good, asking nothing. */
    private void closeForGood(Tab tab) {
        TabClosureParams.Builder params = TabClosureParams.closeTab(tab).allowUndo(false);
        keepIncognito(
                () -> {
                    if (mSelector.isIncognitoSelected()) showBehindIncognito(tab, params);
                    regularModel()
                            .getTabRemover()
                            .closeTabs(params.build(), /* allowDialog= */ false);
                });
    }

    /**
     * Keeps the regular tab shown last, under the incognito tabs, as {@code closing} closes, or
     * shows another if that is the one: Chromium would take the first, whichever one closes. That
     * one loads only with no incognito tab open, so with some, none is shown that would load, nor
     * while a search for a new one is typed, which ends as a tab is shown.
     */
    private void showBehindIncognito(Tab closing, TabClosureParams.Builder params) {
        if (shownTab() != closing) {
            params.recommendedNextTab(shownTab());
            return;
        }
        Tab next = tabToShowInstead(List.of(closing));
        if (next == null) return;
        boolean loads = info(next, false).asleep || info(closing, false).asleep;
        boolean open = mSelector.getModel(/* incognito= */ true).getCount() > 0;
        if (open && (loads || NewTabSearch.isOn(mActivity))) return;
        showInsteadOfShown(next);
    }

    /**
     * Runs {@code close}, which may show another regular tab instead of the one shown last: the
     * incognito tabs, or home's page of them, stay on screen if they are.
     */
    private void keepIncognito(Runnable close) {
        boolean incognito = mSelector.isIncognitoSelected();
        boolean page = incognitoPageIsShown();
        close.run();
        if (incognito) showIncognitoAgain(page);
    }

    /** Shows the incognito tabs after a regular one took their place, or home's page of them. */
    private void showIncognitoAgain(boolean page) {
        if (mSelector.isIncognitoSelected()) return;
        if (page) {
            openIncognitoTabs();
        } else if (mSelector.getModel(/* incognito= */ true).getCount() > 0) {
            selectModelUnderHome(/* incognito= */ true);
        }
    }

    private boolean incognitoPageIsShown() {
        return mAllTabs != null && mAllTabs.isShown() && mAllTabs.isIncognito();
    }

    /**
     * Notes that the regular tabs take the place of the incognito ones, which home isn't switching
     * (selectModelUnderHome): Chromium selects them first, then the tab it shows, in the same task,
     * and the note ends with that.
     */
    private void noteIncognitoLeft() {
        if (mSelector.isIncognitoSelected() || mHomeSwitchingModels) return;
        boolean page = incognitoPageIsShown();
        mIncognitoLeft = () -> showIncognitoAgain(page);
        mHandler.post(() -> mIncognitoLeft = null);
    }

    /** Notes what a pinned tab took the place of as it was shown for its page's question. */
    private void noteLeftToAsk(boolean homeWent) {
        if (mIncognitoLeft != null) {
            mLeftToAsk = mIncognitoLeft;
        } else if (homeWent) {
            mLeftToAsk = this::openAllTabs;
        }
    }

    /**
     * Ctrl+W on a shown pinned tab closes it, and those selected with it, as its ✕ does: a pinned
     * tab only goes to sleep, so Chromium's second press to confirm isn't needed. Returns false
     * when no pinned tab is shown.
     */
    private boolean closeShownPinnedTab() {
        Tab shown = mSelector.getCurrentTab();
        if (shown == null || shown.isIncognito() || !shown.getIsPinned()) return false;
        TabModel model = regularModel();
        model.getTabRemover()
                .closeTabs(
                        TabClosureParams.closeTabs(model.getOrderedMultiSelectedTabs())
                                .allowUndo(false)
                                .tabClosingSource(TabClosingSource.KEYBOARD_SHORTCUT)
                                .build(),
                        /* allowDialog= */ true);
        return true;
    }

    // ------------------------------------------------------------------ views

    /**
     * Home (Home, AllTabsView): Chromium's tab switcher shows it over the page, or as a blank new
     * tab's own if that is the tab shown.
     */
    private void openAllTabs() {
        if (mAllTabs == null) mAllTabs = newHome();
        mAllTabs.show(
                Home.showsFor(isPhone(), mSelector.isIncognitoSelected(), isShownNewTabPage()));
        // The page just left is the one whose preview is most likely out of date.
        capturePreview();
    }

    private boolean homeIsShown() {
        return mAllTabs != null && mAllTabs.isShown();
    }

    /** The shown tab's preview is taken in a while, once its page has drawn. */
    private void capturePreviewSoon() {
        mHandler.removeCallbacks(mCaptureShown);
        mHandler.postDelayed(mCaptureShown, PREVIEW_DELAY_MS);
    }

    /**
     * What is opening may show another tab or space, and a tab that is hidden or closed can't be
     * captured any more: its preview is taken now. Home, if it is up, took it as it opened.
     */
    private void captureBeforeLeaving() {
        if (!homeIsShown()) captureUnlessListedBeside();
    }

    /**
     * Pictures of pages are for home's cards: while a tablet's sidebar lists the tabs, which shows
     * none, only home opening takes one.
     */
    private void captureUnlessListedBeside() {
        SidebarSpaces sidebar = SidebarSpaces.of(mActivity);
        if (sidebar == null || !sidebar.isShown()) capturePreview();
    }

    /**
     * Captures the shown tab's preview (TabPreviews); home, where it is up, shows it. An incognito
     * tab has none, nor does a blank one, and a tab that shows no page of its own right now (still
     * blank, an error) keeps the one it has.
     */
    void capturePreview() {
        Tab tab = mSelector.getCurrentTab();
        TabContentManager previews = mPreviews.get();
        if (!mRestored || tab == null || previews == null || tab.isIncognitoBranded()) return;
        String url = drawnPage(tab);
        if (url.isEmpty() || SpaceStore.isBlankUrl(url)) return;
        // A tab just opened has no id of its own until the space is saved.
        giveTabsSyncIds();
        String id = extra(tab).syncId;
        String site = TabNames.siteOf(url);
        int deletions = TabPreviews.get().deletions();
        previews.cacheTabThumbnailWithCallback(
                tab,
                /* returnBitmap= */ true,
                bitmap -> {
                    // It may have taken seconds. The tab closed meanwhile, and its preview with
                    // it; browsing data was deleted; or the tab went on to another site, and
                    // which of the two the picture is of can't be told.
                    if (bitmap == null
                            || tab.isDestroyed()
                            || deletions != TabPreviews.get().deletions()
                            || !site.equals(TabNames.siteOf(drawnPage(tab)))) {
                        return;
                    }
                    TabPreviews.get().put(id, site, bitmap);
                    refreshHomes();
                });
    }

    /**
     * The address of the page {@code tab} has drawn; empty if it shows none: it isn't loaded or
     * hasn't drawn yet, or shows an error or that the page crashed. Not the tab's own address,
     * which is that of a page typed in as soon as it starts loading, the last one still drawn.
     */
    private static String drawnPage(Tab tab) {
        WebContents contents = tab.getWebContents();
        if (contents == null || tab.isShowingCustomView() || tab.isShowingErrorPage()) return "";
        // Chromium's own pages (its bookmarks, say) are views, there at once.
        if (!tab.isNativePage() && !TabRules.hasPainted(contents)) return "";
        return contents.getLastCommittedUrl().getSpec();
    }

    /**
     * The incognito tabs' page (the spaces sheet's 🕶): home shows them, over Chromium's incognito
     * tabs, so the bar's tab count, address and space button are theirs, not the space's. With
     * none open, it says nothing is saved and offers a new incognito tab.
     */
    void openIncognitoTabs() {
        if (mAllTabs == null) mAllTabs = newHome();
        mAllTabs.show(/* forNewTab= */ false, /* incognito= */ true);
        selectModelUnderHome(/* incognito= */ true);
    }

    /**
     * Selects Chromium's incognito or regular tabs for home's page of them: Chromium tells of the
     * switch and then selects that model's shown tab again, and neither takes home away.
     */
    private void selectModelUnderHome(boolean incognito) {
        boolean before = mHomeSwitchingModels;
        mHomeSwitchingModels = true;
        try {
            mSelector.selectModel(incognito);
        } finally {
            mHomeSwitchingModels = before;
        }
    }

    void onAllTabsDismissed() {
        mAllTabs = null;
        // The incognito tabs' page went with none open: the space's tabs show again.
        if (Home.leavesIncognito(
                mSelector.isIncognitoSelected(),
                mSelector.getModel(/* incognito= */ true).getCount())) {
            mSelector.selectModel(/* incognito= */ false);
        }
    }

    /** Whether home is up: a new one may show as the last goes (leaving the incognito tabs). */
    boolean hasHome() {
        return mAllTabs != null;
    }

    /** Chromium's frame around the page, told by home itself (home-covers-page.patch). */
    public interface PageHolder {
        /** Home came over the page or went ({@link #homeCoversPage}). */
        void onHomeCoverChanged();
    }

    private @Nullable View pageHolder() {
        return mActivity.findViewById(chromiumId("compositor_view_holder"));
    }

    /** Home came over the page or went. */
    void homeCoverChanged() {
        if (pageHolder() instanceof PageHolder holder) holder.onHomeCoverChanged();
    }

    /** Told while home covers the page (AllTabsView.coverPage). */
    @Nullable TabObscuringHandler obscuring() {
        return mObscuring;
    }

    /**
     * Gives the shown page the keyboard, as home leaves with it; Chromium's frame around the page
     * where the page isn't in the window yet, and Chromium then gives it to the page.
     */
    void focusPage() {
        Tab tab = mSelector.getCurrentTab();
        View page = tab == null ? null : tab.getView();
        if (page != null && page.isAttachedToWindow() && page.requestFocus()) return;
        View frame = pageHolder();
        if (frame == null) return;
        // Around a page it takes none, but nor does this page: the address would get it.
        frame.setFocusableInTouchMode(true);
        frame.requestFocus();
    }

    @Nullable AllTabsView homeForTesting() {
        return mAllTabs;
    }

    /**
     * A new home, out of the way if a bottom sheet is already open or the address is being typed
     * in: the listeners above only tell a home that exists when it changes.
     */
    private AllTabsView newHome() {
        AllTabsView home = new AllTabsView(mActivity, this);
        home.setSheetOpen(mSheets.isSheetOpen());
        home.setTyping(isAddress(mActivity.getCurrentFocus()));
        return home;
    }

    /**
     * Home for what is shown (Home): a new tab's own, in place of Chromium's new tab page; a new
     * tab's home goes once its page loads something; and any home goes when another tab is shown
     * ({@code shownTabChanged}) that isn't a new tab, unless the shown one closed and the next took
     * its place (Home.staysWhenShownTabChanges).
     */
    private void updateHome(boolean shownTabChanged) {
        updateHome(shownTabChanged, /* modelSwitched= */ false);
    }

    private void updateHome(boolean shownTabChanged, boolean modelSwitched) {
        if (!mRestored) return;
        boolean forShown =
                Home.showsFor(isPhone(), mSelector.isIncognitoSelected(), isShownNewTabPage());
        if (forShown) {
            if (mAllTabs == null) mAllTabs = newHome();
            if (!mAllTabs.isForNewTab()) mAllTabs.show(/* forNewTab= */ true);
        } else if (mAllTabs != null
                && mAllTabs.isShown()
                && shownTabChanged
                && Home.staysWhenShownTabChanges(
                        forShown,
                        mShownTabClosing,
                        mAllTabs.isIncognito() == mSelector.isIncognitoSelected(),
                        modelSwitched || mHomeSwitchingModels)) {
            // The shown tab was closed: home stays, now over the page shown in its place, whose
            // address Chromium puts in the bar.
            if (mAllTabs.isForNewTab()) mAllTabs.show(/* forNewTab= */ false);
            mAllTabs.blankAddressLater();
        } else if (mAllTabs != null && (mAllTabs.isForNewTab() || shownTabChanged)) {
            mAllTabs.dismiss();
        }
        if (shownTabChanged) mShownTabClosing = false;
        updateBarButtons(isAddress(mActivity.getCurrentFocus()));
    }

    /** The bar as Chromium's browser controls have it (bar-edge.patch). */
    public interface Bar {
        /** Whether the bar is at the bottom and scrolled away. */
        boolean hiddenAtBottom();

        /** Brings it back, as scrolling up does. */
        void show();
    }

    private @Nullable Bar mBar;

    /**
     * Gives the shell the bar: a tap on the window's bottom edge brings it back while it is hidden
     * (docs/ux.md §10); a strip there takes the tap then, and lets every touch through otherwise.
     */
    public void setBar(Bar bar) {
        mBar = bar;
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        if (content == null) return;
        View edge = new View(mActivity);
        edge.setOnTouchListener(
                (v, event) -> {
                    Bar shown = mBar;
                    if (event.getActionMasked() == android.view.MotionEvent.ACTION_DOWN) {
                        return Home.edgeTapShowsBar(
                                isPhone(), shown != null && shown.hiddenAtBottom());
                    }
                    if (event.getActionMasked() == android.view.MotionEvent.ACTION_UP
                            && shown != null) {
                        shown.show();
                    }
                    return true;
                });
        int height = Math.round(16 * mActivity.getResources().getDisplayMetrics().density);
        content.addView(
                edge,
                new android.widget.FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        height,
                        android.view.Gravity.BOTTOM));
        mBarEdge = edge;
    }

    private @Nullable View mBarEdge;

    @Nullable View barEdgeForTesting() {
        return mBarEdge;
    }

    /**
     * The search for a new tab in space {@code spaceId} (home's ＋ and its address on that space's
     * page, the page panel's New tab), the tab made only once the search picks something
     * (NewTabSearch), so Cancel leaves none. Shown a new tab already, the search is that tab's. A
     * space another window shows, or another profile's, has it in that window, which comes up.
     */
    void searchForNewTab(String spaceId) {
        if (!spaceId.equals(mSpaceId)) {
            switchTo(spaceId);
            LbPhoneShell showing = otherShowing(spaceId);
            if (showing != null) {
                showing.searchForNewTabOnceFocused(spaceId);
                return;
            }
            // Its profile's window is on its way: the search is that window's as it comes up.
            if (!spaceId.equals(mSpaceId)) {
                sSearchOnOpen.put(spaceId, SystemClock.uptimeMillis());
                return;
            }
        }
        mSelector.selectModel(/* incognito= */ false);
        // Home's page is this space's too, so the address typed in is.
        homeBackToOwnSpace();
        startNewTabSearch(/* incognito= */ false);
        // Home stays, out of the way while the search is up: Cancel comes back to it.
        focusAddress();
    }

    /**
     * The page panel's Incognito: the search for a new incognito tab. With none open there is no
     * tab to search from, so one is made, and before a new tab's home goes: home going from the
     * incognito tabs with none open selects the space's again (Home.leavesIncognito), and the
     * search would be for a regular tab. Cancel and Back in the search go back to what it was
     * chosen over ({@link #leavePanelIncognito}).
     */
    private void searchForNewIncognitoTab() {
        AllTabsView home = mAllTabs;
        Home.IncognitoFrom from =
                Home.incognitoFrom(
                        home != null && home.isShown() && !home.isForNewTab(),
                        mSelector.isIncognitoSelected());
        String space = spaceOnScreen();
        boolean makesTab = mSelector.getModel(/* incognito= */ true).getCount() == 0;
        if (mAllTabs != null && !mAllTabs.isForNewTab()) mAllTabs.dismiss();
        if (makesTab) {
            openNewTab(/* incognito= */ true);
        } else {
            mSelector.selectModel(/* incognito= */ true);
        }
        Tab over = mSelector.getCurrentTab();
        if (over != null
                && from != Home.IncognitoFrom.INCOGNITO_PAGE
                && mActivity instanceof androidx.activity.ComponentActivity activity) {
            mPanelIncognito = new PanelIncognito(over, makesTab, from, space);
            mPanelIncognitoBack.remove();
            activity.getOnBackPressedDispatcher().addCallback(mPanelIncognitoBack);
        }
        if (makesTab) {
            focusAddress();
        } else {
            openNewTabToType();
        }
    }

    /**
     * The search the page panel's Incognito began: the incognito tab it is typed over, whether that
     * was made for it, and what it was chosen over, with the space whose page home was on.
     */
    private record PanelIncognito(
            Tab over, boolean made, Home.IncognitoFrom from, String space) {}

    private @Nullable PanelIncognito mPanelIncognito;

    // Cancel and Back while that search is typed in: Chromium's Back ends the typing first.
    private final androidx.activity.OnBackPressedCallback mPanelIncognitoBack =
            new androidx.activity.OnBackPressedCallback(true) {
                @Override
                public void handleOnBackPressed() {
                    PanelIncognito search = mPanelIncognito;
                    // Not typed in yet, there is no typing to end: Back would be the page's.
                    if (search == null || isAddress(mActivity.getCurrentFocus())) {
                        setEnabled(false);
                        cancelTyping();
                        setEnabled(true);
                    }
                    // Chromium's Back may have closed only something in the search.
                    if (search == null || isAddress(mActivity.getCurrentFocus())) return;
                    endPanelIncognito();
                    leavePanelIncognito(search);
                }
            };

    private void endPanelIncognito() {
        mPanelIncognito = null;
        mPanelIncognitoBack.remove();
    }

    /** Goes back to what {@code search} was chosen over, closing the tab made for it. */
    private void leavePanelIncognito(PanelIncognito search) {
        if (mSelector.getCurrentTab() != search.over) return;
        if (search.from != Home.IncognitoFrom.INCOGNITO_HOME) {
            mSelector.selectModel(/* incognito= */ false);
        }
        if (search.made) {
            mSelector.getModel(/* incognito= */ true)
                    .getTabRemover()
                    .forceCloseTabs(
                            TabClosureParams.closeTab(search.over)
                                    .allowUndo(false)
                                    .saveToTabRestoreService(false)
                                    .build());
        }
        switch (search.from) {
            case HOME -> {
                openAllTabs();
                if (mAllTabs != null) mAllTabs.scrollToSpace(search.space);
            }
            case INCOGNITO_HOME -> openIncognitoTabs();
            default -> {}
        }
    }

    /**
     * The space a new tab goes in and Archive now tidies: that of home's page in view, else the
     * window's.
     */
    private String spaceOnScreen() {
        String inView = mAllTabs == null ? null : mAllTabs.spaceIdInView();
        return inView == null ? mSpaceId : inView;
    }

    /**
     * {@link #searchForNewTab} once this window has focus: brought to the front from another, it
     * gets it after this, and Chromium leaves the address as the window comes up.
     */
    private void searchForNewTabOnceFocused(String spaceId) {
        View window = mActivity.getWindow().getDecorView();
        if (window.hasWindowFocus()) {
            searchForNewTab(spaceId);
            return;
        }
        window.getViewTreeObserver()
                .addOnWindowFocusChangeListener(
                        new android.view.ViewTreeObserver.OnWindowFocusChangeListener() {
                            @Override
                            public void onWindowFocusChanged(boolean hasFocus) {
                                if (!hasFocus) return;
                                window.getViewTreeObserver()
                                        .removeOnWindowFocusChangeListener(this);
                                // Unless the window has gone since.
                                if (sShells.get(mActivity) == LbPhoneShell.this) {
                                    searchForNewTab(spaceId);
                                }
                            }
                        });
    }

    // ------------------------------------------------------------------ the page panel

    /** Chromium's menu actions, which the window gives the shell (page-panel.patch). */
    public interface MenuActions {
        /** Carries out Chromium's menu item {@code id}, as choosing it in its menu does. */
        void run(int id);
    }

    private @Nullable MenuActions mMenuActions;
    private @Nullable PagePanel mPanel;

    /** What the page panel asks of the engine about the shown page; tests fake it. */
    interface PageFacts {
        double zoomLevel(WebContents contents);

        void setZoomLevel(WebContents contents, double level);

        boolean desktopSite(WebContents contents);

        boolean hasAdsSetting(String url);

        boolean adsAllowed(WebContents contents, String url);

        boolean bookmarked(Tab tab);
    }

    private static PageFacts sPageFacts =
            new PageFacts() {
                @Override
                public double zoomLevel(WebContents contents) {
                    return org.chromium.content_public.browser.HostZoomMap.getZoomLevel(contents);
                }

                @Override
                public void setZoomLevel(WebContents contents, double level) {
                    org.chromium.content_public.browser.HostZoomMap.setZoomLevel(contents, level);
                }

                @Override
                public boolean desktopSite(WebContents contents) {
                    return contents.getNavigationController().getUseDesktopUserAgent();
                }

                @Override
                public boolean hasAdsSetting(String url) {
                    return app.littlebrowser.lb.adblock.SiteAds.hasSetting(url);
                }

                @Override
                public boolean adsAllowed(WebContents contents, String url) {
                    return app.littlebrowser.lb.adblock.SiteAds.allowed(contents, url);
                }

                @Override
                public boolean bookmarked(Tab tab) {
                    try {
                        Profile profile = tab.getProfile().getOriginalProfile();
                        return org.chromium.chrome.browser.bookmarks.BookmarkModel.getForProfile(
                                        profile)
                                .hasBookmarkIdForTab(tab);
                    } catch (RuntimeException e) {
                        // No bookmark model for the profile (yet).
                        return false;
                    }
                }
            };

    static void setPageFactsForTesting(PageFacts facts) {
        PageFacts before = sPageFacts;
        sPageFacts = facts;
        ResettersForTesting.register(() -> sPageFacts = before);
    }

    /** Gives the shell Chromium's menu actions, which the page panel's items ask for. */
    public void setMenuActions(MenuActions actions) {
        mMenuActions = actions;
    }

    /**
     * Whether home stands in for Chromium's new tab page in {@code activity}: on a phone. The bar
     * then keeps its address on a new tab, as home's input (docs/ux.md §10), where Chromium would
     * hide it for the page's own search box, which home covers.
     */
    public static boolean replacesNewTabPage(@Nullable Activity activity) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        return shell != null && shell.isPhone();
    }

    /**
     * The bar was swiped up in {@code activity}, which opens Chromium's tab switcher: on a phone
     * the page panel opens instead, and true; false leaves the swipe to Chromium.
     */
    public static boolean onBarSwipedUp(@Nullable Activity activity) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        return shell != null && shell.isPhone() && shell.openPagePanel();
    }

    /** Opens the page panel (docs/ux.md §10) for what is shown: the page, or home. */
    boolean openPagePanel() {
        if (!mRestored) return false;
        PagePanel panel = new PagePanel(mActivity, mSheets, this::onPanelAction, panelState());
        mPanel = panel;
        panel.show();
        return true;
    }

    @Nullable PagePanel panelForTesting() {
        return mPanel;
    }

    /** Shows what the open page panel shows as it is now, for an item that keeps it open. */
    private void updatePanel() {
        PagePanel panel = mPanel;
        if (panel == null || mSheets.getCurrentSheetContent() != panel) return;
        panel.update(panelState());
    }

    /** What the page panel shows now: the shown page and tab, or home's items. */
    PagePanel.State panelState() {
        PagePanel.State state = new PagePanel.State();
        Tab tab = mSelector.getCurrentTab();
        AllTabsView home = mAllTabs;
        boolean onHome = home != null && home.isShown();
        state.noSpace = onHome ? home.isIncognito() : mSelector.isIncognitoSelected();
        if (tab == null || onHome || isShownNewTabPage()) return state;
        String url = tab.getUrl().getSpec();
        state.onPage = true;
        state.incognito = tab.isIncognito();
        state.domain =
                mSidebarToolbar != null
                        ? mSidebarToolbar.address().toString()
                        : TabNames.siteOf(url);
        state.secure =
                tab.getWebContents() != null
                        && org.chromium.components.security_state.SecurityStateModel
                                        .getSecurityLevelForWebContents(tab.getWebContents())
                                == org.chromium.components.security_state.ConnectionSecurityLevel
                                        .SECURE;
        state.canGoBack = tab.canGoBack();
        state.canGoForward = tab.canGoForward();
        state.pinned = tab.getIsPinned();
        state.bookmarked = sPageFacts.bookmarked(tab);
        WebContents contents = tab.getWebContents();
        if (contents != null) {
            state.desktopSite = sPageFacts.desktopSite(contents);
            state.zoomLevel = sPageFacts.zoomLevel(contents);
            state.hasAdsSetting = sPageFacts.hasAdsSetting(url);
            state.adsAllowed = state.hasAdsSetting && sPageFacts.adsAllowed(contents, url);
        }
        if (!state.incognito) {
            TabExtra extra = extra(tab);
            for (TabNames.MenuItem item :
                    TabNames.menuItems(
                            tab.getIsPinned(), TabNames.hasLeftPinnedUrl(extra.custom, url))) {
                if (item.command == TabNames.Command.EDIT_PINNED_LINK) state.editLink = true;
                if (item.command == TabNames.Command.USE_PAGE_AS_PINNED_LINK) {
                    state.usePageAsLink = item.enabled;
                }
            }
            state.otherSpaces = !otherSpaces().isEmpty();
            state.canSend = canSendPage(url);
        }
        return state;
    }

    /** Carries out a page panel item. */
    void onPanelAction(PagePanel.Action action) {
        Tab tab = mSelector.getCurrentTab();
        WebContents contents = tab != null ? tab.getWebContents() : null;
        PagePanel panel = mPanel;
        switch (action) {
            case BACK -> goBack();
            case FORWARD -> goForward();
            case ADDRESS -> focusAddress();
            case COPY_LINK -> {
                if (tab != null) {
                    org.chromium.ui.base.Clipboard.getInstance().copyUrlToClipboard(tab.getUrl());
                }
            }
            case RELOAD -> {
                if (tab != null) tab.reload();
            }
            case PIN -> onMenuItem(mActivity, R.id.lb_menu_pin);
            case BOOKMARK ->
                    runMenuAction(
                            panel != null && panel.state().bookmarked
                                    ? R.id.lb_menu_remove_bookmark
                                    : R.id.lb_menu_add_bookmark);
            case FIND -> runChromiumMenu("find_in_page_id");
            case SHARE -> runChromiumMenu("share_menu_id");
            case TRANSLATE -> runChromiumMenu("translate_id");
            case ZOOM_OUT, ZOOM_IN, ZOOM_RESET -> {
                if (contents != null) {
                    double level = sPageFacts.zoomLevel(contents);
                    double next =
                            action == PagePanel.Action.ZOOM_RESET
                                    ? 0
                                    : PagePanel.stepZoom(
                                            level, action == PagePanel.Action.ZOOM_IN);
                    sPageFacts.setZoomLevel(contents, next);
                }
            }
            case DESKTOP_SITE -> runChromiumMenu("request_desktop_site_id");
            case SITE_SETTINGS -> showPageInfo();
            case RENAME -> onMenuItem(mActivity, R.id.lb_menu_rename);
            case EDIT_LINK -> onMenuItem(mActivity, R.id.lb_menu_edit_link);
            case USE_PAGE_AS_LINK -> onMenuItem(mActivity, R.id.lb_menu_use_page_as_link);
            case MOVE_TO_SPACE -> onMenuItem(mActivity, R.id.lb_menu_move_to_space);
            case SEND_TO_DEVICE -> onMenuItem(mActivity, R.id.lb_menu_send_to_device);
            case ADD_TO_NEW_GROUP -> onMenuItem(mActivity, R.id.lb_menu_add_to_new_group);
            case CLOSE_TAB -> onMenuItem(mActivity, R.id.lb_menu_close_tab);
            case NEW_TAB -> searchForNewTab(spaceOnScreen());
            case ARCHIVED_TABS -> showArchivedTabs();
            case ARCHIVE_NOW -> archiveNow();
            case IMPORT_BOOKMARKS -> mImportBookmarks.start();
            case INCOGNITO -> searchForNewIncognitoTab();
            case BOOKMARKS -> runChromiumMenu("all_bookmarks_menu_id");
            case HISTORY -> runChromiumMenu("open_history_menu_id");
            case DOWNLOADS -> runChromiumMenu("downloads_menu_id");
            case SETTINGS -> runChromiumMenu("preferences_id");
        }
        if (PagePanel.keepsOpen(action)) {
            updatePanel();
            // What a navigation, a bookmark or a reload changes settles a moment later.
            mHandler.postDelayed(this::updatePanel, 400);
        }
    }

    private void runMenuAction(int id) {
        if (mMenuActions != null) mMenuActions.run(id);
    }

    /** Chromium's menu item {@code name}, looked up by name: the shell has no access to its ids. */
    private void runChromiumMenu(String name) {
        int id = chromiumId(name);
        if (id != 0) runMenuAction(id);
    }

    // ------------------------------------------------------------------ the bar's ＋ and ⌃

    private @Nullable View mBarPlus;
    private @Nullable View mAddressChevron;
    private android.widget.@Nullable TextView mCancel;
    private @Nullable View mPanelButton;
    private @Nullable View mMenuButton;
    private @Nullable CharSequence mAddressBeforeHome;
    // Chromium's status view at the address's start (the page's security icon), once found.
    private @Nullable View mAddressStatus;
    // The tab whose address mAddressBeforeHome is, and its page.
    private int mAddressBeforeHomeTab = Tab.INVALID_TAB_ID;
    private String mAddressBeforeHomeUrl = "";
    private float mAddressDownX;
    private float mAddressDownY;

    /**
     * Chromium's status view beside the address (location_bar_status), or null before the bar is
     * laid out.
     */
    private @Nullable View addressStatus() {
        if (mAddressStatus == null) {
            android.widget.EditText address = address();
            int id = chromiumId("location_bar_status");
            if (address != null && id != 0 && address.getParent() instanceof View parent) {
                mAddressStatus = parent.findViewById(id);
            }
        }
        return mAddressStatus;
    }

    /**
     * Hides Chromium's status view while home has the address, and gives it back as Chromium has
     * it (its binder keeps it gone for a secure page on a phone, and shows it for others): home only
     * ever hides it, and if Chromium shows it meanwhile, it is hidden again and shows once home
     * goes.
     */
    private void hideAddressStatus(boolean hide) {
        View status = addressStatus();
        if (status == null) return;
        if (hide) {
            if (!mAddressStatusHidden) {
                mAddressStatusHidden = true;
                mAddressStatusVisibility = status.getVisibility();
                status.addOnLayoutChangeListener(mKeepAddressStatusHidden);
            }
            keepAddressStatusHidden();
        } else if (mAddressStatusHidden) {
            mAddressStatusHidden = false;
            status.removeOnLayoutChangeListener(mKeepAddressStatusHidden);
            status.setVisibility(mAddressStatusVisibility);
        }
    }

    // Chromium showed the status view while home hides it: noted for when home goes, hidden again.
    private void keepAddressStatusHidden() {
        View status = mAddressStatus;
        if (!mAddressStatusHidden || status == null || status.getVisibility() == View.GONE) return;
        mAddressStatusVisibility = status.getVisibility();
        status.setVisibility(View.GONE);
    }

    private final View.OnLayoutChangeListener mKeepAddressStatusHidden =
            (v, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom) ->
                    keepAddressStatusHidden();
    // Whether home hides the status view, and Chromium's visibility for it meanwhile.
    private boolean mAddressStatusHidden;
    private int mAddressStatusVisibility = View.VISIBLE;

    /** For a test's bar, whose status view has no Chromium id. */
    void setAddressStatusForTesting(View status) {
        mAddressStatus = status;
    }

    /** The bar's address field, or null before the bar is laid out. */
    private android.widget.@Nullable EditText address() {
        View bar = mSpaceButton;
        return bar != null && bar.getParent() instanceof ViewGroup parent
                ? findEditText(parent)
                : null;
    }

    private static android.widget.@Nullable EditText findEditText(ViewGroup group) {
        for (int i = 0; i < group.getChildCount(); i++) {
            View child = group.getChildAt(i);
            if (child instanceof android.widget.EditText text) return text;
            if (child instanceof ViewGroup inner) {
                android.widget.EditText found = findEditText(inner);
                if (found != null) return found;
            }
        }
        return null;
    }

    /**
     * Lays the phone's bar out for what it shows (docs/ux.md §10): over a page the domain with a ⌃
     * at its end, a tap on either opening the page panel, and ＋ beside it (Home.barOverPage); on
     * home or a new tab, the address to type in and a ⌃ after the tab count
     * (Home.panelButtonShows). Chromium's menu button isn't on a phone's bar: the panel has the
     * menu. The buttons are made the first time the phone's bar is laid out.
     */
    void updateBarButtons(boolean typing) {
        if (!isPhone()) return;
        AllTabsView home = mAllTabs;
        boolean homeShown = home != null && home.isShown();
        boolean newTabPage = isShownNewTabPage();
        if (mBarPlus == null) makeBarButtons();
        boolean overPage = Home.barOverPage(true, typing, homeShown, newTabPage);
        setShown(mBarPlus, overPage);
        if (mBarPlus != null) {
            mBarPlus.setContentDescription(
                    mActivity.getString(Home.newTabName(mSelector.isIncognitoSelected())));
        }
        setShown(mAddressChevron, overPage);
        setShown(mCancel, Home.cancelShows(true, typing));
        if (mCancel != null) {
            mCancel.setTextColor(Accent.of(mActivity, mSelector.isIncognitoSelected()));
        }
        setShown(mPanelButton, Home.panelButtonShows(true, typing, homeShown, newTabPage));
        setShown(mMenuButton, false);
        hideAddressStatus(!Home.addressStatusShows(typing, homeShown));
        android.widget.EditText address = address();
        if (address != null) updateAddressHint(address, typing, homeShown);
        tintBarButtons();
    }

    /**
     * Gives the bar's buttons its own icon colour, which incognito's dark bar and a page's theme
     * colour change: the address's text's.
     */
    private void tintBarButtons() {
        android.widget.EditText address = address();
        if (address == null) return;
        android.content.res.ColorStateList ink =
                android.content.res.ColorStateList.valueOf(address.getCurrentTextColor());
        for (View button : new View[] {mBarPlus, mAddressChevron, mPanelButton}) {
            if (button instanceof android.widget.ImageView image) image.setImageTintList(ink);
        }
    }

    private @Nullable CharSequence mChromiumHint;

    /**
     * While a new tab's search is up, the address says where the tab will open ("New tab in
     * Personal", "New incognito tab"); on home, blank, it says "Search or address"; otherwise it has
     * Chromium's hint back.
     */
    private void updateAddressHint(
            android.widget.EditText address, boolean typing, boolean homeShown) {
        String spaceName = "";
        for (Space space : spaces()) {
            if (space.id.equals(mSpaceId)) spaceName = space.name;
        }
        String hint =
                addressHint(
                        mActivity,
                        typing,
                        // A new tab's own search is for that new tab.
                        NewTabSearch.isOn(mActivity) || isShownNewTabPage(),
                        mSelector.isIncognitoSelected(),
                        spaceName,
                        homeShown);
        // Chromium's binder sets its own hint again whenever its model changes; it asks
        // AddressHint first, so the shell's stays (home-bar-address.patch).
        AddressHint.set(address, hint);
        if (hint != null) {
            if (mChromiumHint == null) mChromiumHint = address.getHint();
            address.setHint(hint);
        } else if (mChromiumHint != null) {
            address.setHint(mChromiumHint);
            mChromiumHint = null;
        }
    }

    /**
     * The address's hint: {@link #newTabHint} while typing, "Search or address" on home before
     * the address is tapped; null for Chromium's own.
     */
    static @Nullable String addressHint(
            Context context,
            boolean typing,
            boolean newTabSearch,
            boolean incognito,
            String spaceName,
            boolean homeShown) {
        if (!typing && homeShown) return context.getString(R.string.lb_home_address_hint);
        return newTabHint(context, typing, newTabSearch, incognito, spaceName);
    }

    /**
     * The address's hint while typing in a search for a new tab ({@code newTabSearch}): in the
     * space named {@code spaceName}, or an incognito one; null otherwise, for Chromium's own.
     */
    static @Nullable String newTabHint(
            Context context,
            boolean typing,
            boolean newTabSearch,
            boolean incognito,
            String spaceName) {
        if (!typing || !newTabSearch) return null;
        return incognito || spaceName.isEmpty()
                ? context.getString(Home.newTabName(incognito))
                : context.getString(R.string.lb_new_tab_in, spaceName);
    }

    private static void setShown(@Nullable View view, boolean shown) {
        if (view == null) return;
        int visibility = shown ? View.VISIBLE : View.GONE;
        if (view.getVisibility() != visibility) view.setVisibility(visibility);
    }

    /**
     * Makes the bar's ＋ and its ⌃ for home, both after the tab count in Chromium's row of toolbar
     * buttons (placeAfterTabCount), and the ⌃ at the address's end, and has a tap on the address
     * open the page panel while it shows a page. Chromium's views are looked up by name: the
     * shell has no access to its resource ids.
     */
    private void makeBarButtons() {
        android.widget.EditText address = address();
        if (address == null) return;
        View root = address.getRootView();
        View buttons = root.findViewById(chromiumId("toolbar_buttons"));
        View tabCount = root.findViewById(chromiumId("tab_switcher_button"));
        if (!(buttons instanceof android.widget.LinearLayout row) || tabCount == null) return;
        ViewGroup.LayoutParams countParams = tabCount.getLayoutParams();
        int height =
                countParams != null ? countParams.height : ViewGroup.LayoutParams.MATCH_PARENT;
        android.widget.ImageView plus =
                barButton(R.drawable.lb_add, R.string.lb_new_tab, v -> openNewTabToType());
        android.widget.ImageView up =
                barButton(R.drawable.lb_chevron_up, R.string.lb_page_panel, v -> openPagePanel());
        placeAfterTabCount(
                row,
                tabCount,
                plus,
                barButtonParams(40, height),
                up,
                barButtonParams(48, height));
        mBarPlus = plus;
        mPanelButton = up;
        mMenuButton = root.findViewById(chromiumId("menu_button_wrapper"));
        mAddressChevron = makeAddressChevron(address);
        mCancel = makeCancel(address);
        address.setOnTouchListener(this::onAddressTouch);
    }

    /**
     * Puts ＋ and the home ⌃ in {@code row} right after the tab count, in that order. Only one of
     * them shows at a time (＋ over a page, ⌃ on home: Home.barOverPage, Home.panelButtonShows),
     * so the tab count keeps its place, second from the end, on every screen, and the end of the
     * bar holds the screen's own action (docs/ux.md §10).
     */
    static void placeAfterTabCount(
            android.widget.LinearLayout row,
            View tabCount,
            View plus,
            ViewGroup.LayoutParams plusParams,
            View up,
            ViewGroup.LayoutParams upParams) {
        row.addView(up, row.indexOfChild(tabCount) + 1, upParams);
        row.addView(plus, row.indexOfChild(tabCount) + 1, plusParams);
    }

    /**
     * The Cancel at the address's end while it is typed in (docs/ux.md §10): it leaves the search
     * screen as Back does, which Chromium's own handler for the focused address takes.
     */
    private android.widget.@Nullable TextView makeCancel(android.widget.EditText address) {
        View found = address.getRootView().findViewById(chromiumId("location_bar"));
        if (!(found instanceof androidx.constraintlayout.widget.ConstraintLayout bar)) return null;
        android.widget.TextView cancel = new android.widget.TextView(mActivity);
        cancel.setText(android.R.string.cancel);
        cancel.setTextSize(android.util.TypedValue.COMPLEX_UNIT_SP, 16);
        cancel.setTypeface(android.graphics.Typeface.DEFAULT_BOLD);
        cancel.setGravity(android.view.Gravity.CENTER);
        int pad = Math.round(12 * mActivity.getResources().getDisplayMetrics().density);
        cancel.setPadding(pad, 0, pad, 0);
        cancel.setOnClickListener(v -> cancelTyping());
        cancel.setVisibility(View.GONE);
        List<androidx.constraintlayout.widget.Barrier> barriers = new ArrayList<>();
        for (String name : new String[] {"action_buttons_segment", "action_buttons_segment_multimodal"}) {
            if (bar.findViewById(chromiumId(name))
                    instanceof androidx.constraintlayout.widget.Barrier barrier) {
                barriers.add(barrier);
            }
        }
        addAtEnd(bar, cancel, barriers);
        View spacer = bar.findViewById(chromiumId("margin_spacer"));
        if (spacer != null) anchorBefore(spacer, cancel);
        return cancel;
    }

    /**
     * Chromium's address buttons (mic, clear) end at {@code spacer}, which starts at the bar's end:
     * it starts at {@code end}'s start instead, so they sit before it. While {@code end} is gone it
     * has no width, and they are where Chromium put them.
     */
    static void anchorBefore(View spacer, View end) {
        if (!(spacer.getLayoutParams()
                instanceof androidx.constraintlayout.widget.ConstraintLayout.LayoutParams params)) {
            return;
        }
        if (end.getId() == View.NO_ID) end.setId(View.generateViewId());
        params.startToEnd = androidx.constraintlayout.widget.ConstraintLayout.LayoutParams.UNSET;
        params.startToStart = end.getId();
        spacer.setLayoutParams(params);
    }

    /** Cancel while typing: what Back does there, so the search screen goes and nothing opens. */
    void cancelTyping() {
        if (mActivity instanceof androidx.activity.ComponentActivity activity) {
            activity.getOnBackPressedDispatcher().onBackPressed();
        }
    }

    @Nullable View cancelForTesting() {
        return mCancel;
    }

    private android.widget.LinearLayout.LayoutParams barButtonParams(int widthDp, int height) {
        int width = Math.round(widthDp * mActivity.getResources().getDisplayMetrics().density);
        return new android.widget.LinearLayout.LayoutParams(width, height);
    }

    private android.widget.ImageView barButton(
            int drawable, int label, View.OnClickListener onClick) {
        android.widget.ImageView button = new android.widget.ImageView(mActivity);
        button.setImageResource(drawable);
        button.setScaleType(android.widget.ImageView.ScaleType.CENTER);
        button.setContentDescription(mActivity.getString(label));
        button.setOnClickListener(onClick);
        android.util.TypedValue ripple = new android.util.TypedValue();
        if (mActivity
                .getTheme()
                .resolveAttribute(
                        android.R.attr.selectableItemBackgroundBorderless, ripple, true)) {
            button.setBackgroundResource(ripple.resourceId);
        }
        return button;
    }

    /** The ⌃ at the end of the address's row, which opens the page panel as the domain does. */
    private @Nullable View makeAddressChevron(android.widget.EditText address) {
        View found = address.getRootView().findViewById(chromiumId("location_bar"));
        if (!(found instanceof androidx.constraintlayout.widget.ConstraintLayout bar)) return null;
        android.widget.ImageView chevron =
                barButton(R.drawable.lb_chevron_up, R.string.lb_page_panel, v -> openPagePanel());
        int pad = Math.round(6 * mActivity.getResources().getDisplayMetrics().density);
        chevron.setPadding(pad, 0, pad, 0);
        String[] names = {"action_buttons_segment", "action_buttons_segment_multimodal"};
        List<androidx.constraintlayout.widget.Barrier> barriers = new ArrayList<>();
        for (String name : names) {
            if (bar.findViewById(chromiumId(name))
                    instanceof androidx.constraintlayout.widget.Barrier barrier) {
                barriers.add(barrier);
            }
        }
        addAtEnd(bar, chevron, barriers);
        return chevron;
    }

    /**
     * A touch on the address: while it shows a page (Home.barOverPage) a tap opens the page panel
     * instead of typing, and the touch is the shell's; otherwise it is the address's.
     */
    private boolean onAddressTouch(View view, android.view.MotionEvent event) {
        AllTabsView home = mAllTabs;
        if (!Home.barOverPage(
                isPhone(), view.hasFocus(), home != null && home.isShown(), isShownNewTabPage())) {
            return false;
        }
        switch (event.getActionMasked()) {
            case android.view.MotionEvent.ACTION_DOWN:
                mAddressDownX = event.getRawX();
                mAddressDownY = event.getRawY();
                break;
            case android.view.MotionEvent.ACTION_UP:
                int slop = android.view.ViewConfiguration.get(mActivity).getScaledTouchSlop();
                if (Math.hypot(event.getRawX() - mAddressDownX, event.getRawY() - mAddressDownY)
                        <= slop) {
                    openPagePanel();
                }
                break;
            default:
                break;
        }
        return true;
    }

    /**
     * Adds {@code plus} at the end of the address's row {@code bar}, its height, with the address
     * ending before it as before Chromium's own buttons: it joins {@code barriers}, the barriers
     * the address ends at.
     */
    static void addAtEnd(
            androidx.constraintlayout.widget.ConstraintLayout bar,
            View plus,
            List<androidx.constraintlayout.widget.Barrier> barriers) {
        if (plus.getId() == View.NO_ID) plus.setId(View.generateViewId());
        androidx.constraintlayout.widget.ConstraintLayout.LayoutParams params =
                new androidx.constraintlayout.widget.ConstraintLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, 0);
        int parent = androidx.constraintlayout.widget.ConstraintLayout.LayoutParams.PARENT_ID;
        params.topToTop = parent;
        params.bottomToBottom = parent;
        params.endToEnd = parent;
        bar.addView(plus, params);
        for (androidx.constraintlayout.widget.Barrier barrier : barriers) {
            int[] ids = barrier.getReferencedIds();
            int[] more = java.util.Arrays.copyOf(ids, ids.length + 1);
            more[ids.length] = plus.getId();
            barrier.setReferencedIds(more);
        }
    }

    /** Chromium's view id {@code name}, or 0. */
    private int chromiumId(String name) {
        return mActivity.getResources().getIdentifier(name, "id", mActivity.getPackageName());
    }

    /**
     * Home over a page leaves the address blank (tapping it searches for a new tab); it shows the
     * page's again when home goes, unless something has set it since or another page is shown then
     * (a new incognito tab opened from home's incognito page has its own, blank address).
     */
    void setAddressBlank(boolean blank) {
        android.widget.EditText address = address();
        if (address == null || address.hasFocus()) return;
        if (blank) {
            if (address.length() > 0) {
                mAddressBeforeHome = address.getText().toString();
                mAddressBeforeHomeTab = shownTabId();
                mAddressBeforeHomeUrl = shownUrl();
            }
            address.setText("");
        } else {
            CharSequence before = mAddressBeforeHome;
            mAddressBeforeHome = null;
            if (before != null
                    && address.length() == 0
                    && Home.restoresAddress(
                            mAddressBeforeHomeTab, mAddressBeforeHomeUrl, shownTabId(), shownUrl())) {
                address.setText(before);
            }
        }
        updateBarButtons(/* typing= */ false);
    }

    /** Home has acted (a tab picked, a new tab opened): it shows or goes for what is now shown. */
    void homeActionDone() {
        updateHome(/* shownTabChanged= */ true);
    }

    /** Phones get home; tablets have the sidebar (docs/ux.md §10, Tablets). */
    boolean isPhone() {
        return Home.isPhone(mActivity.getResources().getConfiguration().smallestScreenWidthDp);
    }

    private boolean isShownNewTabPage() {
        Tab tab = mSelector.getCurrentTab();
        return tab != null && Home.isNewTabPage(tab.getUrl().getSpec());
    }

    /** The shown tab's page, or "". */
    private String shownUrl() {
        Tab tab = mSelector.getCurrentTab();
        return tab == null ? "" : tab.getUrl().getSpec();
    }

    /** The shown tab's id, or Tab.INVALID_TAB_ID. */
    int shownTabId() {
        Tab tab = mSelector.getCurrentTab();
        return tab == null ? Tab.INVALID_TAB_ID : tab.getId();
    }

    /**
     * Closes the regular tab {@code tabId} if it is still an unpinned new tab page and not the one
     * shown: a new tab left for another tab from its home, which held no page.
     */
    private int mShownBefore = Tab.INVALID_TAB_ID;

    /** How many regular tabs there are besides the shown one. */
    int otherRegularTabs() {
        return Math.max(0, regularModel().getCount() - 1);
    }

    /**
     * Back on a new tab's home (Home.back): the new tab closes and the tab shown before it shows,
     * or, if that one is gone, the one Chromium picks.
     */
    void leaveNewTab() {
        TabModel model = regularModel();
        Tab shown = mSelector.getCurrentTab();
        if (shown == null || shown.isIncognito() || !Home.isNewTabPage(shown.getUrl().getSpec())) {
            return;
        }
        int before = mShownBefore;
        model.getTabRemover()
                .forceCloseTabs(
                        TabClosureParams.closeTab(shown)
                                .allowUndo(false)
                                .saveToTabRestoreService(false)
                                .build());
        Tab back = model.getTabById(before);
        if (back != null) {
            int index = model.indexOf(back);
            if (index >= 0 && index != model.index()) {
                model.setIndex(index, TabSelectionType.FROM_USER);
            }
        }
    }

    void closeNewTabPage(int tabId) {
        TabModel model = regularModel();
        Tab tab = model.getTabById(tabId);
        if (tab == null
                || tab == mSelector.getCurrentTab()
                || tab.getIsPinned()
                || !Home.isNewTabPage(tab.getUrl().getSpec())) {
            return;
        }
        model.getTabRemover()
                .forceCloseTabs(
                        TabClosureParams.closeTab(tab)
                                .allowUndo(false)
                                .saveToTabRestoreService(false)
                                .build());
    }

    /**
     * Chromium's bottom sheet container (the spaces sheet's, a Peek's), which home goes just
     * under: a sheet opens over it. Null before the window has one.
     */
    @Nullable View sheetContainer() {
        int id = chromiumId("sheet_container");
        return id == 0 ? null : mActivity.findViewById(id);
    }

    /**
     * The bar's top and bottom edge in {@code content}, {top, bottom}, from the space button up
     * to the first view as wide as the content (the bar); {0, 0} while it isn't laid out.
     */
    int[] barEdgesIn(View content) {
        View bar = mSpaceButton;
        while (bar != null && bar.getWidth() < content.getWidth() * 9 / 10
                && bar.getParent() instanceof View parent && parent != content) {
            bar = parent;
        }
        if (bar == null || !bar.isShown() || bar.getHeight() == 0) return new int[] {0, 0};
        int[] barAt = new int[2];
        int[] contentAt = new int[2];
        bar.getLocationInWindow(barAt);
        content.getLocationInWindow(contentAt);
        int top = barAt[1] - contentAt[1];
        return new int[] {top, top + bar.getHeight()};
    }

    /** Whether {@code view} is the bar's address field (being typed in). */
    private boolean isAddress(@Nullable View view) {
        if (!(view instanceof android.widget.EditText)) return false;
        // Chromium's address field, looked up by name: a tablet's bar has no space button.
        int urlBar = chromiumId("url_bar");
        if (urlBar != 0 && view.getId() == urlBar) return true;
        View bar = mSpaceButton;
        for (View v = view; v != null; v = v.getParent() instanceof View p ? p : null) {
            if (bar != null && v == bar.getParent()) return true;
        }
        return false;
    }

    private boolean showSpaces() {
        if (!mRestored) return false;
        captureBeforeLeaving();
        new SpacesSheet(mActivity, this, mSheets, mDialogs).show();
        return true;
    }

    ModalDialogManager dialogs() {
        return mDialogs;
    }

    TabModelSelector selector() {
        return mSelector;
    }

    /**
     * The tabs of a space this window doesn't show, for its page in home: as they are open,
     * asleep or not, in the window that shows it, else the saved ones.
     */
    List<TabInfo> tabsOfSpace(String spaceId) {
        LbPhoneShell owner = openIn(spaceId);
        if (owner == null) return SpaceTabs.fromSaved(SpaceStore.tabs(spaceId));
        List<TabInfo> tabs = owner.snapshot();
        tabs.removeIf(tab -> !SpaceTabs.isSaved(tab));
        return tabs;
    }

    /**
     * The window space {@code id}'s tabs are open in, this or another; null if they are only saved
     * (a window that is going has saved its tabs for the last time).
     */
    private @Nullable LbPhoneShell openIn(String id) {
        LbPhoneShell owner = id.equals(mSpaceId) ? this : otherShowing(id);
        return owner == null || owner.mModelsGone ? null : owner;
    }

    /**
     * Shows the tab listed at {@code index} of the space {@code spaceId} with address {@code url},
     * switching to it first, in the window that shows it. The tab is found by its address: the
     * space's tabs may have changed since they were listed, and the switch may put it elsewhere (a
     * pinned tab moved in goes among the pinned tabs).
     */
    void showTab(String spaceId, int index, String url) {
        Space space = SpaceStore.find(spaceId);
        if (space == null) return;
        LbPhoneShell owner = otherShowing(spaceId);
        if (owner == null && ProfileSpaces.needsOtherWindow(space, mWindowProfile)) {
            owner = profileWindowFor(space.profile, spaceId);
            if (owner == null) {
                // Its tabs are in that profile's window, which isn't open: it opens on the space.
                showInProfileWindow(space);
                return;
            }
        }
        if (owner != null) {
            // The tabs of a window that shows the space are listed without its blank ones
            // (tabsOfSpace); any other window of the profile finds it among the saved tabs.
            int at =
                    spaceId.equals(owner.mSpaceId)
                            ? SpaceTabs.indexAmongAll(owner.snapshot(), index)
                            : index;
            owner.showTab(spaceId, at, url);
            bringToFront(owner);
            return;
        }
        boolean open = spaceId.equals(mSpaceId);
        if (!open && SpaceTabs.indexOfTab(tabsOfSpace(spaceId), index, url) < 0) return;
        switchTo(spaceId);
        if (!spaceId.equals(mSpaceId)) return;
        List<TabInfo> tabs = snapshot();
        int found = SpaceTabs.indexOfTab(tabs, index, url);
        // An open tab may have gone on to another page since it was listed.
        if (found < 0 && open && index >= 0 && index < tabs.size()) found = index;
        if (found >= 0) regularModel().setIndex(found, TabSelectionType.FROM_USER);
    }

    /**
     * The page preview of {@code tab}, open or saved (docs/ux.md §10: cards with page previews);
     * null when there is none yet.
     */
    void loadPreview(TabInfo tab, Callback<@Nullable Bitmap> callback) {
        TabPreviews.get().load(tab.syncId, TabNames.siteOf(tab.url), callback);
    }

    private static final Runnable sDeletePreviews = LbPhoneShell::deletePreviewsOfClosedTabs;

    /**
     * Tabs may have closed: their previews go, once whatever is changing the spaces and their tabs
     * is done. The app's, not a window's: a window may be going with them.
     */
    private static void deletePreviewsLater() {
        Handler handler = ThreadUtils.getUiThreadHandler();
        handler.removeCallbacks(sDeletePreviews);
        handler.post(sDeletePreviews);
    }

    /**
     * Deletes the previews of the tabs that are gone from every space, however they went (closed
     * here or on another device, archived, or with their space or profile).
     */
    private static void deletePreviewsOfClosedTabs() {
        Set<String> kept = new HashSet<>();
        for (Space space : SpaceStore.spaces()) {
            kept.addAll(List.of(SpaceStore.tabSyncIds(space.id)));
        }
        // What the windows show may not be saved yet.
        for (LbPhoneShell shell : sShells.values()) {
            if (!shell.mRestored || shell.mModelsGone) continue;
            for (TabInfo tab : shell.snapshot()) kept.add(tab.syncId);
        }
        TabPreviews.get().keepOnly(kept);
    }

    private org.chromium.chrome.browser.ui.favicon.@Nullable FaviconHelper mFavicons;

    /**
     * {@code url}'s favicon, {@code sizePx} square, from the pages visited on this device (the
     * incognito profile's for {@code incognito}), or nothing: home's rows and cards draw the
     * site's initial until it comes.
     */
    void loadFavicon(
            String url, int sizePx, boolean incognito, Callback<@Nullable Bitmap> callback) {
        if (!mRestored) return;
        Profile profile = mSelector.getModel(incognito).getProfile();
        if (profile == null) return;
        GURL gurl = new GURL(url);
        if (GURL.isEmptyOrInvalid(gurl)) return;
        if (mFavicons == null) {
            mFavicons = new org.chromium.chrome.browser.ui.favicon.FaviconHelper();
        }
        mFavicons.getLocalFaviconImageForURL(
                profile, gurl, sizePx, /* fallbackToHost= */ true,
                (image, iconUrl) -> callback.onResult(image));
    }

    /**
     * Home's ✕ on tab {@code tabId}: closes it as its hold menu's Close does, so a pinned tab
     * goes to sleep and a sleeping one is removed; an incognito tab ({@code incognito}) closes.
     */
    void closeFromHome(int tabId, boolean incognito) {
        // Closing the shown tab shows another; home stays all the same (noteClosing, updateHome).
        if (!incognito) {
            onHoldMenu(tabId, HoldMenu.Action.CLOSE, "");
            return;
        }
        TabModel model = mSelector.getModel(/* incognito= */ true);
        Tab tab = model.getTabById(tabId);
        if (tab == null) return;
        model.getTabRemover()
                .closeTabs(
                        TabClosureParams.closeTab(tab).allowUndo(false).build(),
                        /* allowDialog= */ false);
    }

    /**
     * Home's ✕ on {@code tab}, listed at {@code index} on the page of a space this window doesn't
     * show, {@code spaceId}: closed in the window that shows the space, as that window's own ✕
     * does; a space no window shows loses it from its saved tabs, unless one is about to show it.
     */
    void closeInSpace(String spaceId, int index, TabInfo tab) {
        LbPhoneShell owner = openIn(spaceId);
        if (owner != null) {
            List<TabInfo> open = owner.snapshot();
            int at = SpaceTabs.indexOfTab(open, index, tab);
            if (at >= 0 && !SpaceTabs.sleptSince(tab, open.get(at))) {
                owner.closeFromAnotherHome(open.get(at), this);
            }
        } else if (!windowRestoring(spaceId)) {
            List<SpaceStore.SavedTab> saved = SpaceStore.tabs(spaceId);
            List<TabInfo> tabs = SpaceTabs.fromSaved(saved);
            int at = SpaceTabs.indexOfTab(tabs, index, tab);
            if (at >= 0 && !SpaceTabs.sleptSince(tab, tabs.get(at))) {
                SpaceStore.writeTabs(spaceId, SpaceTabs.without(saved, at));
                deletePreviewsLater();
            }
        }
        refreshHomes();
    }

    /**
     * The home of window {@code from} closes {@code tab} of this one, which is behind it: as this
     * one's own ✕ does, but without Chromium's question for a group's last tab, which nobody would
     * see here; without leaving the incognito tabs or their page, if shown; and saved at once, since
     * leaving the app saves only the window in front. Asking a pinned tab's page brings this window
     * to the front with its question: {@code from} is brought back once the page is left.
     */
    private void closeFromAnotherHome(TabInfo tab, LbPhoneShell from) {
        Tab open = regularModel().getTabById(tab.id);
        if (open == null) return;
        Runnable closed =
                () -> {
                    saveNow();
                    if (isInFront() && !from.isInFront() && !from.mModelsGone) bringToFront(from);
                };
        if (mSleeper.outcomeOf(open) == CloseOutcome.CLOSE) {
            closeForGood(open);
            closed.run();
        } else {
            sleepClosed(List.of(open), closed);
        }
    }

    /** Whether the window is one the user can act in just now. */
    private boolean isInFront() {
        return ApplicationStatus.getStateForActivity(mActivity) == ActivityState.RESUMED;
    }

    /**
     * Notes that the shown tab is closing, among {@code closing}: Chromium tells before it shows
     * the next tab, and only once any question it asks first (a group's last tab) is answered.
     */
    private void noteClosing(List<Tab> closing) {
        Tab shown = mSelector.getCurrentTab();
        if (shown == null || !closing.contains(shown)) return;
        // A new tab's home doesn't list its own tab, so its close isn't home's (Back, leaveNewTab).
        if (mAllTabs != null && mAllTabs.isShown() && mAllTabs.isForNewTab()) return;
        noteShownTabClosing();
    }

    /**
     * Notes that the shown tab is going, for updateHome, which keeps home over the tab shown next
     * and ends the note. The next tab is shown in the same task; where none is (the last tab
     * closed), the note ends with the task.
     */
    private void noteShownTabClosing() {
        mShownTabClosing = true;
        mHandler.post(() -> mShownTabClosing = false);
    }

    /**
     * Whether Chromium selected the shown tab again because a tab of the other model closed:
     * nothing changed for home then (mModelSelected follows a switch of models). A tap on the shown
     * tab's card selects it again too, and that takes home away.
     */
    private static boolean reselectedOnClose(Tab tab, @TabSelectionType int type, int lastId) {
        return type == TabSelectionType.FROM_CLOSE && lastId == tab.getId();
    }

    /**
     * Shows home's tabs again once a close is done: Chromium tells of it before the tabs go, and
     * may make it after a question, when nothing else would redraw home.
     */
    private void refreshHomeAfterClose() {
        mHandler.post(LbPhoneShell::refreshHomes);
    }

    /** Whether the shown tab is closing (noteClosing). */
    private boolean mShownTabClosing;

    // The incognito tabs went in this task, as the regular ones were selected: brings them back.
    private @Nullable Runnable mIncognitoLeft;

    // Brings back what a pinned tab took the place of as it was shown for its page's question, home
    // or the incognito tabs, once the close's pages are left (sleepClosed). Null if nothing comes
    // back, as once another tab was opened.
    private @Nullable Runnable mLeftToAsk;

    // Home is selecting Chromium's incognito or regular tabs for its page (selectModelUnderHome).
    private boolean mHomeSwitchingModels;

    /** The search screen's tab rows for {@code query} (docs/ux.md §10), from every space. */
    List<TabSuggestions.Row> searchRows(String query) {
        List<TabSuggestions.Row> rows = new ArrayList<>();
        // Incognito searches show no regular tabs.
        if (!mRestored || mSelector.isIncognitoSelected()) return rows;
        Map<String, Space> spaces = new HashMap<>();
        for (Space space : spaces()) spaces.put(space.id, space);
        int shown = regularModel().index();
        for (SearchTabs.Entry entry : SearchTabs.pick(query, searchEntries(), shown)) {
            Space space = spaces.get(entry.spaceId);
            String host = GURL.isEmptyOrInvalid(new GURL(entry.url)) ? entry.url
                    : new GURL(entry.url).getHost();
            String where = space == null ? host : space.icon + " " + space.name + " · " + host;
            rows.add(
                    new TabSuggestions.Row(
                            entry.title.isEmpty() ? host : entry.title,
                            where,
                            () -> {
                                mSelector.selectModel(/* incognito= */ false);
                                showTab(entry.spaceId, entry.index, entry.url);
                            }));
        }
        // The archived tabs this window lists, as Archived tabs does: its profile's, also those of
        // its deleted spaces (lb::ArchiveOfProfile).
        List<ArchiveStore.Entry> archive = ArchiveStore.readForProfile(mWindowProfile);
        for (ArchiveStore.Entry entry : SearchTabs.pickArchived(query, archive)) {
            String host = TabNames.siteOf(entry.url);
            if (host.isEmpty()) host = entry.url;
            String[] ids = ArchiveStore.rowIds(archive, entry.row);
            rows.add(
                    new TabSuggestions.Row(
                            entry.displayTitle.isEmpty() ? host : entry.displayTitle,
                            mActivity.getString(R.string.lb_search_archived, host),
                            () -> restoreArchived(ids)));
        }
        return rows;
    }

    /**
     * The tabs search looks through: the shown space's, then the other spaces' in the spaces'
     * order, as the sidebar lists them.
     */
    List<SearchTabs.Entry> searchEntries() {
        List<SearchTabs.Entry> entries = new ArrayList<>();
        List<TabInfo> here = snapshot();
        for (int i = 0; i < here.size(); i++) entries.add(entry(mSpaceId, i, here.get(i)));
        for (Space space : spaces()) {
            // Another profile's spaces' tabs aren't listed, as on the desktop.
            if (space.id.equals(mSpaceId)
                    || !Matching.listsSpaceTabs(mWindowProfile, space.profile)) {
                continue;
            }
            List<TabInfo> saved = tabsOfSpace(space.id);
            for (int i = 0; i < saved.size(); i++) entries.add(entry(space.id, i, saved.get(i)));
        }
        return entries;
    }

    private static SearchTabs.Entry entry(String spaceId, int index, TabInfo tab) {
        return new SearchTabs.Entry(
                spaceId,
                index,
                TabNames.titleToShow(tab.custom, tab.title, tab.asleep),
                tab.title,
                tab.url);
    }

    /** A new tab in the shown space, from the all-tabs view's ＋. */
    void openNewTab(boolean incognito) {
        mSelector.getModel(incognito)
                .getTabCreator()
                .createNewTab(
                        new LoadUrlParams("chrome-native://newtab/"),
                        TabLaunchType.FROM_CHROME_UI,
                        null);
    }

    /** Carries out a hold-menu choice on the shown space's tab {@code tabId}. */
    void onHoldMenu(int tabId, HoldMenu.Action action, String target) {
        TabModel model = regularModel();
        Tab tab = model.getTabById(tabId);
        if (tab == null) return;
        TabExtra extra = extra(tab);
        switch (action) {
            case PIN -> model.pinTab(tabId, /* showUngroupDialog= */ false);
            case UNPIN -> model.unpinTab(tabId);
            case USE_PAGE_AS_LINK ->
                    extra.custom = TabNames.withPinnedUrl(extra.custom, tab.getUrl().getSpec());
            case MOVE_TO_SPACE -> moveToSpace(tab, target);
            case SEND_TO_DEVICE -> chooseDeviceFor(tabId);
            case ADD_TO_NEW_GROUP -> {
                if (tab.getIsPinned()) {
                    // A group of its own, as the desktop's: unnamed, grey, expanded.
                    extra.pinnedGroupId = newPinnedGroupId();
                    extra.pinnedGroupTitle = "";
                    extra.pinnedGroupColor = 0;
                    extra.pinnedGroupCollapsed = false;
                    normalizePinnedGroups();
                } else {
                    model.createSingleTabGroup(tab);
                }
            }
            case ADD_TO_GROUP -> addToGroup(tab, target);
            case REMOVE_FROM_GROUP -> {
                if (tab.getIsPinned()) {
                    leavePinnedGroup(tab);
                } else {
                    List<Tab> one = new ArrayList<>();
                    one.add(tab);
                    model.getTabUngrouper()
                            .ungroupTabs(one, /* trailing= */ true, /* allowDialog= */ false);
                }
            }
            case CLOSE ->
                    model.getTabRemover()
                            .closeTabs(
                                    TabClosureParams.closeTab(tab).allowUndo(false).build(),
                                    /* allowDialog= */ true);
            default -> {}
        }
        scheduleSave();
    }

    /**
     * Shows tab {@code tab}'s hold menu at {@code anchor} (home's, and the tablet sidebar's rows'):
     * HoldMenu's items, carried out by onHoldMenu; {@code after} runs once a choice is acted on.
     */
    boolean showHoldMenu(View anchor, TabInfo tab, Runnable after) {
        List<String> spaceIds = new ArrayList<>();
        List<String> spaceLabels = new ArrayList<>();
        for (Space space : spaces()) {
            if (space.id.equals(mSpaceId)) continue;
            spaceIds.add(space.id);
            spaceLabels.add(spaceLabel(space));
        }
        boolean left = TabNames.hasLeftPinnedUrl(tab.custom, tab.url);
        List<HoldMenu.Item> items =
                HoldMenu.items(
                        tab,
                        spaceIds,
                        spaceLabels,
                        groupsFor(tab.pinned),
                        TabNames.menuItems(tab.pinned, left),
                        canSendPage(tab.url));
        PopupMenu popup = new PopupMenu(mActivity, anchor);
        Menu menu = popup.getMenu();
        for (int i = 0; i < items.size(); i++) {
            HoldMenu.Item item = items.get(i);
            String label =
                    !item.label.isEmpty()
                            ? item.label
                            : item.action == HoldMenu.Action.CLOSE
                                    ? mActivity.getString(holdCloseLabel(tab.pinned, tab.asleep))
                                    : holdMenuLabel(item.action);
            if (item.targetIds.isEmpty()) {
                menu.add(Menu.NONE, i, i, label).setEnabled(item.enabled);
                continue;
            }
            SubMenu sub = menu.addSubMenu(Menu.NONE, i, i, label);
            for (int t = 0; t < item.targetIds.size(); t++) {
                final String target = item.targetIds.get(t);
                sub.add(item.targetLabels.get(t))
                        .setOnMenuItemClickListener(
                                m -> {
                                    act(tab, item.action, target, after);
                                    return true;
                                });
            }
        }
        popup.setOnMenuItemClickListener(
                m -> {
                    int i = m.getItemId();
                    if (i < 0 || i >= items.size() || !items.get(i).targetIds.isEmpty()) {
                        return false;
                    }
                    act(tab, items.get(i).action, "", after);
                    return true;
                });
        popup.show();
        return true;
    }

    private void act(TabInfo tab, HoldMenu.Action action, String target, Runnable after) {
        switch (action) {
            case RENAME ->
                    TextPrompt.show(
                            mActivity,
                            mDialogs,
                            mActivity.getString(R.string.lb_rename_tab),
                            TabNames.titleToShow(tab.custom, tab.title, tab.asleep),
                            typed -> {
                                renameTab(tab.id, typed);
                                return true;
                            });
            case EDIT_LINK ->
                    TextPrompt.show(
                            mActivity,
                            mDialogs,
                            mActivity.getString(R.string.lb_edit_link),
                            tab.custom.pinnedUrl,
                            typed -> setTabLink(tab.id, typed));
            default -> onHoldMenu(tab.id, action, target);
        }
        after.run();
    }

    /**
     * The hold menu's Close: "Close Tab", or for a pinned tab that is awake "Close Tab (sleeps)",
     * as closing it only puts it to sleep.
     */
    static int holdCloseLabel(boolean pinned, boolean asleep) {
        return pinned && !asleep ? R.string.lb_close_tab_sleeps : R.string.lb_close_tab;
    }

    private String holdMenuLabel(HoldMenu.Action action) {
        int id =
                switch (action) {
                    case PIN -> R.string.lb_pin;
                    case UNPIN -> R.string.lb_unpin;
                    case MOVE_TO_SPACE -> R.string.lb_move_to_space;
                    case SEND_TO_DEVICE -> R.string.lb_send_to_device;
                    case ADD_TO_NEW_GROUP -> R.string.lb_add_to_new_group;
                    case ADD_TO_GROUP -> R.string.lb_add_to_group;
                    case REMOVE_FROM_GROUP -> R.string.lb_remove_from_group;
                    case CLOSE -> R.string.lb_close;
                    case RENAME -> R.string.lb_rename_tab;
                    case EDIT_LINK -> R.string.lb_edit_link;
                    case USE_PAGE_AS_LINK -> R.string.lb_use_page_as_link;
                };
        return mActivity.getString(id);
    }

    /**
     * The tablet sidebar's row for tab {@code tabId} held (docs/ux.md §10, Tablets): its hold
     * menu at {@code anchor}, as a tab's right-click menu on the desktop. False where Chromium's
     * menu stays: no shell, a phone, or a tab not of the shown space (incognito).
     */
    public static boolean showTabMenu(Activity activity, int tabId, View anchor) {
        LbPhoneShell shell = forActivity(activity);
        if (shell == null || shell.isPhone()) return false;
        for (TabInfo tab : shell.snapshot()) {
            if (tab.id == tabId) return shell.showHoldMenu(anchor, tab, () -> {});
        }
        return false;
    }

    /** Asks which space to move tab {@code tabId} to (the ⋯ menu's Move to Space). */
    void chooseSpaceFor(int tabId) {
        List<String> ids = new ArrayList<>();
        List<String> labels = new ArrayList<>();
        for (Space space : spaces()) {
            if (space.id.equals(mSpaceId)) continue;
            ids.add(space.id);
            labels.add(spaceLabel(space));
        }
        if (ids.isEmpty()) return;
        ChoicePrompt.show(
                mActivity,
                mDialogs,
                mActivity.getString(R.string.lb_move_to_space),
                labels,
                index -> onHoldMenu(tabId, HoldMenu.Action.MOVE_TO_SPACE, ids.get(index)));
    }

    /** Renames tab {@code tabId} to what was typed (empty: its page's title again). */
    void renameTab(int tabId, String typed) {
        Tab tab = regularModel().getTabById(tabId);
        if (tab == null) return;
        TabExtra extra = extra(tab);
        // The title the tab shows without its name (a pinned tab's link's, or its page's), which
        // the prompt started with.
        String untitled =
                TabNames.titleToShow(
                        extra.custom.withName(""), tab.getTitle(), extra.asleep || tab.isFrozen());
        extra.custom = extra.custom.withName(TabNames.nameFromInput(typed, untitled));
        scheduleSave();
    }

    /** Sets a pinned tab's link to the typed address; false when it isn't one. */
    boolean setTabLink(int tabId, String typed) {
        Tab tab = regularModel().getTabById(tabId);
        String url = TabNames.pinnedUrlFromInput(typed);
        if (tab == null || url == null) return false;
        TabExtra extra = extra(tab);
        extra.custom = TabNames.withPinnedUrl(extra.custom, url);
        if (tab.getWebContents() == null) {
            // Asleep (unloaded), it can't load: it goes to its new link when it is shown.
            extra.custom = TabNames.afterPinnedSleep(extra.custom, tab.getUrl().getSpec());
        } else {
            tab.loadUrl(new LoadUrlParams(url));
        }
        scheduleSave();
        return true;
    }

    private void addToGroup(Tab tab, String groupId) {
        TabModel model = regularModel();
        if (tab.getIsPinned()) {
            // It goes after the group's last tab, so the group stays whole.
            int last = -1;
            for (int i = 0; i < model.getCount(); i++) {
                Tab other = model.getTabAt(i);
                if (other != null && other != tab && extra(other).pinnedGroupId.equals(groupId)) {
                    last = i;
                }
            }
            if (groupId.isEmpty() || last < 0) return;
            joinPinnedGroup(tab, groupId);
            moveTabTo(tab, last + 1);
            normalizePinnedGroups();
            return;
        }
        for (int i = 0; i < model.getCount(); i++) {
            Tab other = model.getTabAt(i);
            Token token = other == null ? null : other.getTabGroupId();
            if (other != null && token != null && token.toString().equals(groupId)) {
                List<Tab> one = new ArrayList<>();
                one.add(tab);
                model.mergeListOfTabsToGroup(one, other, TabGroupMergeNotificationType.DONT_NOTIFY);
                return;
            }
        }
    }

    /**
     * A tab dragged on home ({@code tabId}) landed in the Pinned section ({@code pinned}) or the
     * Tabs section, after tab {@code afterTabId} (Tab.INVALID_TAB_ID: first in its section):
     * crossing sections pins or unpins it, then it moves there.
     */
    void dropTab(int tabId, boolean pinned, int afterTabId) {
        TabModel model = regularModel();
        Tab tab = model.getTabById(tabId);
        if (tab == null) return;
        if (pinned != tab.getIsPinned()) {
            onHoldMenu(tabId, pinned ? HoldMenu.Action.PIN : HoldMenu.Action.UNPIN, "");
        }
        tab = model.getTabById(tabId);
        if (tab == null) return;
        Tab after = afterTabId == Tab.INVALID_TAB_ID ? null : model.getTabById(afterTabId);
        int target;
        if (after != null && after != tab) {
            target = model.indexOf(after) + 1;
        } else {
            int pinnedCount = 0;
            for (int i = 0; i < model.getCount(); i++) {
                Tab other = model.getTabAt(i);
                if (other != null && other != tab && other.getIsPinned()) pinnedCount++;
            }
            target = pinned ? 0 : pinnedCount + (tab.getIsPinned() ? 1 : 0);
        }
        moveTabTo(tab, target);
        if (pinned) normalizePinnedGroups();
        scheduleSave();
    }

    /**
     * Moves {@code tab} to before index {@code index} of the tab model (Chromium's moveTab), as the
     * shell's own arranging, which doesn't change its group.
     */
    private void moveTabTo(Tab tab, int index) {
        mArranging = true;
        try {
            regularModel().moveTab(tab.getId(), index);
        } finally {
            mArranging = false;
        }
    }

    /** Takes pinned {@code tab} out of its group: it goes after the group, so the rest stays whole. */
    private void leavePinnedGroup(Tab tab) {
        TabModel model = regularModel();
        String group = extra(tab).pinnedGroupId;
        int last = -1;
        for (int i = 0; i < model.getCount(); i++) {
            Tab other = model.getTabAt(i);
            if (other != null && extra(other).pinnedGroupId.equals(group)) last = i;
        }
        extra(tab).pinnedGroupId = "";
        if (!group.isEmpty() && last > model.indexOf(tab)) moveTabTo(tab, last + 1);
        normalizePinnedGroups();
    }

    /**
     * Moves a tab to another space: it leaves its group, goes last in that space's area, and that
     * space opens to show it (docs/ux.md §5).
     */
    private void moveToSpace(Tab tab, String spaceId) {
        if (SpaceStore.find(spaceId) == null || spaceId.equals(mSpaceId)) return;
        TabModel model = regularModel();
        TabInfo info = info(tab, false);
        info.groupId = "";
        info.active = true;
        List<TabInfo> moved = new ArrayList<>();
        moved.add(info);
        LbPhoneShell owner = otherShowing(spaceId);
        if (owner != null) {
            // That window shows the space: the tab opens there, or its next save would drop it.
            List<Tab> made = owner.createTabs(moved);
            owner.normalizePinnedGroups();
            TabModel theirs = owner.regularModel();
            for (Tab shown : made) {
                theirs.setIndex(theirs.indexOf(shown), TabSelectionType.FROM_USER);
            }
            owner.scheduleSave();
        } else {
            SpaceStore.moveTabsIn(spaceId, SpaceTabs.toSaved(moved));
        }
        model.getTabRemover()
                .forceCloseTabs(
                        TabClosureParams.closeTab(tab)
                                .allowUndo(false)
                                .saveToTabRestoreService(false)
                                .build());
        scheduleSave();
        // The space opens, showing it: here, its window brought up, or its profile's opened.
        switchTo(spaceId);
    }

    /** The groups a tab of the given area could join, for the hold menu. */
    List<HoldMenu.Group> groupsFor(boolean pinned) {
        List<HoldMenu.Group> groups = new ArrayList<>();
        Set<String> seen = new HashSet<>();
        for (TabInfo tab : snapshot()) {
            if (tab.pinned != pinned || !tab.inGroup() || !seen.add(tab.groupId)) continue;
            String title = tab.groupTitle.isEmpty() ? mActivity.getString(R.string.lb_unnamed_group)
                    : tab.groupTitle;
            groups.add(new HoldMenu.Group(tab.groupId, title));
        }
        return groups;
    }

    /**
     * Shows the menu of the shown space's group whose first tab is {@code first}, held on home
     * (GroupMenu's items, carried out by onGroupMenu); {@code after} runs once a choice is acted
     * on.
     */
    boolean showGroupMenu(View anchor, TabInfo first, Runnable after) {
        boolean allAsleep = true;
        for (TabInfo tab : snapshot()) {
            if (tab.pinned == first.pinned && tab.groupId.equals(first.groupId) && !tab.asleep) {
                allAsleep = false;
            }
        }
        List<GroupMenu.Action> items =
                GroupMenu.items(
                        first.pinned,
                        first.pinned ? PinnedGroups.menu(allAsleep) : new ArrayList<>());
        PopupMenu popup = new PopupMenu(mActivity, anchor);
        Menu menu = popup.getMenu();
        for (int i = 0; i < items.size(); i++) {
            menu.add(Menu.NONE, i, i, mActivity.getString(groupMenuLabel(items.get(i))));
        }
        popup.setOnMenuItemClickListener(
                m -> {
                    int i = m.getItemId();
                    if (i < 0 || i >= items.size()) return false;
                    if (items.get(i) == GroupMenu.Action.RENAME) {
                        TextPrompt.show(
                                mActivity,
                                mDialogs,
                                mActivity.getString(R.string.lb_rename_group),
                                first.groupTitle,
                                typed -> {
                                    onGroupMenu(first, GroupMenu.Action.RENAME, typed);
                                    after.run();
                                    return true;
                                });
                    } else {
                        onGroupMenu(first, items.get(i), "");
                        after.run();
                    }
                    return true;
                });
        popup.show();
        return true;
    }

    private static int groupMenuLabel(GroupMenu.Action action) {
        return switch (action) {
            case RENAME -> R.string.lb_rename_group;
            case PIN -> R.string.lb_pin_group;
            case UNPIN -> R.string.lb_unpin_group;
            case UNGROUP -> R.string.lb_ungroup;
            case CLOSE -> R.string.lb_close_group;
            case REMOVE -> R.string.lb_remove_group;
            case DELETE -> R.string.lb_delete_group;
        };
    }

    /**
     * A new pinned group's id, written as Chromium writes a group's Token; made in Java, as
     * Token.createRandom needs the native library.
     */
    private static String newPinnedGroupId() {
        UUID random = UUID.randomUUID();
        return new Token(random.getMostSignificantBits(), random.getLeastSignificantBits())
                .toString();
    }

    /** The tabs of the shown space's group whose first tab is {@code first}, in order. */
    private List<Tab> groupTabs(TabInfo first) {
        TabModel model = regularModel();
        List<Tab> tabs = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab == null || tab.getIsPinned() != first.pinned) continue;
            Token token = tab.getTabGroupId();
            String group =
                    first.pinned
                            ? extra(tab).pinnedGroupId
                            : token == null ? "" : token.toString();
            if (!group.isEmpty() && group.equals(first.groupId)) tabs.add(tab);
        }
        return tabs;
    }

    /**
     * Carries out a group menu choice on the shown space's group whose first tab is {@code
     * first} (docs/ux.md §6.1); {@code name} is a rename's typed name.
     */
    void onGroupMenu(TabInfo first, GroupMenu.Action action, String name) {
        TabModel model = regularModel();
        List<Tab> tabs = groupTabs(first);
        if (tabs.isEmpty()) return;
        Token token = tabs.get(0).getTabGroupId();
        switch (action) {
            case RENAME -> {
                if (first.pinned) {
                    for (Tab tab : tabs) extra(tab).pinnedGroupTitle = name.trim();
                } else if (token != null) {
                    model.setTabGroupTitle(token, name.trim());
                }
            }
            case PIN -> {
                if (token == null) break;
                // The same group among the pinned tabs: its name, colour and collapsed state.
                String title = model.getTabGroupTitle(token);
                int color = model.getTabGroupColor(token);
                boolean collapsed = model.getTabGroupCollapsed(token);
                String id = newPinnedGroupId();
                for (Tab tab : tabs) {
                    model.pinTab(tab.getId(), /* showUngroupDialog= */ false);
                    TabExtra extra = extra(tab);
                    extra.pinnedGroupId = id;
                    extra.pinnedGroupTitle = title == null ? "" : title;
                    extra.pinnedGroupColor = color;
                    extra.pinnedGroupCollapsed = collapsed;
                }
                normalizePinnedGroups();
            }
            case UNPIN -> {
                TabExtra look = extra(tabs.get(0));
                String title = look.pinnedGroupTitle;
                int color = look.pinnedGroupColor;
                boolean shown = false;
                for (Tab tab : tabs) shown |= model.indexOf(tab) == model.index();
                // Last first: each goes first among the today tabs, so they keep their order.
                for (int i = tabs.size() - 1; i >= 0; i--) model.unpinTab(tabs.get(i).getId());
                Tab head = tabs.get(0);
                model.createSingleTabGroup(head);
                if (tabs.size() > 1) {
                    model.mergeListOfTabsToGroup(
                            tabs.subList(1, tabs.size()),
                            head,
                            TabGroupMergeNotificationType.DONT_NOTIFY);
                }
                Token made = head.getTabGroupId();
                if (made != null) {
                    model.setTabGroupTitle(made, title);
                    model.setTabGroupColor(made, color);
                    // Expanded if it holds the shown tab.
                    model.setTabGroupCollapsed(made, look.pinnedGroupCollapsed && !shown);
                }
            }
            case UNGROUP -> {
                if (first.pinned) {
                    for (Tab tab : tabs) extra(tab).pinnedGroupId = "";
                    normalizePinnedGroups();
                } else {
                    model.getTabUngrouper()
                            .ungroupTabs(tabs, /* trailing= */ true, /* allowDialog= */ false);
                }
            }
            case CLOSE, REMOVE -> {
                // Close Group puts the awake ones to sleep, together; Remove Group, once all sleep,
                // closes them for good.
                boolean[] asleep = new boolean[tabs.size()];
                for (int i = 0; i < asleep.length; i++) {
                    asleep[i] = info(tabs.get(i), /* active= */ false).asleep;
                }
                PinnedGroups.Close close = PinnedGroups.close(asleep);
                // The menu was drawn before the tabs changed: its item does no more than it said.
                if (close.remove != (action == GroupMenu.Action.REMOVE)) break;
                List<Tab> closing = new ArrayList<>();
                for (int i : close.tabs) closing.add(tabs.get(i));
                if (close.remove) {
                    for (Tab tab : closing) closeForGood(tab);
                } else {
                    sleepClosed(closing, () -> {});
                }
            }
            case DELETE -> {
                // For good: not kept behind as a hidden saved group.
                model.getTabRemover()
                        .closeTabs(
                                TabClosureParams.closeTabs(tabs)
                                        .allowUndo(false)
                                        .hideTabGroups(false)
                                        .build(),
                                /* allowDialog= */ false);
            }
        }
        scheduleSave();
    }

    /** Collapses or expands a group of the shown space. */
    void toggleGroup(TabInfo first) {
        TabModel model = regularModel();
        if (first.pinned) {
            for (int i = 0; i < model.getCount(); i++) {
                Tab tab = model.getTabAt(i);
                if (tab == null) continue;
                TabExtra extra = extra(tab);
                if (extra.pinnedGroupId.equals(first.groupId)) {
                    extra.pinnedGroupCollapsed = !first.groupCollapsed;
                }
            }
        } else {
            Tab tab = model.getTabById(first.id);
            Token token = tab == null ? null : tab.getTabGroupId();
            if (token != null) model.setTabGroupCollapsed(token, !first.groupCollapsed);
        }
        saveNow();
    }
}
