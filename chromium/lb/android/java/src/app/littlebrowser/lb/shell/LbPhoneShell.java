// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.app.Application;
import android.content.Context;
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

import org.chromium.base.ApiCompatibilityUtils;
import org.chromium.base.Callback;
import org.chromium.base.ContextUtils;
import org.chromium.base.ResettersForTesting;
import org.chromium.base.Token;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabCreationState;
import org.chromium.chrome.browser.tab.TabLaunchType;
import org.chromium.chrome.browser.tab.TabObscuringHandler;
import org.chromium.chrome.browser.tab.TabObserver;
import org.chromium.chrome.browser.tab.TabSelectionType;
import org.chromium.chrome.browser.tab_ui.TabContentManager;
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
import app.littlebrowser.lb.tabs.TabRules;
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
    // How long after a page loads its preview is taken, so it has drawn.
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

    private final Activity mActivity;
    private final TabModelSelector mSelector;
    private final BottomSheetController mSheets;
    private final ModalDialogManager mDialogs;
    private final @Nullable View mSpaceButton;
    private final Supplier<@Nullable TabContentManager> mPreviews;
    private final @Nullable TabObscuringHandler mObscuring;
    // The profile this window shows (Profiles.WINDOW_EXTRA), and so the spaces it shows.
    private final String mWindowProfile;
    // The all-tabs view's previews, in memory only (docs/ux.md §10).
    private final TabPreviews mTabPreviews = new TabPreviews();
    // The ⋯ menu's Import bookmarks…, into this window's profile.
    private final ImportBookmarks mImportBookmarks;
    private final Runnable mCaptureShown = () -> capturePreview(null);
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
                }
            };
    private boolean mFirstRunAsked;
    private @Nullable SearchEngineScreen mSearchEngineScreen;
    private @Nullable AutoArchiveScreen mAutoArchiveScreen;
    private @Nullable AutoPipScreen mAutoPipScreen;
    private @Nullable BrowserLockScreen mBrowserLockScreen;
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
    // Android made this window again from its saved state (after a configuration change or the
    // process was ended): the space it opened for (SPACE_EXTRA) is no longer the one it shows.
    private final boolean mRecreated;
    private String mSpaceId = "";
    private boolean mRestored;
    // The window opened with no space free and is closing (handOverTo): it isn't the profile's.
    private boolean mHandingOver;
    private boolean mSwitching;
    // Chromium has destroyed the window's tab models: there is nothing left to save.
    private boolean mModelsGone;
    // The shell is moving pinned tabs itself (a pinned group's tabs side by side).
    private boolean mArranging;
    private @Nullable AllTabsView mAllTabs;

    /** What a tab keeps besides Chromium's state. */
    static final class TabExtra {
        TabNames.Custom custom = TabNames.Custom.NONE;
        String pinnedGroupId = "";
        String pinnedGroupTitle = "";
        int pinnedGroupColor;
        boolean pinnedGroupCollapsed;
        boolean asleep;
        boolean hidden;
        // The id sync knows the tab by: a today tab's from giveTodayTabsSyncIds, a pinned tab's
        // from sync (its record's); kept as the tab is pinned or unpinned.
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
                }

                @Override
                public void onPageLoadFinished(Tab tab, GURL url) {
                    extra(tab).asleep = false;
                    scheduleSave();
                    // The shown page's preview, once it has drawn.
                    if (tab == mSelector.getCurrentTab()) {
                        mHandler.removeCallbacks(mCaptureShown);
                        mHandler.postDelayed(mCaptureShown, PREVIEW_DELAY_MS);
                    }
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
                    extra.hidden = false;
                    // Shown, it loads: it no longer sleeps, though its page hasn't loaded yet.
                    extra.asleep = false;
                    if (TabNames.loadsLinkWhenShown(extra.custom)) {
                        tab.loadUrl(new LoadUrlParams(extra.custom.pinnedUrl));
                    }
                    extra.custom = TabNames.shown(extra.custom);
                    scheduleSave();
                    if (!reselectedOnClose(tab, type, lastId)) {
                        updateHome(/* shownTabChanged= */ true);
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
        }
        updateSidebarToolbar();
        updateLoadProgress(/* shownTabChanged= */ true);
    }

    // The incognito tabs shown, or the regular ones again: home follows.
    private final Callback<TabModel> mModelSelected =
            model -> {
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
                    mModelsGone = true;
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
            @Nullable TabObscuringHandler obscuring,
            boolean recreated) {
        mActivity = activity;
        mRecreated = recreated;
        mSelector = selector;
        mSheets = sheets;
        mDialogs = dialogs;
        mSpaceButton = spaceButton;
        mPreviews = previews;
        mObscuring = obscuring;
        mWindowProfile = Profiles.windowProfile(activity.getIntent());
        mImportBookmarks = new ImportBookmarks(activity, () -> regularModel().getProfile());
    }

    /**
     * The shell of {@code activity}, made once its tab model and views exist. On tablets too:
     * spaces work the same there, and Chromium's vertical tabs show them in the sidebar layout
     * (SidebarSpaces; docs/ux.md §10, Tablets). Not in an incognito window, which has no space
     * (phone-shell.patch). {@code previews} captures the cards' page previews; {@code obscuring}
     * is told while home covers the page; {@code recreated}: Android made the window again from
     * its saved state.
     */
    public static @Nullable LbPhoneShell create(
            Activity activity,
            TabModelSelector selector,
            BottomSheetController sheets,
            ModalDialogManager dialogs,
            @Nullable View spaceButton,
            Supplier<@Nullable TabContentManager> previews,
            @Nullable TabObscuringHandler obscuring,
            boolean recreated) {
        LbPhoneShell shell =
                new LbPhoneShell(
                        activity,
                        selector,
                        sheets,
                        dialogs,
                        spaceButton,
                        previews,
                        obscuring,
                        recreated);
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
        return create(activity, selector, sheets, dialogs, spaceButton, previews, null, false);
    }

    private void start() {
        mLoadProgressLine = LoadProgressLine.attach(mActivity);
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
        if (decor.hasWindowFocus()) maybeAskFirstRunQuestions();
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
     * the Play Store.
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
                                        if (prefs != null) {
                                            PasswordManagerScreen.maybeShow(mActivity, prefs);
                                        }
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
        new SpacesSheet(mActivity, this, mSheets, mDialogs).show();
        return true;
    }

    ModalDialogManager dialogs() {
        return mDialogs;
    }

    TabModelSelector selector() {
        return mSelector;
    }

    /** The saved tabs of a space that isn't shown, for its page in the all-tabs view. */
    List<TabInfo> savedTabsOf(String spaceId) {
        return SpaceTabs.fromSaved(SpaceStore.tabs(spaceId));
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
            owner.showTab(spaceId, index, url);
            bringToFront(owner);
            return;
        }
        boolean open = spaceId.equals(mSpaceId);
        if (!open && SpaceTabs.indexOfTab(savedTabsOf(spaceId), index, url) < 0) return;
        switchTo(spaceId);
        if (!spaceId.equals(mSpaceId)) return;
        List<TabInfo> tabs = snapshot();
        int found = SpaceTabs.indexOfTab(tabs, index, url);
        // An open tab may have gone on to another page since it was listed.
        if (found < 0 && open && index >= 0 && index < tabs.size()) found = index;
        if (found >= 0) regularModel().setIndex(found, TabSelectionType.FROM_USER);
    }

    /**
     * The page preview of tab {@code tabId} (docs/ux.md §10: cards with page previews), from
     * memory; null when there is none yet. The card scales it to {@code width} by {@code height}.
     */
    void loadPreview(int tabId, int width, int height, Callback<@Nullable Bitmap> callback) {
        callback.onResult(mTabPreviews.get(tabId));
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
        mHandler.post(
                () -> {
                    if (mAllTabs != null) mAllTabs.refresh();
                });
    }

    /** Whether the shown tab is closing (noteClosing). */
    private boolean mShownTabClosing;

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
            String host = TabInfo.siteOf(entry.url);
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
     * The tabs search looks through: the shown space's, then the other spaces' saved ones in the
     * spaces' order, as the sidebar lists them.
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
            List<TabInfo> saved = savedTabsOf(space.id);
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
                // One at a time, as a pinned tab closes (handleClose): Close Group puts the awake
                // ones to sleep; Remove Group, once all sleep, closes them for good.
                for (Tab tab : tabs) {
                    boolean asleep = extra(tab).asleep || tab.isFrozen();
                    if (action == GroupMenu.Action.CLOSE && asleep) continue;
                    model.getTabRemover()
                            .closeTabs(
                                    TabClosureParams.closeTab(tab).allowUndo(false).build(),
                                    /* allowDialog= */ true);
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
