// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.graphics.Bitmap;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.View;
import android.view.ViewTreeObserver;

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
import org.chromium.chrome.browser.tab.TabObserver;
import org.chromium.chrome.browser.tab.TabSelectionType;
import org.chromium.chrome.browser.tab_ui.TabContentManager;
import org.chromium.chrome.browser.tabmodel.TabClosureParams;
import org.chromium.chrome.browser.tabmodel.TabGroupMergeNotificationType;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabModelObserver;
import org.chromium.chrome.browser.tabmodel.TabModelSelector;
import org.chromium.chrome.browser.tabmodel.TabModelSelectorObserver;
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
import app.littlebrowser.lb.search.TabSuggestions;
import app.littlebrowser.lb.spaces.ArchiveStore;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;
import app.littlebrowser.lb.sync.Sync;
import app.littlebrowser.lb.tabs.PinnedGroups;
import app.littlebrowser.lb.tabs.TabNames;
import app.littlebrowser.lb.tabs.TabRules;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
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

    static void setWindowMoverForTesting(WindowMover mover) {
        sWindowMover = mover;
        ResettersForTesting.register(
                () -> {
                    sWindowMover = ANDROID_MOVER;
                    sOpening.clear();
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
    // The bar's address typed in (the search screen up): home over a page goes, a new tab's home
    // steps aside meanwhile (Home.typingDismisses).
    private final ViewTreeObserver.OnGlobalFocusChangeListener mTypingListener =
            (oldFocus, newFocus) -> {
                AllTabsView home = this.mAllTabs;
                if (home == null) return;
                boolean typing = isAddress(newFocus);
                if (typing && Home.typingDismisses(home.isForNewTab())) {
                    home.dismiss();
                } else {
                    home.setTyping(typing);
                }
            };
    // A bottom sheet open (the spaces sheet, a Peek): home steps aside, or it would cover it.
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
        // The id sync knows a today tab by (giveTodayTabsSyncIds).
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
                    TabExtra extra = extra(tab);
                    extra.hidden = false;
                    // Shown, it loads: it no longer sleeps, though its page hasn't loaded yet.
                    extra.asleep = false;
                    if (TabNames.loadsLinkWhenShown(extra.custom)) {
                        tab.loadUrl(new LoadUrlParams(extra.custom.pinnedUrl));
                    }
                    extra.custom = TabNames.shown(extra.custom);
                    scheduleSave();
                    updateHome(/* shownTabChanged= */ true);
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
                    extra.pinnedGroupId = "";
                    // Pinned, its today tab record was deleted, and a deleted record never comes
                    // back: unpinned, it is a new today tab, with a new sync id at the next save.
                    extra.syncId = "";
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
                    for (Tab tab : tabs) forget(tab);
                    scheduleSave();
                }

                @Override
                public void willCloseTab(Tab tab, boolean didCloseAlone) {
                    forget(tab);
                    scheduleSave();
                }
            };

    /**
     * Background tabs opened in incognito: only the notice; incognito tabs belong to no space. An
     * incognito tab shown takes away home.
     */
    private final TabModelObserver mIncognitoObserver =
            new TabModelObserver() {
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
                    updateHome(/* shownTabChanged= */ true);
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
                updateHome(true);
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

    private LbPhoneShell(
            Activity activity,
            TabModelSelector selector,
            BottomSheetController sheets,
            ModalDialogManager dialogs,
            @Nullable View spaceButton,
            Supplier<@Nullable TabContentManager> previews,
            boolean recreated) {
        mActivity = activity;
        mRecreated = recreated;
        mSelector = selector;
        mSheets = sheets;
        mDialogs = dialogs;
        mSpaceButton = spaceButton;
        mPreviews = previews;
        mWindowProfile = Profiles.windowProfile(activity.getIntent());
        mImportBookmarks = new ImportBookmarks(activity, () -> regularModel().getProfile());
    }

    /**
     * The shell of {@code activity}, made once its tab model and views exist. On tablets too:
     * spaces work the same there, and Chromium's vertical tabs show them in the sidebar layout
     * (SidebarSpaces; docs/ux.md §10, Tablets). Not in an incognito window, which has no space
     * (phone-shell.patch). {@code previews} captures the cards' page previews; {@code recreated}:
     * Android made the window again from its saved state.
     */
    public static @Nullable LbPhoneShell create(
            Activity activity,
            TabModelSelector selector,
            BottomSheetController sheets,
            ModalDialogManager dialogs,
            @Nullable View spaceButton,
            Supplier<@Nullable TabContentManager> previews,
            boolean recreated) {
        LbPhoneShell shell =
                new LbPhoneShell(
                        activity, selector, sheets, dialogs, spaceButton, previews, recreated);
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
        return create(activity, selector, sheets, dialogs, spaceButton, previews, false);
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
        if (mSelector.isTabStateInitialized()) onRestored();
        View decor = mActivity.getWindow().getDecorView();
        decor.getViewTreeObserver().addOnWindowFocusChangeListener(mFocusListener);
        decor.getViewTreeObserver().addOnGlobalFocusChangeListener(mTypingListener);
        mSheets.addObserver(mSheetObserver);
        if (decor.hasWindowFocus()) maybeAskFirstRunQuestions();
        // The tab shown already, if any: its load and the sidebar's toolbar follow it.
        watchShownTab();
    }

    /**
     * This window came to the front: it is its profile's window to open again, and the one
     * Recents lists (the other profiles' windows are hidden there).
     */
    private void onInFront() {
        if (mHandingOver) return;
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
     * its search engine, then, once that is settled, auto-archive (once per browser), then its
     * password manager, last as it may end in the Play Store.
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
                            askAutoArchive(
                                    () -> {
                                        PrefService prefs = profilePrefs();
                                        if (prefs != null) {
                                            PasswordManagerScreen.maybeShow(mActivity, prefs);
                                        }
                                    });
                        });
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

    @Nullable AutoArchiveScreen autoArchiveScreenForTesting() {
        return mAutoArchiveScreen;
    }

    /**
     * The window is going. Its tabs were saved when Chromium destroyed its tab models (which
     * happens first); saving here would save none.
     */
    public void destroy() {
        mHandler.removeCallbacksAndMessages(null);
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
        regularModel().removeObserver(mModelObserver);
        mSelector.getModel(/* incognito= */ true).removeObserver(mIncognitoObserver);
        mSelector.removeObserver(mSelectorObserver);
        var models = mSelector.getCurrentTabModelSupplier();
        if (models != null) models.removeObserver(mModelSelected);
        for (Tab tab : new ArrayList<>(mObservedTabs)) unobserve(tab);
        if (mShownTab != null) {
            mShownTab.removeObserver(mShownTabObserver);
            mShownTab = null;
        }
        if (mAllTabs != null) mAllTabs.dismiss();
        if (mSearchEngineScreen != null) mSearchEngineScreen.abandon();
        if (mAutoArchiveScreen != null) mAutoArchiveScreen.abandon();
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
     * view instead and returns true, or false where the shell doesn't run (tablets).
     */
    public static boolean showAllTabs(@Nullable Activity activity) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        if (shell == null) return false;
        shell.openAllTabs();
        return true;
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

    /** One of the shell's ⋯ menu items: its id and its label's string resource. */
    public static final class MenuItem {
        public final int id;
        public final int title;

        MenuItem(int id, int title) {
            this.id = id;
            this.title = title;
        }
    }

    /**
     * The shell's items for the ⋯ menu of {@code context}'s window showing {@code tab}: Pin or
     * Unpin, Move to Space when there is another space, Send to device for a web page with sync
     * on and another device in the group, Archived tabs and Archive now. None where no shell runs
     * (tablets) or for an incognito tab. The menu adds them, and hands a chosen one to {@link #onMenuItem}.
     */
    public static List<MenuItem> menuItems(@Nullable Context context, @Nullable Tab tab) {
        Activity activity = context == null ? null : ContextUtils.activityFromContext(context);
        List<MenuItem> items = new ArrayList<>();
        if (activity == null || !sShells.containsKey(activity) || tab == null || tab.isIncognito()) {
            return items;
        }
        items.add(
                new MenuItem(
                        R.id.lb_menu_pin, tab.getIsPinned() ? R.string.lb_unpin : R.string.lb_pin));
        if (SpaceStore.spaces().size() > 1) {
            items.add(new MenuItem(R.id.lb_menu_move_to_space, R.string.lb_move_to_space));
        }
        GURL url = tab.getUrl();
        if (url != null && Sync.canSend(url.getSpec()) && !Sync.sendTargets().isEmpty()) {
            items.add(new MenuItem(R.id.lb_menu_send_to_device, R.string.lb_send_to_device));
        }
        items.add(new MenuItem(R.id.lb_menu_archived_tabs, R.string.lb_archived_tabs));
        items.add(new MenuItem(R.id.lb_menu_archive_now, R.string.lb_archive_now));
        items.add(new MenuItem(R.id.lb_menu_import_bookmarks, R.string.lb_import_bookmarks));
        return items;
    }

    /**
     * A ⋯ menu item was chosen in {@code activity}: carries out the shell's own (R.id.lb_menu_*)
     * and returns true, false for Chromium's.
     */
    public static boolean onMenuItem(@Nullable Activity activity, int id) {
        LbPhoneShell shell = activity == null ? null : sShells.get(activity);
        if (shell == null
                || (id != R.id.lb_menu_pin
                        && id != R.id.lb_menu_move_to_space
                        && id != R.id.lb_menu_send_to_device
                        && id != R.id.lb_menu_archived_tabs
                        && id != R.id.lb_menu_archive_now
                        && id != R.id.lb_menu_import_bookmarks)) {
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
        if (tab == null || tab.isIncognito()) return true;
        if (id == R.id.lb_menu_pin) {
            shell.onHoldMenu(
                    tab.getId(), tab.getIsPinned() ? HoldMenu.Action.UNPIN : HoldMenu.Action.PIN, "");
        } else if (id == R.id.lb_menu_send_to_device) {
            shell.chooseDeviceFor(tab.getId());
        } else {
            shell.chooseSpaceFor(tab.getId());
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
    private void handOverTo(LbPhoneShell other) {
        mHandingOver = true;
        TabModel model = regularModel();
        List<TabInfo> pages = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab == null || tab.getLaunchType() == TabLaunchType.FROM_RESTORE) continue;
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
     * Chromium has restored the window's tabs: give them back their names and links. The window
     * shows a space no other window shows: the one it was opened for, else its profile's last.
     * The tabs Chromium restored are that last space's; a tab the window was opened with (a link,
     * a page moved from another window) stays, beside the space's tabs.
     */
    private void onRestored() {
        if (mRestored) return;
        mRestored = true;
        List<Space> spaces = spaces();
        PrefService prefs = profilePrefs();
        String saved = prefs == null ? "" : prefs.getString(ACTIVE_SPACE_PREF);
        String requested = null;
        try {
            // A window Android made again shows what it showed, not what it was opened for.
            if (!mRecreated) requested = mActivity.getIntent().getStringExtra(SPACE_EXTRA);
        } catch (RuntimeException e) {
            // A malformed extras bundle from another app.
        }
        Set<String> taken = shownElsewhere();
        String initial =
                ProfileSpaces.initialSpace(spaces, mWindowProfile, requested, saved, taken);
        boolean madeSpace = initial == null;
        if (initial == null) {
            LbPhoneShell other = profileWindowFor(mWindowProfile, "");
            if (other != null) {
                handOverTo(other);
                openSentWhileRestoring(other);
                return;
            }
            // The profile's first window, with no space yet (a new profile's): its first space.
            initial = newSpaceForWindow();
        }
        String from = ProfileSpaces.restoredSpace(spaces, mWindowProfile, initial, saved, taken);
        TabModel model = regularModel();
        List<Tab> restored = new ArrayList<>();
        List<Tab> launched = new ArrayList<>();
        List<String> urls = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab == null) continue;
            observe(tab);
            extra(tab).asleep = tab.isFrozen();
            if (tab.getLaunchType() == TabLaunchType.FROM_RESTORE) {
                restored.add(tab);
                urls.add(tab.getUrl().getSpec());
            } else if (!SpaceStore.isBlankUrl(tab.getUrl().getSpec())) {
                launched.add(tab);
            }
        }
        List<SpaceStore.SavedTab> records = SpaceStore.tabs(from);
        int[] match = SpaceTabs.matchRestored(records, urls);
        boolean opens = SpaceTabs.opensSavedTabs(match, records.size());
        if (!from.equals(initial)) {
            // Opened for another space: the restored tabs go back to their own space first.
            if (!opens && !restored.isEmpty()) {
                applyRecords(restored, match, records);
                List<TabInfo> infos = new ArrayList<>();
                Tab current = shownTab();
                for (Tab tab : restored) infos.add(info(tab, tab == current));
                SpaceStore.writeTabs(from, SpaceTabs.toSaved(infos));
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
        saveNow();
        archiveUnusedTabs();
        scheduleArchive();
        // A new tab shown at startup gets its home.
        updateHome(/* shownTabChanged= */ true);
        // The tab Chromium restored as shown, selected before the shell watched the models.
        watchShownTab();
        openSentWhileRestoring(this);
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
            // Another device may have used it since this one did.
            extra.lastUsedMs = Math.max(lastUsedMs(tab), record.lastUsedMs);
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
        takeSyncedPinnedTabs(records);
        takeSyncedTodayTabs(records);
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

    void saveNow() {
        mHandler.removeCallbacks(mSave);
        if (!mRestored || mModelsGone || mSpaceId.isEmpty()) return;
        giveTodayTabsSyncIds();
        SpaceStore.writeTabs(mSpaceId, SpaceTabs.toSaved(snapshot()));
        if (mAllTabs != null) mAllTabs.refresh();
    }

    /**
     * Shows the space with {@code id} (docs/ux.md §5). The current space's tabs are saved and
     * closed; the target's saved tabs come back unloaded, each loading when shown, as after a
     * restart (a phone keeps few pages loaded, §10).
     */
    void switchTo(String id) {
        if (!mRestored || id.equals(mSpaceId)) return;
        Space target = SpaceStore.find(id);
        if (target == null) return;
        // Two windows never show one space: the one showing it comes to the front instead.
        LbPhoneShell showing = otherShowing(id);
        if (showing != null) {
            bringToFront(showing);
            return;
        }
        if (ProfileSpaces.needsOtherWindow(target, mWindowProfile)) {
            showInProfileWindow(target);
            return;
        }
        saveNow();
        showSavedTabs(id, new ArrayList<>());
        PrefService prefs = profilePrefs();
        if (prefs != null) prefs.setString(ACTIVE_SPACE_PREF, mSpaceId);
        updateSpaceButton();
        saveNow();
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
        for (Space space : spaces()) {
            if (!shown.contains(space.id)) ArchiveStore.archiveSavedTabs(space.id);
        }
        archiveTabs(/* now= */ false);
    }

    /** Archive now (the ⋯ menu): the space's today tabs but the shown one go at once. */
    void archiveNow() {
        if (!mRestored || mModelsGone || mSwitching || mSpaceId.isEmpty()) return;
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
        ArchiveStore.add(mSpaceId, SpaceTabs.toSaved(archived));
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
        for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
            shell.updateSpaceButton();
            // Home's pages are the spaces in order: a reorder or rename shows there too.
            if (shell.mAllTabs != null) shell.mAllTabs.refresh();
        }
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
     * Deletes the profile in {@code dir} with its spaces and their tabs (Settings › Profiles): its
     * windows close, its spaces go, then Chromium's profile; the other windows show the spaces
     * left. Nothing if it can't be deleted (Profiles.canDelete).
     */
    static boolean deleteProfile(String dir) {
        if (!Profiles.canDelete(dir)) return false;
        for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
            if (dir.equals(shell.windowProfile())) {
                sShells.remove(shell.mActivity);
                shell.mActivity.finishAndRemoveTask();
            }
        }
        SpaceStore.removeOfProfile(dir);
        Profiles.delete(dir);
        changedEverywhere();
        return true;
    }

    void updateSpaceButton() {
        Space space = SpaceStore.find(mSpaceId);
        // The load progress line takes the shown space's colour.
        if (mLoadProgressLine != null && space != null) {
            mLoadProgressLine.setColor(SpaceStore.tint(space.hue));
        }
        if (mSpaceButton != null && space != null) SpaceButton.show(mSpaceButton, space);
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

    /** "+ New Tab" and ＋'s New tab: a new tab with the address up to type, among the tabs shown. */
    void openNewTabToType() {
        openNewTab(mSelector.isIncognitoSelected());
        focusAddress();
    }

    /** ＋'s New tab group: a new tab in a group of its own, among the tabs shown. */
    void openNewTabGroup() {
        openNewTab(mSelector.isIncognitoSelected());
        Tab tab = mSelector.getCurrentTab();
        if (tab != null) mSelector.getModel(tab.isIncognito()).createSingleTabGroup(tab);
        focusAddress();
    }

    /** ＋'s New space: the new-space dialog, as the spaces sheet's New Space. */
    void showNewSpaceDialog() {
        SidebarEdge.slideOut(mActivity);
        NewSpaceDialog.show(
                mActivity, mDialogs, Profiles.list(), windowProfile(), this::createSpace);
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
     * the one it was sent from (sync id {@code tabSyncId}), only the "From ‹device›" notice shows,
     * bringing it up; otherwise it opens as a background today tab at the end of space {@code
     * spaceId} (the shown space, if this device doesn't have that one), asleep, with the notice.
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
            info.syncId = syncId = Token.createRandom().toString();
            String space = Sync.sentTabSpace(spaceId, mSpaceId);
            List<TabInfo> sent = new ArrayList<>();
            sent.add(info);
            LbPhoneShell owner = space.equals(mSpaceId) ? this : otherShowing(space);
            // A window that is going saved its tabs last: the page joins those.
            if (owner != null && owner.mModelsGone) owner = null;
            if (owner != null) {
                owner.createTabs(sent);
                owner.scheduleSave();
            } else {
                keepSentInSavedTabs(space, info);
            }
        }
        String shown = syncId;
        BackgroundTabNotice.showSent(mActivity, from, () -> showTabWithSyncId(shown));
    }

    /** Adds sent page {@code info} at the end of space {@code space}'s saved tabs, if any. */
    private static void keepSentInSavedTabs(String space, TabInfo info) {
        if (space.isEmpty()) return;
        List<TabInfo> sent = new ArrayList<>();
        sent.add(info);
        SpaceStore.writeTabs(
                space, SpaceTabs.withMoved(SpaceStore.tabs(space), SpaceTabs.toSaved(sent).get(0)));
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
            info.syncId = Token.createRandom().toString();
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
     * has it, or, when no window shows its space, in this one switched to that space.
     */
    void showTabWithSyncId(String syncId) {
        for (LbPhoneShell shell : sShells.values()) {
            Tab tab = shell.liveTabWithSyncId(syncId);
            if (tab == null) continue;
            if (shell != this) bringToFront(shell);
            shell.showAddedTab(tab);
            return;
        }
        for (Space space : SpaceStore.spaces()) {
            for (SpaceStore.SavedTab saved : SpaceStore.tabs(space.id)) {
                if (!saved.syncId.equals(syncId)) continue;
                switchTo(space.id);
                Tab tab = liveTabWithSyncId(syncId);
                if (tab != null) showAddedTab(tab);
                return;
            }
        }
    }

    /** Asks which device to send tab {@code tabId}'s page to (the ⋯ menu's Send to device). */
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
                }

                @Override
                public void showSyncedPinnedTabs(String spaceId) {
                    for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
                        if (shell.mSpaceId.equals(spaceId)) shell.showSyncedPinnedTabs();
                    }
                }

                @Override
                public void showSyncedTodayTabs(String spaceId) {
                    for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
                        if (shell.mSpaceId.equals(spaceId)) shell.showSyncedTodayTabs();
                    }
                }

                @Override
                public void followSpace(String spaceId, String newId) {
                    for (LbPhoneShell shell : new ArrayList<>(sShells.values())) {
                        shell.followSpace(spaceId, newId);
                    }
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
     * Sync changed the saved pinned tabs of the shown space: the window's pinned tabs become
     * those, in their order, a new one asleep at its link (docs/ux.md §15). What stays on this
     * device (the page a tab shows, whether it sleeps, a group collapsed) stays.
     */
    void showSyncedPinnedTabs() {
        if (!mRestored || mModelsGone || mSwitching) return;
        takeSyncedPinnedTabs(SpaceStore.tabs(mSpaceId));
        saveNow();
    }

    /** {@link #showSyncedPinnedTabs} from the space's saved tabs {@code records}, unsaved. */
    private void takeSyncedPinnedTabs(List<SpaceStore.SavedTab> records) {
        TabModel model = regularModel();
        List<SpaceStore.SavedTab> wanted = new ArrayList<>();
        for (SpaceStore.SavedTab tab : records) {
            if (tab.pinned) wanted.add(tab);
        }
        List<Tab> live = pinnedTabs();
        String[] liveLinks = new String[live.size()];
        for (int i = 0; i < liveLinks.length; i++) {
            Tab tab = live.get(i);
            liveLinks[i] = SpaceTabs.pinnedLink(tab.getUrl().getSpec(), extra(tab).custom);
        }
        String[] wantedLinks = new String[wanted.size()];
        for (int i = 0; i < wantedLinks.length; i++) {
            wantedLinks[i] = SpaceTabs.pinnedLink(wanted.get(i));
        }
        int[] match = Sync.matchPinnedTabs(liveLinks, wantedLinks);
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
            if (!closing.isEmpty() && closing.size() == model.getCount()) {
                model.getTabCreator()
                        .createNewTab(
                                new LoadUrlParams("chrome-native://newtab/"),
                                TabLaunchType.FROM_CHROME_UI,
                                null);
            }
            if (!closing.isEmpty()) {
                model.getTabRemover()
                        .forceCloseTabs(
                                TabClosureParams.closeTabs(closing)
                                        .allowUndo(false)
                                        .saveToTabRestoreService(false)
                                        .build());
            }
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
     * Gives each today tab without a sync id, or with an earlier tab's (a copy), a new one, before
     * the space is saved: sync knows the tab by it, whatever page it shows. A blank tab isn't
     * saved, and gets none.
     */
    private void giveTodayTabsSyncIds() {
        TabModel model = regularModel();
        List<Tab> grouped = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null
                    && !tab.getIsPinned()
                    && !SpaceStore.isBlankUrl(tab.getUrl().getSpec())) {
                grouped.add(tab);
            }
        }
        if (grouped.isEmpty()) return;
        String[] ids = new String[grouped.size()];
        for (int i = 0; i < ids.length; i++) ids[i] = extra(grouped.get(i)).syncId;
        boolean[] needs = SpaceStore.needsNewSyncIds(ids);
        for (int i = 0; i < ids.length && i < needs.length; i++) {
            if (needs[i]) extra(grouped.get(i)).syncId = Token.createRandom().toString();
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

    /**
     * Sync changed the saved today tabs of the shown space: the window's today tabs and groups
     * become those, in their order, a new tab asleep at its address and one gone closed
     * (docs/ux.md §15). What stays on this device (the page a tab shows, whether it sleeps, a
     * group collapsed) stays, and a tab keeps the later of its own last use and the record's. A
     * blank tab, or one without its sync id yet, isn't synced and stays.
     */
    void showSyncedTodayTabs() {
        if (!mRestored || mModelsGone || mSwitching) return;
        takeSyncedTodayTabs(SpaceStore.tabs(mSpaceId));
        saveNow();
    }

    /** {@link #showSyncedTodayTabs} from the space's saved tabs {@code records}, unsaved. */
    private void takeSyncedTodayTabs(List<SpaceStore.SavedTab> records) {
        TabModel model = regularModel();
        List<SpaceStore.SavedTab> wanted = new ArrayList<>();
        for (SpaceStore.SavedTab tab : records) {
            if (!tab.pinned && !tab.syncId.isEmpty()) wanted.add(tab);
        }
        List<Tab> live = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab != null
                    && !tab.getIsPinned()
                    && !extra(tab).syncId.isEmpty()
                    && !SpaceStore.isBlankUrl(tab.getUrl().getSpec())) {
                live.add(tab);
            }
        }
        // By the ids sync knows them by: whatever page a tab shows, it is the same tab.
        String[] liveIds = new String[live.size()];
        for (int i = 0; i < live.size(); i++) liveIds[i] = extra(live.get(i)).syncId;
        String[] wantedIds = new String[wanted.size()];
        for (int i = 0; i < wanted.size(); i++) wantedIds[i] = wanted.get(i).syncId;
        int[] match = Sync.matchTodayTabs(liveIds, wantedIds);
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
            for (int i : SpaceTabs.closedBySync(live.size(), match)) closing.add(live.get(i));
            if (!closing.isEmpty() && closing.size() == model.getCount()) {
                model.getTabCreator()
                        .createNewTab(
                                new LoadUrlParams("chrome-native://newtab/"),
                                TabLaunchType.FROM_CHROME_UI,
                                null);
            }
            if (!closing.isEmpty()) {
                model.getTabRemover()
                        .forceCloseTabs(
                                TabClosureParams.closeTabs(closing)
                                        .allowUndo(false)
                                        .saveToTabRestoreService(false)
                                        .build());
            }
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
                    model.mergeListOfTabsToExistingGroup(
                            joining, token, null, TabGroupMergeNotificationType.DONT_NOTIFY);
                } else {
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
                extra.lastUsedMs = Math.max(lastUsedMs(tab), record.lastUsedMs);
            }
            for (Map.Entry<String, SpaceStore.SavedTab> entry : firstOf.entrySet()) {
                Token token = SpaceTabs.groupToken(entry.getKey());
                if (token == null || !model.getAllTabGroupIds().contains(token)) continue;
                model.setTabGroupTitle(token, entry.getValue().groupTitle);
                model.setTabGroupColor(token, entry.getValue().groupColor);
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
        mTabPreviews.remove(tab.getId());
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

    private boolean handleClose(TabClosureParams params, boolean allowDialog) {
        if (!allowDialog || params.isAllTabs || params.tabs == null || params.tabs.size() != 1) {
            return false;
        }
        Tab tab = params.tabs.get(0);
        TabModel model = regularModel();
        int index = model.indexOf(tab);
        if (index < 0) return false;
        boolean shown = index == model.index();
        TabInfo closing = info(tab, shown);
        WebContents contents = tab.getIsPinned() ? tab.getWebContents() : null;
        if (contents != null) {
            int input = TabRules.pageInput(contents);
            closing.asksBeforeLeaving = (input & TabRules.ASKS_BEFORE_LEAVING) != 0;
            closing.hadUserEdits = (input & TabRules.HAD_USER_EDITS) != 0;
        }
        List<TabInfo> others = new ArrayList<>();
        List<Tab> otherTabs = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab other = model.getTabAt(i);
            if (i == index || other == null) continue;
            others.add(info(other, false));
            otherTabs.add(other);
        }
        // When each was last shown, as Chromium keeps it (across restarts too).
        long[] lastShown = new long[otherTabs.size()];
        for (int i = 0; i < lastShown.length; i++) {
            lastShown[i] = Math.max(0, otherTabs.get(i).getTimestampMillis());
        }
        TabExtra extra = extra(tab);
        PinnedClose.Decision decision =
                PinnedClose.decide(closing, shown, extra.hidden, others, lastShown);
        if (decision.close) return false;
        if (decision.show >= 0 && decision.show < otherTabs.size()) {
            model.setIndex(model.indexOf(otherTabs.get(decision.show)), TabSelectionType.FROM_USER);
        } else if (shown) {
            // Nothing else to show: a new tab, as the sidebar opens one.
            model.getTabCreator()
                    .createNewTab(
                            new LoadUrlParams("chrome-native://newtab/"),
                            TabLaunchType.FROM_CHROME_UI,
                            null);
        }
        if (decision.sleep) {
            extra.custom = TabNames.afterPinnedSleep(extra.custom, tab.getUrl().getSpec());
            extra.asleep = true;
            tab.discard();
        } else if (decision.hide) {
            extra.hidden = true;
        }
        scheduleSave();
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
        capturePreview(
                () -> {
                    if (mAllTabs != null) mAllTabs.refresh();
                });
    }

    /**
     * Captures the shown tab's preview into memory, then runs {@code then} (on success only).
     * Chromium's thumbnail cache keeps none on disk (no-thumbnails-on-disk.patch).
     */
    void capturePreview(@Nullable Runnable then) {
        Tab tab = mSelector.getCurrentTab();
        TabContentManager previews = mPreviews.get();
        if (tab == null || previews == null || tab.isIncognitoBranded()) return;
        int id = tab.getId();
        previews.cacheTabThumbnailWithCallback(
                tab,
                /* returnBitmap= */ true,
                bitmap -> {
                    if (bitmap == null) return;
                    mTabPreviews.put(id, bitmap);
                    if (then != null) then.run();
                });
    }

    void onAllTabsDismissed() {
        mAllTabs = null;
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
     * ({@code shownTabChanged}) that isn't a new tab.
     */
    private void updateHome(boolean shownTabChanged) {
        if (!mRestored) return;
        boolean forShown =
                Home.showsFor(isPhone(), mSelector.isIncognitoSelected(), isShownNewTabPage());
        if (forShown) {
            if (mAllTabs == null) mAllTabs = newHome();
            if (!mAllTabs.isForNewTab()) mAllTabs.show(/* forNewTab= */ true);
        } else if (mAllTabs != null
                && (mAllTabs.isForNewTab()
                        || (shownTabChanged && !Home.staysWhenShownTabChanges(forShown)))) {
            mAllTabs.dismiss();
        }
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

    /** The shown tab's id, or Tab.INVALID_TAB_ID. */
    int shownTabId() {
        Tab tab = mSelector.getCurrentTab();
        return tab == null ? Tab.INVALID_TAB_ID : tab.getId();
    }

    /**
     * Closes the regular tab {@code tabId} if it is still an unpinned new tab page and not the one
     * shown: a new tab left for another tab from its home, which held no page.
     */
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
     * Shows tab {@code index} of the space {@code spaceId}, switching to it first, in the window
     * that shows it. The tab is found by its address: the switch may put it elsewhere (a pinned
     * tab moved in goes among the pinned tabs).
     */
    void showTab(String spaceId, int index) {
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
            owner.showTab(spaceId, index);
            bringToFront(owner);
            return;
        }
        List<TabInfo> tabs = spaceId.equals(mSpaceId) ? snapshot() : savedTabsOf(spaceId);
        if (index < 0 || index >= tabs.size()) return;
        String url = tabs.get(index).url;
        switchTo(spaceId);
        if (!spaceId.equals(mSpaceId)) return;
        int found = SpaceTabs.indexOfTab(snapshot(), index, url);
        if (found >= 0) regularModel().setIndex(found, TabSelectionType.FROM_USER);
    }

    /**
     * The page preview of tab {@code tabId} (docs/ux.md §10: cards with page previews), from
     * memory; null when there is none yet. The card scales it to {@code width} by {@code height}.
     */
    void loadPreview(int tabId, int width, int height, Callback<@Nullable Bitmap> callback) {
        callback.onResult(mTabPreviews.get(tabId));
    }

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
                                showTab(entry.spaceId, entry.index);
                            }));
        }
        // The archived tabs this window lists, as Archived tabs does: its profile's spaces', and
        // those of spaces no longer here (lb::ArchiveOfProfile).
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
            case ADD_TO_NEW_GROUP -> {
                if (tab.getIsPinned()) {
                    // A group of its own, as the desktop's: unnamed, grey, expanded.
                    extra.pinnedGroupId = Token.createRandom().toString();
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

    /** Asks which space to move tab {@code tabId} to (the ⋯ menu's Move to Space). */
    void chooseSpaceFor(int tabId) {
        List<String> ids = new ArrayList<>();
        List<String> labels = new ArrayList<>();
        for (Space space : spaces()) {
            if (space.id.equals(mSpaceId)) continue;
            ids.add(space.id);
            labels.add(space.icon + "  " + space.name);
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

    /** Moves a tab to another space: it leaves its group and goes last in that space's area. */
    private void moveToSpace(Tab tab, String spaceId) {
        if (SpaceStore.find(spaceId) == null || spaceId.equals(mSpaceId)) return;
        TabModel model = regularModel();
        TabInfo info = info(tab, false);
        info.groupId = "";
        info.active = false;
        List<TabInfo> moved = new ArrayList<>();
        moved.add(info);
        LbPhoneShell owner = otherShowing(spaceId);
        if (owner != null) {
            // That window shows the space: the tab opens there, or its next save would drop it.
            owner.createTabs(moved);
            owner.normalizePinnedGroups();
            owner.scheduleSave();
        } else {
            List<SpaceStore.SavedTab> saved = SpaceTabs.toSaved(moved);
            if (!saved.isEmpty()) {
                SpaceStore.writeTabs(
                        spaceId, SpaceTabs.withMoved(SpaceStore.tabs(spaceId), saved.get(0)));
            }
        }
        model.getTabRemover()
                .forceCloseTabs(
                        TabClosureParams.closeTab(tab)
                                .allowUndo(false)
                                .saveToTabRestoreService(false)
                                .build());
        scheduleSave();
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
