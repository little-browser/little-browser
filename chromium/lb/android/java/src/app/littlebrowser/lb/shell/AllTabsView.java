// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.res.TypedArray;
import android.graphics.Color;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.activity.ComponentActivity;
import androidx.activity.OnBackPressedCallback;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat.AccessibilityActionCompat;
import androidx.recyclerview.widget.GridLayoutManager;
import androidx.recyclerview.widget.ItemTouchHelper;
import androidx.recyclerview.widget.LinearLayoutManager;
import androidx.recyclerview.widget.PagerSnapHelper;
import androidx.recyclerview.widget.RecyclerView;

import org.chromium.base.ContextUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabObscuringHandler;
import org.chromium.chrome.browser.tab.TabSelectionType;
import org.chromium.chrome.browser.tabmodel.TabClosureParams;
import org.chromium.chrome.browser.tabmodel.TabModel;

import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;
import app.littlebrowser.lb.tabs.TabNames;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The phone's home (docs/ux.md §10, Home): one page per space, dragged sideways between spaces,
 * with nothing above the tabs; each page has the Pinned section, then the Tabs section, each with
 * its own rows / cards switch on its heading (kept between visits), a group a collapsible part.
 * Hold a tab for its menu. It sits above the bar, docked to it, so the bar's address is its input;
 * a blank new tab shows it in place of Chromium's new tab page, and Chromium's tab switcher (the
 * tab count, the bar dragged up) shows it over the page. Footer: ＋ in the space's colour (new
 * tab). The incognito tabs (dark, with "Close all") come from the spaces sheet. Back takes it away
 * over a page, or a new tab's home and its tab (Home.back). What each page shows is AllTabsPage's.
 */
@NullMarked
final class AllTabsView {
    private final Activity mActivity;
    private final LbPhoneShell mShell;
    private final FrameLayout mRoot;
    private final RecyclerView mPager;
    private final LinearLayoutManager mPagerLayout;
    private final PagesAdapter mPages = new PagesAdapter();
    private final Button mAdd;
    private final LinearLayout mFooter;
    private final Button mDone;
    private final OnBackPressedCallback mBack =
            new OnBackPressedCallback(true) {
                @Override
                public void handleOnBackPressed() {
                    switch (Home.back(mForNewTab, mShell.otherRegularTabs())) {
                        case DISMISS -> dismiss();
                        case CLOSE_NEW_TAB -> mShell.leaveNewTab();
                        case CHROMIUMS -> passBackOn();
                    }
                }
            };
    private List<Space> mSpaces = new ArrayList<>();
    private boolean mIncognito;
    private boolean mShown;
    private boolean mTyping;
    private boolean mSheetOpen;
    // Shown for a blank new tab, in place of its page, rather than over a page.
    private boolean mForNewTab;
    // The space whose page is in view, or that a swipe or scroll is on its way to.
    private String mPageId = "";
    // A tab is held, or settling where it was let go: home isn't drawn again until it has, as that
    // would take the tab out of the hand.
    private boolean mDragging;
    private boolean mRefreshAfterDrag;
    // The touch that is down opens a tab's menu by its button, also one pressed since (DragTabs).
    private boolean mMenuClicked;
    // Opened over a page, whose tab isn't brought into view yet: how many more looks at it
    // (revealShownTab), each a frame.
    private int mRevealsLeft;
    // Chromium's word for "the page is covered", held while home covers it (coverPage).
    private TabObscuringHandler.@Nullable Token mCover;
    // Where the keyboard and the screen reader were, theirs again once home, drawn again, is laid
    // out (keepPlaces), and whether a tab out of view has been scrolled to for that.
    private @Nullable Place mKeyboardPlace;
    private @Nullable Place mReaderPlace;
    private boolean mPlacesScrolledTo;
    // The one of our screens that is over home (followScreens).
    private @Nullable View mScreenOver;
    private final View.OnLayoutChangeListener mDock =
            (v, l, t, r, b, ol, ot, or, ob) -> dock();
    // Chromium slides its bottom bar (after the keyboard goes, say) by translation, which lays
    // nothing out: home docks again before each frame, which costs nothing when nothing moved.
    private final android.view.ViewTreeObserver.OnPreDrawListener mDockBeforeDrawing =
            () -> {
                dock();
                followScreens();
                givePlacesBack();
                // A frame that would show the list before it scrolls to the shown tab isn't drawn.
                return !revealShownTab();
            };

    AllTabsView(Activity activity, LbPhoneShell shell) {
        mActivity = activity;
        mShell = shell;
        mIncognito = shell.selector().isIncognitoSelected();
        Context context = activity;

        mRoot =
                new FrameLayout(context) {
                    // Where an arrow key goes from home itself: from its top edge, into the tabs.
                    // From all of home it would skip what is in it, to the bar under it.
                    @Override
                    public void getFocusedRect(Rect r) {
                        super.getFocusedRect(r);
                        if (isFocused()) r.bottom = r.top;
                    }
                };
        mRoot.setClickable(true);
        // Home itself has the keyboard as it opens (takeFocus); it shows no sign of it, and a
        // screen reader goes past it to what is on it.
        mRoot.setFocusable(true);
        mRoot.setFocusableInTouchMode(true);
        mRoot.setDefaultFocusHighlightEnabled(false);
        mRoot.setAccessibilityDelegate(
                new View.AccessibilityDelegate() {
                    @Override
                    public void onInitializeAccessibilityNodeInfo(
                            View host, AccessibilityNodeInfo info) {
                        super.onInitializeAccessibilityNodeInfo(host, info);
                        info.setClickable(false);
                        info.setFocusable(false);
                        info.removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK);
                        info.removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_FOCUS);
                    }
                });
        LinearLayout column = new LinearLayout(context);
        column.setOrientation(LinearLayout.VERTICAL);
        mRoot.addView(column, matchParams());

        int pad = dp(8);

        mPager = new RecyclerView(context);
        // The keyboard's Tab goes to the page in view: the pager's own focus is its first page.
        mPager.setFocusable(false);
        mPagerLayout = new LinearLayoutManager(context, LinearLayoutManager.HORIZONTAL, false);
        mPager.setLayoutManager(mPagerLayout);
        mPager.setAdapter(mPages);
        keepKeyboardFromRowsThatGo(mPager);
        PagerSnapHelper snap =
                new PagerSnapHelper() {
                    @Override
                    public int findTargetSnapPosition(
                            RecyclerView.LayoutManager layout, int velocityX, int velocityY) {
                        int page = super.findTargetSnapPosition(layout, velocityX, velocityY);
                        headFor(page);
                        return page;
                    }

                    @Override
                    public @Nullable View findSnapView(RecyclerView.LayoutManager layout) {
                        View page = super.findSnapView(layout);
                        if (page != null) headFor(layout.getPosition(page));
                        return page;
                    }
                };
        snap.attachToRecyclerView(mPager);
        mPager.addOnScrollListener(
                new RecyclerView.OnScrollListener() {
                    @Override
                    public void onScrollStateChanged(RecyclerView view, int state) {
                        // ＋ takes the colour of the space in view.
                        if (state == RecyclerView.SCROLL_STATE_IDLE) colourButtons();
                    }

                    @Override
                    public void onScrolled(RecyclerView view, int dx, int dy) {
                        // The page a finger is nearest to; let go, it settles on its target.
                        if (dx != 0
                                && view.getScrollState() != RecyclerView.SCROLL_STATE_SETTLING) {
                            snap.findSnapView(mPagerLayout);
                        }
                    }
                });
        // Turned or resized in mid-swipe: what is left of the swipe was worked out for the old
        // width, and would end on another space's page.
        mPager.addOnLayoutChangeListener(
                (v, l, t, r, b, ol, ot, or, ob) -> {
                    if (r - l == or - ol
                            || mPager.getScrollState() == RecyclerView.SCROLL_STATE_IDLE) {
                        return;
                    }
                    String page = mPageId;
                    mPager.post(() -> scrollToSpace(page));
                });
        column.addView(mPager, new LinearLayout.LayoutParams(match(), 0, 1));

        // Over the tabs at the bottom end, with no strip of its own: ＋ floats there.
        LinearLayout footer = new LinearLayout(context);
        footer.setGravity(Gravity.CENTER_VERTICAL | Gravity.END);
        mAdd = new Button(context, null, android.R.attr.borderlessButtonStyle);
        mAdd.setText("＋");
        mAdd.setTextColor(Color.WHITE);
        mAdd.setPadding(0, 0, 0, 0);
        mAdd.setMinWidth(0);
        mAdd.setMinHeight(0);
        mAdd.setMinimumWidth(0);
        mAdd.setMinimumHeight(0);
        mAdd.setStateListAnimator(null);
        mAdd.setElevation(dp(6));
        mAdd.setOnClickListener(
                v -> {
                    // The search for a new tab in the space in view, made only once it picks
                    // something; incognito's opens one at once (its new tab page has no home).
                    Space space = spaceInView();
                    if (space == null) {
                        mShell.openNewTab(/* incognito= */ true);
                        mShell.homeActionDone();
                    } else {
                        mShell.searchForNewTab(space.id);
                    }
                });
        mAdd.setTextSize(TypedValue.COMPLEX_UNIT_SP, 28);
        int fab = dp(FAB_DP);
        LinearLayout.LayoutParams addParams = new LinearLayout.LayoutParams(fab, fab);
        // Room for its shadow, which the footer would otherwise clip.
        addParams.setMargins(dp(6), dp(6), dp(6), dp(6));
        footer.addView(mAdd, addParams);
        // Only where no bar is laid out to dock to (then home takes the whole screen); otherwise
        // Back, a tab or the bar leave it.
        mDone = new Button(context, null, android.R.attr.borderlessButtonStyle);
        mDone.setText(R.string.lb_done);
        mDone.setTextColor(Color.WHITE);
        mDone.setOnClickListener(v -> dismiss());
        LinearLayout.LayoutParams doneParams =
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        doneParams.setMarginStart(pad);
        footer.addView(mDone, doneParams);
        FrameLayout.LayoutParams footerParams =
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        Gravity.BOTTOM | Gravity.END);
        footerParams.setMargins(pad, pad, pad, pad);
        mFooter = footer;
        mRoot.addView(footer, footerParams);
    }

    /** ＋'s size and corner radius, and the room left under each page's tabs for it to float in. */
    // How far down an empty page's icon, words and New tab start.
    static final int EMPTY_TOP_DP = 150;
    static final int FAB_DP = 56;

    static final int FAB_RADIUS_DP = 18;
    static final int FAB_ROOM_DP = 88;

    /** Shows home, for a new tab ({@code forNewTab}) or over a page, of the tabs shown's kind. */
    void show(boolean forNewTab) {
        show(forNewTab, mShell.selector().isIncognitoSelected());
    }

    /**
     * Shows home, for a new tab ({@code forNewTab}) or over a page; over a page, the incognito
     * tabs' page if {@code incognito}. A new tab's home is of the regular tabs.
     */
    void show(boolean forNewTab, boolean incognito) {
        boolean wasForNewTab = mForNewTab;
        boolean wasIncognito = mIncognito;
        mForNewTab = forNewTab;
        mIncognito = !forNewTab && incognito;
        // From the incognito tabs' page, home goes to the shown space's.
        if (wasIncognito && !mIncognito) mPageId = "";
        updateVisibility();
        boolean wasShown = mShown;
        if (!wasShown) {
            // Just under Chromium's bottom sheets, which open over it; over the window's content
            // where there are none.
            ViewGroup parent = mActivity.findViewById(android.R.id.content);
            View sheets = mShell.sheetContainer();
            if (sheets != null && sheets.getParent() instanceof ViewGroup sheetsParent) {
                parent = sheetsParent;
                parent.addView(mRoot, parent.indexOfChild(sheets), matchParams());
            } else {
                parent.addView(mRoot, matchParams());
            }
            parent.addOnLayoutChangeListener(mDock);
            parent.getViewTreeObserver().addOnPreDrawListener(mDockBeforeDrawing);
            listenToBack();
            mShown = true;
            dock();
        } else if (wasForNewTab != forNewTab) {
            listenToBack();
        }
        // Over a page, the regular tabs' or the incognito tabs', the address is blank: tapping it
        // searches for a new tab of that page's kind. Told once home is shown: the shell lays the
        // bar's buttons out for it then.
        mShell.setAddressBlank(!mForNewTab);
        // Home stands in for Chromium's new tab page, which shows nothing even while home steps
        // aside for the search.
        mShell.setNewTabPageHidden(mForNewTab);
        // First: the page's frame, covered, gives up the keyboard, which the address would get.
        takeFocus();
        coverPage();
        draw();
        if (!wasShown) {
            scrollToSpace(mShell.currentSpaceId());
            mRevealsLeft = forNewTab ? 0 : 2;
        }
    }

    /**
     * Home opened over a page: once its list is laid out, scrolls it to that page's tab, unless
     * the tab is in view already, clear of ＋. Once per opening: from then on the scroll is the
     * user's. Returns whether it scrolled.
     */
    private boolean revealShownTab() {
        if (mRevealsLeft <= 0 || !mShown || mRoot.isLayoutRequested()) return false;
        String shownPage = mIncognito ? "" : mShell.currentSpaceId();
        for (int i = 0; i < mPager.getChildCount(); i++) {
            RecyclerView page = (RecyclerView) mPager.getChildAt(i);
            if (!shownPage.equals(page.getTag()) || page.getChildCount() == 0) continue;
            PageAdapter adapter = (PageAdapter) page.getAdapter();
            GridLayoutManager grid = (GridLayoutManager) page.getLayoutManager();
            int position = AllTabsPage.itemOfShownTab(adapter.mItems, adapter.mTabs);
            View tab = position < 0 ? null : grid.findViewByPosition(position);
            // A tab not laid out yet has no height: scroll there, then look once more.
            mRevealsLeft = position >= 0 && tab == null ? mRevealsLeft - 1 : 0;
            if (position < 0) return false;
            int top = 0;
            int height = 0;
            if (tab != null) {
                ViewGroup.MarginLayoutParams margins =
                        (ViewGroup.MarginLayoutParams) tab.getLayoutParams();
                top = tab.getTop() - margins.topMargin - page.getPaddingTop();
                height = tab.getHeight() + margins.topMargin + margins.bottomMargin;
            }
            int room = page.getHeight() - page.getPaddingTop() - page.getPaddingBottom();
            int offset = AllTabsPage.revealOffset(room, top, height);
            if (offset == AllTabsPage.IN_VIEW) return false;
            grid.scrollToPositionWithOffset(position, offset);
            return true;
        }
        return false;
    }

    boolean isForNewTab() {
        return mShown && mForNewTab;
    }

    boolean isIncognito() {
        return mIncognito;
    }

    boolean isShown() {
        return mShown;
    }

    /** Shows the shown space's page (it changed while home was up). */
    void scrollToShownSpace() {
        if (mShown && !mIncognito) scrollToSpace(mShell.currentSpaceId());
    }

    /** Out of the way while the bar's address is typed in (the search screen), and back after. */
    void setTyping(boolean typing) {
        boolean ended = mTyping && !typing;
        mTyping = typing;
        updateVisibility();
        // A search left (Cancel, Back) gives the address the page's back: blank it again once
        // Chromium has, as home over a page has it.
        if (ended) blankAddressLater();
    }

    /**
     * Blanks the bar's address again once Chromium has set it, as home over a page has it: after
     * a search, or when the page under home changes (its shown tab closed). Home has the keyboard
     * again then too.
     */
    void blankAddressLater() {
        mRoot.post(
                () -> {
                    if (mShown && !mTyping) mShell.setAddressBlank(!mForNewTab);
                    takeFocus();
                });
    }

    // ------------------------------------------------------------------ the keyboard

    /** Whether home covers the page: it is up, and not out of the way for the search. */
    boolean coversPage() {
        return mShown && Home.visible(mTyping);
    }

    /**
     * Tells Chromium whether home covers the page, which screen readers and the keyboard then
     * can't reach (home-covers-page.patch keeps it so as the page under home changes).
     */
    private void coverPage() {
        TabObscuringHandler obscuring = mShell.obscuring();
        if (obscuring == null || coversPage() == (mCover != null)) return;
        if (mCover == null) {
            mCover = obscuring.obscure(TabObscuringHandler.Target.TAB_CONTENT);
        } else {
            TabObscuringHandler.Token cover = mCover;
            mCover = null;
            obscuring.unobscure(cover);
        }
        // The handler says nothing while something else covers the page too: the search's scrim,
        // fading as home comes back, or a page's dialog.
        mShell.homeCoverChanged();
    }

    /**
     * Home has the keyboard while it covers the page. Left with the page, Android would give it to
     * the address, and so open the search, once that page's tab is closed. Not from under a sheet
     * or a screen (Archived tabs, a first-run question).
     */
    private void takeFocus() {
        if (mShown && !mRoot.hasFocus() && takesKeyboard()) mRoot.requestFocus();
    }

    private boolean takesKeyboard() {
        return Home.takesKeyboard(mTyping, mSheetOpen, screenOver() != null);
    }

    /**
     * A row of {@code list}, or a space's page of the pager, that scrolls away with the keyboard
     * leaves it to home: Android would give it to the address.
     */
    private void keepKeyboardFromRowsThatGo(RecyclerView list) {
        list.addOnChildAttachStateChangeListener(
                new RecyclerView.OnChildAttachStateChangeListener() {
                    @Override
                    public void onChildViewAttachedToWindow(View row) {}

                    // Told just before the row is taken away.
                    @Override
                    public void onChildViewDetachedFromWindow(View row) {
                        if (row.hasFocus()) mRoot.requestFocus();
                    }
                });
    }

    /** The one of our full-window screens over home: added to the window's content last. */
    private @Nullable ViewGroup screenOver() {
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        View home = mRoot;
        while (home.getParent() instanceof View parent && parent != content) home = parent;
        for (int i = content.indexOfChild(home) + 1; i < content.getChildCount(); i++) {
            View child = content.getChildAt(i);
            ViewGroup.LayoutParams size = child.getLayoutParams();
            if (child instanceof ViewGroup screen
                    && child.getVisibility() == View.VISIBLE
                    && size.width == ViewGroup.LayoutParams.MATCH_PARENT
                    && size.height == ViewGroup.LayoutParams.MATCH_PARENT) {
                return screen;
            }
        }
        return null;
    }

    /**
     * One of our screens over home has the keyboard, not what it hides; gone, home has it again,
     * whatever Android gave it to.
     */
    private void followScreens() {
        ViewGroup screen = screenOver();
        if (screen == mScreenOver) return;
        mScreenOver = screen;
        if (screen == null) {
            takeFocus();
        } else if (!screen.hasFocus()) {
            // The screen itself: opened by a tap, its buttons take none. Tab goes on to them.
            screen.setFocusableInTouchMode(true);
            screen.setDefaultFocusHighlightEnabled(false);
            screen.requestFocus();
        }
    }

    /**
     * A place on home: the open tab {@code tab} (-1: none, or a saved one) or, that gone, the item
     * {@code at}, a tab if {@code onTab}, on the page of {@code space}; its button tagged {@code
     * button}, or (null) the item itself.
     */
    private record Place(
            Object space, int tab, int at, boolean onTab, @Nullable Object button) {}

    private @Nullable Place placeOf(@Nullable View view) {
        for (int i = 0; view != null && i < mPager.getChildCount(); i++) {
            RecyclerView page = (RecyclerView) mPager.getChildAt(i);
            View row = page.findContainingItemView(view);
            if (row == null || page.getTag() == null) continue;
            int at = page.getChildAdapterPosition(row);
            // On its way out already: the place kept before stands.
            if (at < 0) return null;
            int tab = -1;
            boolean onTab = false;
            if (page.getAdapter() instanceof PageAdapter rows) {
                tab = rows.tabIdAt(at);
                onTab = rows.isTabAt(at);
            }
            return new Place(page.getTag(), tab, at, onTab, view == row ? null : view.getTag());
        }
        return null;
    }

    /** What the screen reader is on within {@code view}. */
    private static @Nullable View readerFocus(View view) {
        if (view.isAccessibilityFocused()) return view;
        if (!(view instanceof ViewGroup group)) return null;
        for (int i = 0; i < group.getChildCount(); i++) {
            View found = readerFocus(group.getChildAt(i));
            if (found != null) return found;
        }
        return null;
    }

    /**
     * Drawing home again takes away the row or button the keyboard or the screen reader is on, and
     * Android would give the keyboard to the address: home holds it meanwhile, then the same tab
     * has it back, wherever it is now (pinned, say), or, that tab closed, the one in its place.
     */
    private void keepPlaces() {
        Place reader = placeOf(readerFocus(mPager));
        if (reader != null) mReaderPlace = reader;
        Place keyboard = placeOf(mPager.findFocus());
        if (keyboard == null) return;
        mKeyboardPlace = keyboard;
        mRoot.requestFocus();
    }

    private void givePlacesBack() {
        if (mRoot.isLayoutRequested()) return;
        Place keyboard = mKeyboardPlace;
        Place reader = mReaderPlace;
        boolean scroll = !mPlacesScrolledTo;
        mKeyboardPlace = null;
        mReaderPlace = null;
        mPlacesScrolledTo = false;
        // Only if it hasn't gone elsewhere meanwhile.
        if (keyboard != null && mRoot.isFocused() && !give(keyboard, false, scroll)) {
            mKeyboardPlace = keyboard;
        }
        if (reader != null && !give(reader, true, scroll)) mReaderPlace = reader;
        mPlacesScrolledTo = mKeyboardPlace != null || mReaderPlace != null;
    }

    /**
     * Gives the keyboard, or the screen reader ({@code toReader}), its {@code place} back; with no
     * tab left there home keeps the keyboard, which never goes to another button. False: the tab
     * is out of view, and is now scrolled to (if {@code scroll}), to be given it once laid out.
     */
    private boolean give(Place place, boolean toReader, boolean scroll) {
        for (int i = 0; i < mPager.getChildCount(); i++) {
            RecyclerView page = (RecyclerView) mPager.getChildAt(i);
            if (!place.space().equals(page.getTag())) continue;
            if (!(page.getAdapter() instanceof PageAdapter rows)) continue;
            int at = rows.placeOf(place.tab());
            if (at < 0) {
                at =
                        place.onTab()
                                ? AllTabsPage.nearestTab(rows.mItems, place.at())
                                : Math.min(place.at(), rows.getItemCount() - 1);
            }
            if (at < 0) return true;
            RecyclerView.ViewHolder row = page.findViewHolderForAdapterPosition(at);
            if (row == null) {
                if (scroll) page.scrollToPosition(at);
                return !scroll;
            }
            View button =
                    place.button() == null ? null : row.itemView.findViewWithTag(place.button());
            if (button != null && giveTo(button, toReader)) return true;
            if (row.itemView.isFocusable()) giveTo(row.itemView, toReader);
            return true;
        }
        return true;
    }

    private static boolean giveTo(View view, boolean toReader) {
        return toReader
                ? view.performAccessibilityAction(
                        android.view.accessibility.AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS,
                        null)
                : view.requestFocus();
    }

    /** A bottom sheet is open over home: Back is the sheet's (Home.takesBack). */
    void setSheetOpen(boolean open) {
        mSheetOpen = open;
        updateVisibility();
        // Once the sheet has gone, and the keyboard with it.
        if (!open) mRoot.post(this::takeFocus);
    }

    private void updateVisibility() {
        mRoot.setVisibility(Home.visible(mTyping) ? View.VISIBLE : View.GONE);
        coverPage();
        // Chromium's new tab page, which a new window makes after home shows, stays hidden under
        // a new tab's home and its search.
        if (mForNewTab) mShell.setNewTabPageHidden(true);
        // Back is the search's or the sheet's while either is up: leaving the search brings home
        // back.
        mBack.setEnabled(Home.takesBack(mTyping, mSheetOpen));
    }

    private void listenToBack() {
        mBack.remove();
        if (mActivity instanceof ComponentActivity activity) {
            activity.getOnBackPressedDispatcher().addCallback(mBack);
        }
    }

    /** Back that home leaves to Chromium: it goes on to the handlers before home's. */
    private void passBackOn() {
        if (!(mActivity instanceof ComponentActivity activity)) return;
        mBack.setEnabled(false);
        activity.getOnBackPressedDispatcher().onBackPressed();
        mBack.setEnabled(Home.takesBack(mTyping, mSheetOpen));
    }

    /**
     * Fits home to the bar: above it at the bottom, under it at the top (Home.margins); its names
     * and tabs below the status bar (Home.topPadding).
     */
    private void dock() {
        if (!(mRoot.getParent() instanceof ViewGroup content)) return;
        int[] bar = mShell.barEdgesIn(content);
        int barTop = bar != null && bar.length >= 2 ? bar[0] : 0;
        int barBottom = bar != null && bar.length >= 2 ? bar[1] : 0;
        boolean docked = Home.docks(content.getHeight(), barTop, barBottom);
        int[] margins = Home.margins(content.getHeight(), barTop, barBottom);
        int[] contentAt = new int[2];
        content.getLocationInWindow(contentAt);
        mRoot.setPadding(
                0, Home.topPadding(margins[0], statusBarHeight(content), contentAt[1]), 0, 0);
        ViewGroup.MarginLayoutParams params =
                (ViewGroup.MarginLayoutParams) mRoot.getLayoutParams();
        mDone.setVisibility(docked ? View.GONE : View.VISIBLE);
        if (params.topMargin == margins[0] && params.bottomMargin == margins[1]) return;
        params.topMargin = margins[0];
        params.bottomMargin = margins[1];
        mRoot.setLayoutParams(params);
    }

    /** The height of the status bar (and any cutout) that {@code content} runs under. */
    private static int statusBarHeight(View content) {
        @Nullable WindowInsetsCompat insets = ViewCompat.getRootWindowInsets(content);
        if (insets == null) return 0;
        return insets.getInsets(
                        WindowInsetsCompat.Type.statusBars()
                                | WindowInsetsCompat.Type.displayCutout())
                .top;
    }

    void dismiss() {
        if (!mShown) return;
        mShown = false;
        mDragging = false;
        mRefreshAfterDrag = false;
        mKeyboardPlace = null;
        mReaderPlace = null;
        mPlacesScrolledTo = false;
        mScreenOver = null;
        mBack.remove();
        coverPage();
        // Before home goes: Android would give the address the keyboard home had. Also when home
        // was only about to have it: a tab picked in the search shows as the search ends.
        if (mRoot.hasFocus() || takesKeyboard()) mShell.focusPage();
        ViewGroup parent = (ViewGroup) mRoot.getParent();
        if (parent != null) {
            parent.removeOnLayoutChangeListener(mDock);
            parent.getViewTreeObserver().removeOnPreDrawListener(mDockBeforeDrawing);
            parent.removeView(mRoot);
        }
        mShell.onAllTabsDismissed();
        // Leaving the incognito tabs showed a new tab's home in its place: the bar and the new
        // tab page are that home's now.
        if (mShell.hasHome()) return;
        mShell.setAddressBlank(false);
        mShell.setNewTabPageHidden(false);
        mShell.showOnBar(null);
    }

    /**
     * Draws everything again from the tab model and the saved spaces; while a tab is dragged, once
     * it has landed.
     */
    void refresh() {
        if (!mShown) return;
        if (mDragging) {
            mRefreshAfterDrag = true;
            return;
        }
        draw();
    }

    private void draw() {
        keepPlaces();
        int pageWas = indexOfSpace(mPageId);
        mSpaces = mShell.spaces();
        mRoot.setBackgroundColor(
                mIncognito ? Color.rgb(32, 33, 36) : themeColor(android.R.attr.colorBackground));
        // The same adapter, told its pages changed, keeps the place in view and each page's scroll;
        // ＋ takes its space's colour once the pager has laid them out.
        mPages.notifyDataSetChanged();
        colourButtons();
        mPager.post(this::colourButtons);
        // The spaces were reordered, or one went: the page in view is at another place now, or
        // gone, and the shown space's takes over.
        if (indexOfSpace(mPageId) < 0) mPageId = mShell.currentSpaceId();
        if (indexOfSpace(mPageId) != pageWas) scrollToSpace(mPageId);
    }

    void scrollToSpace(String id) {
        int page = indexOfSpace(id);
        if (page >= 0 && !mIncognito) {
            // Stopped first: a swipe still settling would go on from the new page.
            mPager.stopScroll();
            mPager.scrollToPosition(page);
            mPageId = id;
        }
        mPager.post(this::colourButtons);
    }

    /** Where space {@code id}'s page is among the pages; -1 if it has none. */
    private int indexOfSpace(String id) {
        for (int i = 0; i < mSpaces.size(); i++) {
            if (mSpaces.get(i).id.equals(id)) return i;
        }
        return -1;
    }

    /** A swipe is at, or on its way to, the page at {@code position}. */
    private void headFor(int position) {
        if (!mIncognito && position >= 0 && position < mSpaces.size()) {
            mPageId = mSpaces.get(position).id;
        }
    }

    /**
     * The space of the page in view, or that home is on its way to; null while home isn't shown,
     * and for the incognito tabs' page.
     */
    @Nullable String spaceIdInView() {
        return mShown && !mIncognito && indexOfSpace(mPageId) >= 0 ? mPageId : null;
    }

    /** The space whose page is in view: the shown one until the pager has laid out; null in incognito. */
    private @Nullable Space spaceInView() {
        if (mIncognito || mSpaces.isEmpty()) return null;
        int page = mPagerLayout.findFirstCompletelyVisibleItemPosition();
        if (page < 0) page = mPagerLayout.findFirstVisibleItemPosition();
        if (page >= 0 && page < mSpaces.size()) return mSpaces.get(page);
        for (Space space : mSpaces) {
            if (space.id.equals(mShell.currentSpaceId())) return space;
        }
        return mSpaces.get(0);
    }

    // ------------------------------------------------------------------ rows or cards

    private static final String PINNED_CARDS_PREF = "lb_home_pinned_cards";
    private static final String TAB_CARDS_PREF = "lb_home_tab_cards";

    /** How each section shows its tabs, as its switch was last left. */
    static AllTabsPage.Look look() {
        SharedPreferences prefs = ContextUtils.getAppSharedPreferences();
        return new AllTabsPage.Look(
                prefs.getBoolean(PINNED_CARDS_PREF, AllTabsPage.Look.DEFAULT.pinnedCards),
                prefs.getBoolean(TAB_CARDS_PREF, AllTabsPage.Look.DEFAULT.tabCards));
    }

    /** Flips section {@code pinned} between rows and cards, and keeps it. */
    private void switchLook(boolean pinned) {
        AllTabsPage.Look look = look().switched(pinned);
        ContextUtils.getAppSharedPreferences()
                .edit()
                .putBoolean(PINNED_CARDS_PREF, look.pinnedCards)
                .putBoolean(TAB_CARDS_PREF, look.tabCards)
                .apply();
        refresh();
    }

    private void closeAllIncognito() {
        TabModel model = mShell.selector().getModel(/* incognito= */ true);
        model.getTabRemover()
                .forceCloseTabs(TabClosureParams.closeAllTabs().allowUndo(false).build());
        dismiss();
        // Back on the regular tabs: a new tab among them gets its home again.
        mShell.homeActionDone();
    }

    // ------------------------------------------------------------------ pages

    /** One page per space; in incognito, one page of the incognito tabs. */
    private final class PagesAdapter extends RecyclerView.Adapter<RecyclerView.ViewHolder> {
        /** Each space's page id, so a refresh rebinds a space's page in its own holder. */
        private final Map<String, Long> mIds = new HashMap<>();

        PagesAdapter() {
            setHasStableIds(true);
        }

        @Override
        public int getItemCount() {
            return mIncognito ? 1 : mSpaces.size();
        }

        @Override
        public long getItemId(int position) {
            if (mIncognito) return 0;
            String id = mSpaces.get(position).id;
            Long known = mIds.get(id);
            if (known != null) return known;
            long next = mIds.size() + 1;
            mIds.put(id, next);
            return next;
        }

        @Override
        public RecyclerView.ViewHolder onCreateViewHolder(ViewGroup parent, int viewType) {
            RecyclerView page = new RecyclerView(parent.getContext());
            // The last tabs scroll up clear of ＋, which floats over the bottom.
            page.setClipToPadding(false);
            // Touched, home has the keyboard, not the list: Android takes it from a list as touch
            // ends, and gives it to the bar.
            page.setFocusable(false);
            page.setPadding(dp(6), dp(6), dp(6), dp(FAB_ROOM_DP));
            // As wide as the window, also once that changes (rotated, split) with home open.
            page.setLayoutParams(new RecyclerView.LayoutParams(match(), match()));
            keepKeyboardFromRowsThatGo(page);
            return new RecyclerView.ViewHolder(page) {};
        }

        @Override
        public void onBindViewHolder(RecyclerView.ViewHolder holder, int position) {
            RecyclerView page = (RecyclerView) holder.itemView;
            String spaceId = mIncognito ? "" : mSpaces.get(position).id;
            // Each space's page takes its tint.
            page.setBackgroundColor(
                    mIncognito
                            ? Color.TRANSPARENT
                            : SpaceButton.withAlpha(
                                    SpaceStore.tint(mSpaces.get(position).hue), 0x22));
            boolean shown = !mIncognito && spaceId.equals(mShell.currentSpaceId());
            List<TabInfo> tabs =
                    mIncognito
                            ? incognitoTabs()
                            : shown ? mShell.snapshot() : mShell.savedTabsOf(spaceId);
            // A new tab's own home doesn't list that tab.
            AllTabsPage.Look look = look();
            List<AllTabsPage.Item> items =
                    mIncognito
                            ? AllTabsPage.incognitoItems(tabs, look)
                            : shown && mForNewTab
                                    ? AllTabsPage.itemsWithout(tabs, shownNewTab(tabs), look)
                                    : AllTabsPage.items(tabs, look);
            // The same space's page drawn again keeps its grid, and so where it was scrolled to.
            boolean again =
                    spaceId.equals(page.getTag())
                            && page.getLayoutManager() instanceof GridLayoutManager;
            GridLayoutManager grid =
                    again
                            ? (GridLayoutManager) page.getLayoutManager()
                            : new GridLayoutManager(page.getContext(), 2);
            PageAdapter adapter = new PageAdapter(spaceId, shown, tabs, new ArrayList<>(items));
            // The adapter's items, which a drag reorders as it goes: a card held between the
            // headings keeps its half width.
            grid.setSpanSizeLookup(
                    new GridLayoutManager.SpanSizeLookup() {
                        @Override
                        public int getSpanSize(int i) {
                            return spanSize(adapter.mItems.get(i));
                        }
                    });
            if (page.getTag(R.id.lb_home_drag) == null) {
                DragTabs dragTabs = new DragTabs();
                page.addOnItemTouchListener(dragTabs.mButtons);
                ItemTouchHelper drag = new ItemTouchHelper(dragTabs);
                drag.attachToRecyclerView(page);
                page.setTag(R.id.lb_home_drag, drag);
            }
            if (again) {
                page.swapAdapter(adapter, /* removeAndRecycleExistingViews= */ false);
            } else {
                page.setTag(spaceId);
                page.setLayoutManager(grid);
                page.setAdapter(adapter);
            }
        }
    }

    /**
     * A section's heading, "Pinned" or "Tabs", as home and the tablet sidebar draw it: small, bold,
     * upper case and faded, on one line.
     */
    static void styleSectionHeading(TextView heading) {
        heading.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        heading.setAllCaps(true);
        heading.setTypeface(null, Typeface.BOLD);
        heading.setLetterSpacing(0.08f);
        heading.setAlpha(0.6f);
        heading.setSingleLine(true);
        heading.setEllipsize(android.text.TextUtils.TruncateAt.END);
    }

    /** How many of the grid's two columns {@code item} takes: a card one, anything else both. */
    static int spanSize(AllTabsPage.Item item) {
        return item.isTab() && item.asCard ? 1 : 2;
    }

    /** The index of the shown new tab among {@code tabs}, or -1. */
    private static int shownNewTab(List<TabInfo> tabs) {
        for (int i = 0; i < tabs.size(); i++) {
            if (tabs.get(i).active && Home.isNewTabPage(tabs.get(i).url)) return i;
        }
        return -1;
    }

    private List<TabInfo> incognitoTabs() {
        TabModel model = mShell.selector().getModel(/* incognito= */ true);
        List<TabInfo> tabs = new ArrayList<>();
        for (int i = 0; i < model.getCount(); i++) {
            Tab tab = model.getTabAt(i);
            if (tab == null) continue;
            TabInfo info = new TabInfo(tab.getId(), tab.getUrl().getSpec(), tab.getTitle(), false);
            info.active = i == model.index();
            tabs.add(info);
        }
        return tabs;
    }

    /**
     * Holding a tab of the shown space (docs/ux.md §10, Home): it lifts and drags, the others
     * making room; into the other section it pins or unpins; near the list's ends it scrolls it.
     * Let go without moving, it shows the tab's menu. Where it lands is AllTabsPage.drop's.
     */
    final class DragTabs extends ItemTouchHelper.Callback {
        private int mFrom = RecyclerView.NO_POSITION;
        private int mAt = RecyclerView.NO_POSITION;
        // The list the tab was picked up from, which the positions above are in.
        private RecyclerView.@Nullable Adapter<?> mList;
        private boolean mMoved;
        private float mRestElevation;
        // A mouse's right button or a stylus's, held, opens the menu (offerMenu): it lifts nothing.
        final RecyclerView.OnItemTouchListener mButtons =
                new RecyclerView.SimpleOnItemTouchListener() {
                    @Override
                    public boolean onInterceptTouchEvent(RecyclerView page, MotionEvent event) {
                        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
                            mMenuClicked =
                                    event.isButtonPressed(MotionEvent.BUTTON_SECONDARY)
                                            || event.isButtonPressed(
                                                    MotionEvent.BUTTON_STYLUS_PRIMARY);
                        }
                        return false;
                    }
                };

        @Override
        public boolean isLongPressDragEnabled() {
            return !mMenuClicked;
        }

        @Override
        public int getMovementFlags(RecyclerView page, RecyclerView.ViewHolder holder) {
            if (!(page.getAdapter() instanceof PageAdapter adapter) || !adapter.mShownSpace) {
                return 0;
            }
            int position = holder.getBindingAdapterPosition();
            if (position < 0 || !adapter.mItems.get(position).isTab()) return 0;
            int all =
                    ItemTouchHelper.UP
                            | ItemTouchHelper.DOWN
                            | ItemTouchHelper.LEFT
                            | ItemTouchHelper.RIGHT;
            return makeMovementFlags(all, 0);
        }

        @Override
        public boolean onMove(
                RecyclerView page, RecyclerView.ViewHolder holder, RecyclerView.ViewHolder target) {
            if (!(page.getAdapter() instanceof PageAdapter adapter)) return false;
            int from = holder.getBindingAdapterPosition();
            int to = target.getBindingAdapterPosition();
            // Nothing goes above the first heading.
            if (from < 0 || to <= 0 || to >= adapter.mItems.size()) return false;
            adapter.mItems.add(to, adapter.mItems.remove(from));
            adapter.notifyItemMoved(from, to);
            mAt = to;
            mMoved = true;
            return true;
        }

        @Override
        public void onSwiped(RecyclerView.ViewHolder holder, int direction) {}

        @Override
        public void onSelectedChanged(RecyclerView.@Nullable ViewHolder holder, int state) {
            super.onSelectedChanged(holder, state);
            if (state != ItemTouchHelper.ACTION_STATE_DRAG || holder == null) return;
            mDragging = true;
            // Caught again while it settles, it is still the same drag.
            if (mFrom == RecyclerView.NO_POSITION) {
                mFrom = holder.getBindingAdapterPosition();
                mAt = mFrom;
                mMoved = false;
                mList = holder.getBindingAdapter();
                mRestElevation = holder.itemView.getElevation();
            }
            // It lifts.
            holder.itemView.setScaleX(1.04f);
            holder.itemView.setScaleY(1.04f);
            holder.itemView.setElevation(dp(8));
        }

        @Override
        public void clearView(RecyclerView page, RecyclerView.ViewHolder holder) {
            super.clearView(page, holder);
            holder.itemView.setScaleX(1f);
            holder.itemView.setScaleY(1f);
            holder.itemView.setElevation(mRestElevation);
            letGo(page, holder);
            mDragging = false;
            if (!mRefreshAfterDrag) return;
            mRefreshAfterDrag = false;
            // Not now: this may run while the page lays out, when its list can't change.
            mPager.post(AllTabsView.this::refresh);
        }

        /**
         * The tab has settled: it moves where it landed, or, never moved, shows its menu; back
         * where it was picked up, it does neither.
         */
        private void letGo(RecyclerView page, RecyclerView.ViewHolder holder) {
            int from = mFrom;
            int at = mAt;
            RecyclerView.Adapter<?> list = mList;
            mFrom = RecyclerView.NO_POSITION;
            mAt = RecyclerView.NO_POSITION;
            mList = null;
            // Home shows something else meanwhile (the incognito tabs' page, a new tab's home).
            if (page.getAdapter() != list) return;
            if (!(list instanceof PageAdapter adapter) || at < 0) return;
            AllTabsPage.Item item = adapter.mItems.get(at);
            TabInfo tab = adapter.mTabs.get(item.tab);
            if (at == from) {
                if (!mMoved) adapter.showMenu(holder.itemView, tab);
                return;
            }
            AllTabsPage.Drop drop = AllTabsPage.drop(adapter.mItems, at);
            int after = drop.after < 0 ? Tab.INVALID_TAB_ID : adapter.mTabs.get(drop.after).id;
            mShell.dropTab(tab.id, drop.pinned, after);
            mRefreshAfterDrag = true;
        }
    }

    /** One space's page. */
    private final class PageAdapter extends RecyclerView.Adapter<RecyclerView.ViewHolder> {
        private final String mSpaceId;
        private final boolean mShownSpace;
        private final List<TabInfo> mTabs;
        private final List<AllTabsPage.Item> mItems;

        PageAdapter(String spaceId, boolean shownSpace, List<TabInfo> tabs,
                List<AllTabsPage.Item> items) {
            mSpaceId = spaceId;
            mShownSpace = shownSpace;
            mTabs = tabs;
            mItems = items;
        }

        @Override
        public int getItemCount() {
            return mItems.size();
        }

        @Override
        public RecyclerView.ViewHolder onCreateViewHolder(ViewGroup parent, int viewType) {
            LinearLayout view = new LinearLayout(parent.getContext());
            view.setOrientation(LinearLayout.VERTICAL);
            view.setLayoutParams(
                    new RecyclerView.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            return new RecyclerView.ViewHolder(view) {};
        }

        @Override
        public void onBindViewHolder(RecyclerView.ViewHolder holder, int position) {
            LinearLayout view = (LinearLayout) holder.itemView;
            view.removeAllViews();
            view.setOnClickListener(null);
            view.setOnLongClickListener(null);
            // Taking a listener away leaves the view a button to a screen reader and the keyboard.
            view.setClickable(false);
            view.setLongClickable(false);
            view.setOnContextClickListener(null);
            view.setContextClickable(false);
            view.setOnKeyListener(null);
            ViewCompat.removeAccessibilityAction(
                    view, AccessibilityActionCompat.ACTION_LONG_CLICK.getId());
            view.setBackground(null);
            view.setMinimumHeight(0);
            view.setAlpha(1f);
            view.setElevation(0);
            view.setClipToOutline(false);
            view.setGravity(Gravity.NO_GRAVITY);
            view.setOrientation(LinearLayout.VERTICAL);
            margins(view, 0, 0);
            AllTabsPage.Item item = mItems.get(position);
            Context context = view.getContext();
            int pad = dp(12);
            view.setPadding(pad, pad / 2, pad, pad / 2);
            switch (item.kind) {
                case LABEL -> {
                    // The heading, and at its end the section's rows / cards switch.
                    view.setOrientation(LinearLayout.HORIZONTAL);
                    view.setGravity(Gravity.CENTER_VERTICAL);
                    view.setPaddingRelative(pad / 2, pad, 0, pad / 4);
                    TextView label;
                    if (mIncognito) {
                        label = text(context, context.getString(R.string.lb_incognito_tabs), 16);
                        label.setTypeface(null, Typeface.BOLD);
                        // Light on incognito's dark page.
                        label.setTextColor(ink(0xff));
                    } else {
                        label =
                                text(context, context.getString(item.pinnedLabel
                                        ? R.string.lb_pinned : R.string.lb_tabs_section), 11);
                        styleSectionHeading(label);
                    }
                    label.setTag("label");
                    view.addView(label, new LinearLayout.LayoutParams(0, wrap(), 1));
                    if (mIncognito) {
                        Button closeAll =
                                new Button(context, null, android.R.attr.borderlessButtonStyle);
                        closeAll.setText(R.string.lb_close_all);
                        closeAll.setAllCaps(false);
                        closeAll.setTypeface(null, Typeface.BOLD);
                        closeAll.setTextColor(INCOGNITO_TINT);
                        closeAll.setTag("closeAll");
                        closeAll.setOnClickListener(v -> closeAllIncognito());
                        view.addView(closeAll);
                    }
                    boolean cards = look().cards(item.pinnedLabel);
                    ImageView change = new ImageView(context);
                    change.setImageResource(cards ? R.drawable.lb_rows : R.drawable.lb_cards);
                    change.setScaleType(ImageView.ScaleType.CENTER);
                    change.setContentDescription(
                            context.getString(
                                    cards ? R.string.lb_show_as_rows : R.string.lb_show_as_cards));
                    change.setImageTintList(
                            android.content.res.ColorStateList.valueOf(ink(0x99)));
                    change.setOnClickListener(v -> switchLook(item.pinnedLabel));
                    change.setTag("look");
                    view.addView(change, new LinearLayout.LayoutParams(dp(40), dp(32)));
                }
                case NEW_TAB -> {
                    view.setGravity(Gravity.CENTER_HORIZONTAL);
                    view.setPadding(pad, pad, pad, pad);
                    // Incognito's page keeps its heading with nothing under it.
                    if (mIncognito) {
                        TextView heading =
                                text(context, context.getString(R.string.lb_incognito_tabs), 16);
                        heading.setTypeface(null, Typeface.BOLD);
                        heading.setTextColor(ink(0xff));
                        heading.setPaddingRelative(pad / 2, pad / 2, 0, 0);
                        heading.setTag("emptyHeading");
                        LinearLayout.LayoutParams start =
                                new LinearLayout.LayoutParams(
                                        ViewGroup.LayoutParams.MATCH_PARENT, wrap());
                        view.addView(heading, start);
                    }
                    // The rest centred, a gap below the headings, as the prototype has it.
                    View gap = new View(context);
                    view.addView(gap, new LinearLayout.LayoutParams(1, dp(EMPTY_TOP_DP)));
                    Space owner = spaceOf(mSpaceId);
                    TextView icon =
                            text(context, mIncognito ? "🕶" : owner != null ? owner.icon : "", 40);
                    icon.setGravity(Gravity.CENTER);
                    icon.setTag("emptyIcon");
                    view.addView(icon);
                    TextView what =
                            text(
                                    context,
                                    mIncognito
                                            ? context.getString(R.string.lb_incognito_empty)
                                            : context.getString(
                                                    R.string.lb_no_tabs_in,
                                                    owner != null ? owner.name : ""),
                                    15);
                    what.setTextColor(ink(0x99));
                    what.setTag("emptyText");
                    what.setGravity(Gravity.CENTER);
                    what.setPadding(0, pad, 0, pad);
                    view.addView(what);
                    Button add = new Button(context, null, android.R.attr.borderlessButtonStyle);
                    add.setText(
                            "＋  "
                                    + context.getString(Home.newTabName(mIncognito)));
                    add.setAllCaps(false);
                    add.setTypeface(null, Typeface.BOLD);
                    add.setTextColor(Color.WHITE);
                    add.setPadding(dp(22), 0, dp(22), 0);
                    GradientDrawable pill = new GradientDrawable();
                    pill.setCornerRadius(dp(24));
                    pill.setColor(accent());
                    add.setBackground(pill);
                    add.setTag("emptyAdd");
                    view.addView(
                            add,
                            new LinearLayout.LayoutParams(
                                    ViewGroup.LayoutParams.WRAP_CONTENT, dp(48)));
                    add.setOnClickListener(
                            v -> {
                                // Incognito's page opens an incognito tab; the shown space opens
                                // a tab in place; another opens with one. Home then shows or goes
                                // for what is shown (LbPhoneShell.homeActionDone).
                                if (mIncognito) {
                                    mShell.openNewTab(/* incognito= */ true);
                                    mShell.homeActionDone();
                                } else {
                                    mShell.searchForNewTab(mSpaceId);
                                }
                            });
                }
                case PINNED_GROUP, GROUP -> {
                    TabInfo first = mTabs.get(item.tab);
                    String title =
                            first.groupTitle.isEmpty()
                                    ? context.getString(R.string.lb_unnamed_group)
                                    : first.groupTitle;
                    TextView header =
                            text(context, (item.collapsed ? "›  " : "⌄  ") + title + "  " + item.count, 15);
                    header.setTypeface(null, Typeface.BOLD);
                    // The arrow, in words.
                    header.setContentDescription(
                            context.getResources()
                                    .getQuantityString(
                                            item.collapsed
                                                    ? R.plurals.lb_group_collapsed
                                                    : R.plurals.lb_group_expanded,
                                            item.count,
                                            title,
                                            item.count));
                    view.addView(header);
                    if (mShownSpace) {
                        view.setOnClickListener(v -> mShell.toggleGroup(first));
                        // Held: the group's menu (GroupMenu), Pin or Unpin Group among it.
                        view.setOnLongClickListener(
                                v -> mShell.showGroupMenu(v, first, AllTabsView.this::refresh));
                    }
                }
                case DIVIDER -> {
                    view.setPadding(pad, pad / 2, pad, pad / 2);
                    View line = new View(context);
                    line.setBackgroundColor(ink(0x24));
                    line.setTag("divider");
                    view.addView(
                            line,
                            new LinearLayout.LayoutParams(
                                    ViewGroup.LayoutParams.MATCH_PARENT, Math.max(1, dp(1))));
                }
                case PINNED_TAB, CARD -> {
                    TabInfo tab = mTabs.get(item.tab);
                    if (item.asCard) {
                        bindCard(view, item.tab, tab);
                    } else {
                        bindRow(view, item.tab, tab, item.indented);
                    }
                    bindTab(view, item.tab, tab);
                }
            }
        }

        /**
         * A tab as a row (docs/ux.md §10, Home): a rounded strip (HomeColors) with the site's
         * icon, the title on one line and ✕. No tab is marked as the shown one: home is for
         * picking.
         */
        private void bindRow(LinearLayout view, int index, TabInfo tab, boolean indented) {
            Context context = view.getContext();
            view.setOrientation(LinearLayout.HORIZONTAL);
            view.setGravity(Gravity.CENTER_VERTICAL);
            view.setMinimumHeight(dp(46));
            view.setPaddingRelative(dp(indented ? 28 : 12), 0, dp(4), 0);
            view.setBackground(surface(dp(12)));
            view.setElevation(dp(1));
            margins(view, dp(4), dp(3));
            boolean faded = Home.fades(tab.pinned, tab.asleep);
            ImageView icon = siteIcon(context, tab);
            icon.setAlpha(faded ? FADED : 1f);
            view.addView(icon, new LinearLayout.LayoutParams(dp(20), dp(20)));
            TextView title = text(context, titleOf(tab), 15);
            title.setTextColor(ink(0xff));
            title.setTag("title");
            title.setSingleLine(true);
            title.setEllipsize(TextUtils.TruncateAt.END);
            title.setPaddingRelative(dp(10), 0, dp(4), 0);
            title.setAlpha(faded ? FADED : 1f);
            view.addView(title, new LinearLayout.LayoutParams(0, wrap(), 1));
            view.addView(
                    closeButton(context, index, tab),
                    new LinearLayout.LayoutParams(dp(36), dp(36)));
        }

        /**
         * A tab as a card: a rounded tile (HomeColors) with its preview (the shown space's; others'
         * tabs aren't loaded, and show the site's initial) with ✕ in its top end corner, then the
         * site's icon and the title, and the site under them.
         */
        private void bindCard(LinearLayout view, int index, TabInfo tab) {
            Context context = view.getContext();
            view.setPadding(0, 0, 0, 0);
            view.setMinimumHeight(dp(CARD_PREVIEW_DP));
            view.setBackground(surface(dp(14)));
            view.setClipToOutline(true);
            view.setElevation(dp(2));
            margins(view, dp(5), dp(5));
            boolean faded = Home.fades(tab.pinned, tab.asleep);
            int height = dp(CARD_PREVIEW_DP);
            // A tab not loaded since a restart has no preview yet (they are kept in memory): its
            // site's initial stands in, under the preview that covers it once there is one.
            FrameLayout frame = new FrameLayout(context);
            frame.setBackgroundColor(colors().previewFrame);
            TextView initial =
                    text(context, previewInitial(TabInfo.siteOf(tab.url), titleOf(tab)), 28);
            initial.setGravity(Gravity.CENTER);
            initial.setTextColor(ink(0x66));
            initial.setTag("initial");
            // A picture's stand-in: the title says what the tab is.
            initial.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            frame.addView(initial, new FrameLayout.LayoutParams(match(), match()));
            if (!mIncognito && mShownSpace && tab.id >= 0) {
                TopCropImageView preview = new TopCropImageView(context);
                frame.addView(preview, new FrameLayout.LayoutParams(match(), match()));
                mShell.loadPreview(
                        tab.id,
                        dp(180),
                        height,
                        bitmap -> {
                            if (bitmap != null) preview.setImageBitmap(bitmap);
                        });
            }
            frame.setAlpha(faded ? FADED : 1f);
            // ✕ is beside the preview, not in it: a sleeping tab's preview is faded, its − isn't.
            FrameLayout top = new FrameLayout(context);
            top.addView(frame, new FrameLayout.LayoutParams(match(), match()));
            TextView close = closeButton(context, index, tab);
            // On a disc of the card's colour, to read on any page.
            close.setTextColor(ink(0xff));
            close.setBackground(closeDisc());
            top.addView(
                    close, new FrameLayout.LayoutParams(dp(40), dp(40), Gravity.TOP | Gravity.END));
            view.addView(top, new LinearLayout.LayoutParams(match(), height));
            LinearLayout caption = new LinearLayout(context);
            caption.setOrientation(LinearLayout.HORIZONTAL);
            caption.setGravity(Gravity.CENTER_VERTICAL);
            caption.setPadding(dp(8), dp(8), dp(8), dp(2));
            caption.setAlpha(faded ? FADED : 1f);
            caption.addView(siteIcon(context, tab), new LinearLayout.LayoutParams(dp(20), dp(20)));
            TextView title = text(context, titleOf(tab), 13);
            title.setTextColor(ink(0xff));
            title.setTag("title");
            title.setSingleLine(true);
            title.setEllipsize(TextUtils.TruncateAt.END);
            title.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
            title.setPaddingRelative(dp(6), 0, 0, 0);
            caption.addView(title, new LinearLayout.LayoutParams(0, wrap(), 1));
            view.addView(caption);
            String site = TabInfo.siteOf(tab.url);
            TextView host = text(context, site, 12);
            host.setSingleLine(true);
            host.setEllipsize(TextUtils.TruncateAt.END);
            host.setTextColor(ink(0x99));
            host.setPaddingRelative(dp(34), 0, dp(8), dp(8));
            view.addView(host);
        }

        /**
         * A row's or card's ✕, on every space's page: closes the tab as its menu's Close does (a
         * pinned tab goes to sleep); a sleeping pinned tab's is − and removes it.
         */
        private TextView closeButton(Context context, int index, TabInfo tab) {
            boolean asleep = Home.fades(tab.pinned, tab.asleep);
            TextView close = text(context, asleep ? "−" : "✕", 14);
            close.setGravity(Gravity.CENTER);
            close.setTextColor(ink(0x99));
            close.setContentDescription(
                    context.getString(
                            asleep ? R.string.lb_remove_named : R.string.lb_close_named,
                            titleOf(tab)));
            close.setTag("close");
            close.setBackground(ripple(context));
            close.setOnClickListener(
                    v -> {
                        if (mShownSpace || mIncognito) {
                            mShell.closeFromHome(tab.id, mIncognito);
                        } else {
                            mShell.closeInSpace(mSpaceId, index, tab);
                        }
                        refresh();
                    });
            return close;
        }

        /** The site's icon for {@code tab}: its initial on a tile, then its favicon once loaded. */
        private ImageView siteIcon(Context context, TabInfo tab) {
            ImageView icon = new ImageView(context);
            icon.setScaleType(ImageView.ScaleType.FIT_CENTER);
            String letter = previewInitial(TabInfo.siteOf(tab.url), titleOf(tab));
            icon.setImageDrawable(new LetterTile(letter, colors(), dp(5), dp(11)));
            icon.setClipToOutline(true);
            mShell.loadFavicon(
                    tab.url,
                    dp(20),
                    mIncognito,
                    bitmap -> {
                        if (bitmap != null) icon.setImageBitmap(bitmap);
                    });
            return icon;
        }

        private void bindTab(View view, int index, TabInfo tab) {
            view.setOnClickListener(
                    v -> {
                        // From a new tab's home: that new tab goes once another tab is shown, as
                        // Chromium's new tab page goes when left for a tab it never loaded a page
                        // in. Read now: showing a tab changes what home is for.
                        int leftNewTab =
                                mForNewTab ? mShell.shownTabId() : Tab.INVALID_TAB_ID;
                        if (mIncognito) {
                            TabModel model = mShell.selector().getModel(true);
                            mShell.selector().selectModel(true);
                            model.setIndex(index, TabSelectionType.FROM_USER);
                        } else {
                            mShell.selector().selectModel(false);
                            mShell.showTab(mSpaceId, index, tab.url);
                        }
                        mShell.homeActionDone();
                        if (leftNewTab != Tab.INVALID_TAB_ID) mShell.closeNewTabPage(leftNewTab);
                    });
            // Holding a tab of the shown space lifts it to drag, or, let go, shows its menu
            // (DragTabs).
            if (mShownSpace) offerMenu(view, tab);
            // The arrows go between a tab and its ✕, one inside the other, only here.
            View close = view.findViewWithTag("close");
            view.setOnKeyListener(
                    (v, key, event) -> {
                        if (goesTo(/* end= */ true, v, key, event)) return close.requestFocus();
                        if (!mShownSpace || !Home.opensMenu(key, event)) return false;
                        // Enter let go later isn't a click.
                        v.setPressed(false);
                        return showMenu(v, tab);
                    });
            // The keyboard on ✕, where closing a tab leaves it: keys don't reach the tab then.
            close.setOnKeyListener(
                    (v, key, event) -> {
                        if (goesTo(/* end= */ false, view, key, event)) return view.requestFocus();
                        return mShownSpace
                                && key == KeyEvent.KEYCODE_F10
                                && Home.opensMenu(key, event)
                                && showMenu(view, tab);
                    });
        }

        /** Whether {@code event} is the arrow to {@code view}'s end, where its ✕ is, or start. */
        private boolean goesTo(boolean end, View view, int key, KeyEvent event) {
            boolean rightToLeft = view.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL;
            return Home.isArrowTo(end, rightToLeft, key, event);
        }

        boolean isTabAt(int place) {
            return place >= 0 && place < mItems.size() && mItems.get(place).isTab();
        }

        /** The id of the tab at {@code place}; -1 where there is none, or none that is open. */
        int tabIdAt(int place) {
            return isTabAt(place) ? mTabs.get(mItems.get(place).tab).id : -1;
        }

        /** Where the open tab {@code id} is; -1 if it isn't here. */
        int placeOf(int id) {
            for (int i = 0; id >= 0 && i < mItems.size(); i++) {
                if (tabIdAt(i) == id) return i;
            }
            return -1;
        }

        /**
         * The tab's menu for whoever can't hold the tab: a screen reader's long click, a mouse's
         * right click; a keyboard has Shift+F10 or Enter held (bindTab). Not a long click listener,
         * which a finger's hold, the drag's, would set off too.
         */
        private void offerMenu(View view, TabInfo tab) {
            ViewCompat.replaceAccessibilityAction(
                    view,
                    AccessibilityActionCompat.ACTION_LONG_CLICK,
                    view.getContext().getString(R.string.lb_tab_menu),
                    (v, arguments) -> showMenu(view, tab));
            view.setOnContextClickListener(
                    v -> {
                        mMenuClicked = true;
                        return showMenu(v, tab);
                    });
        }

        private boolean showMenu(View view, TabInfo tab) {
            return mShell.showHoldMenu(view, tab, AllTabsView.this::refresh);
        }
    }

    /**
     * The letter a card shows where its tab has no preview: the site's first, without a leading
     * "www.", else the title's, else none.
     */
    static String previewInitial(String site, String title) {
        String from = site.startsWith("www.") ? site.substring(4) : site;
        if (from.isEmpty()) from = title.trim();
        if (from.isEmpty()) return "";
        return new String(Character.toChars(Character.toUpperCase(from.codePointAt(0))));
    }

    private String titleOf(TabInfo tab) {
        String title =
                mIncognito ? tab.title : TabNames.titleToShow(tab.custom, tab.title, tab.asleep);
        if (!title.isEmpty()) return title;
        String site = TabInfo.siteOf(tab.url);
        return site.isEmpty() ? tab.url : site;
    }

    // ------------------------------------------------------------------ hold menu

    // ------------------------------------------------------------------ helpers

    /** How faded a sleeping pinned tab's icon, preview and title are; its card's preview height. */
    static final float FADED = 0.45f;

    static final int CARD_PREVIEW_DP = 170;

    /** Incognito's own colour, its ＋ and its buttons'. */
    static final int INCOGNITO_TINT = 0xFFB47EF1;

    /** Home's colours for the theme, or incognito's. */
    private HomeColors colors() {
        return HomeColors.of(mActivity, mIncognito);
    }

    /** A row's or card's background, with rounded corners: white, or dark in dark mode. */
    private GradientDrawable surface(int radius) {
        GradientDrawable surface = new GradientDrawable();
        surface.setCornerRadius(radius);
        surface.setColor(colors().surface);
        return surface;
    }

    /**
     * What a card's ✕ sits on: a disc of the card's own colour, a little see-through, smaller than
     * the button. A press shows on the disc alone, which masks its ripple.
     */
    private RippleDrawable closeDisc() {
        SpaceButton.DiscDrawable disc =
                new SpaceButton.DiscDrawable(SpaceButton.withAlpha(colors().surface, 0xe6));
        int inset = dp(7);
        disc.setInsets(new int[] {inset, inset, inset, inset});
        return new RippleDrawable(
                android.content.res.ColorStateList.valueOf(ink(0x33)), disc, /* mask= */ null);
    }

    /** The text's own colour at {@code alpha}: dark ink, or light in dark mode and incognito. */
    private int ink(int alpha) {
        return colors().ink(alpha);
    }

    private static android.graphics.drawable.@Nullable Drawable ripple(Context context) {
        TypedValue value = new TypedValue();
        if (!context.getTheme()
                .resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, value, true)) {
            return null;
        }
        return context.getDrawable(value.resourceId);
    }

    /** A list item's margins: {@code side} left and right, {@code vertical} above and below. */
    private static void margins(View view, int side, int vertical) {
        if (!(view.getLayoutParams() instanceof ViewGroup.MarginLayoutParams params)) return;
        if (params.leftMargin == side && params.topMargin == vertical) return;
        params.setMargins(side, vertical, side, vertical);
        view.setLayoutParams(params);
    }

    private @Nullable Space spaceOf(String id) {
        for (Space space : mSpaces) {
            if (space.id.equals(id)) return space;
        }
        return null;
    }

    /** The site's initial on a rounded tile, a favicon's stand-in. */
    static final class LetterTile extends android.graphics.drawable.Drawable {
        private final String mLetter;
        private final android.graphics.Paint mTile =
                new android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG);
        private final android.graphics.Paint mText =
                new android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG);
        private final int mRadius;

        LetterTile(String letter, HomeColors colors, int radius, int textSize) {
            mLetter = letter;
            mRadius = radius;
            mTile.setColor(colors.tile);
            mText.setColor(colors.tileText);
            mText.setTextSize(textSize);
            mText.setFakeBoldText(true);
            mText.setTextAlign(android.graphics.Paint.Align.CENTER);
        }

        String letter() {
            return mLetter;
        }

        @Override
        public void draw(android.graphics.Canvas canvas) {
            android.graphics.Rect b = getBounds();
            canvas.drawRoundRect(
                    b.left, b.top, b.right, b.bottom, mRadius, mRadius, mTile);
            android.graphics.Paint.FontMetrics m = mText.getFontMetrics();
            canvas.drawText(
                    mLetter, b.exactCenterX(), b.exactCenterY() - (m.ascent + m.descent) / 2, mText);
        }

        @Override
        public void setAlpha(int alpha) {
            mTile.setAlpha(alpha);
            mText.setAlpha(alpha);
        }

        @Override
        public void setColorFilter(android.graphics.@Nullable ColorFilter filter) {
            mTile.setColorFilter(filter);
            mText.setColorFilter(filter);
        }

        @Override
        @SuppressWarnings("deprecation")
        public int getOpacity() {
            return android.graphics.PixelFormat.TRANSLUCENT;
        }
    }

    /**
     * An image scaled to cover the view, its top kept and its sides cut evenly: a page's preview
     * shows its top, also one captured with the window turned the other way.
     */
    static final class TopCropImageView extends ImageView {
        TopCropImageView(Context context) {
            super(context);
            setScaleType(ScaleType.MATRIX);
        }

        @Override
        protected boolean setFrame(int l, int t, int r, int b) {
            boolean changed = super.setFrame(l, t, r, b);
            android.graphics.drawable.Drawable image = getDrawable();
            if (image != null && image.getIntrinsicWidth() > 0 && image.getIntrinsicHeight() > 0) {
                float scale =
                        Math.max(
                                (float) (r - l) / image.getIntrinsicWidth(),
                                (float) (b - t) / image.getIntrinsicHeight());
                android.graphics.Matrix matrix = new android.graphics.Matrix();
                matrix.setScale(scale, scale);
                matrix.postTranslate((r - l - image.getIntrinsicWidth() * scale) / 2, 0);
                setImageMatrix(matrix);
            }
            return changed;
        }

        @Override
        public void setImageBitmap(android.graphics.Bitmap bitmap) {
            super.setImageBitmap(bitmap);
            requestLayout();
            if (getWidth() > 0) setFrame(getLeft(), getTop(), getRight(), getBottom());
        }
    }

    /** Whether Back is home's now (Home.takesBack). */
    boolean takesBackForTesting() {
        return mBack.isEnabled();
    }

    @Nullable FrameLayout viewForTesting() {
        return mShown ? mRoot : null;
    }

    /** The spaces home's pages show, in order. */
    List<String> spaceIdsForTesting() {
        List<String> ids = new ArrayList<>();
        for (Space space : mSpaces) ids.add(space.id);
        return ids;
    }

    /** Little Blue's accent, lighter in dark mode and in incognito. */
    private int accent() {
        return Accent.of(mActivity, mIncognito);
    }

    /**
     * The footer: ＋ in the colour of the space in view, or incognito's purple, and named for the
     * kind of tab it makes; Done, the primary button, filled with the accent (branding/README.md,
     * Colours), Close all in it.
     */
    private void colourButtons() {
        int accent = accent();
        Space space = spaceInView();
        GradientDrawable fab = new GradientDrawable();
        fab.setCornerRadius(dp(FAB_RADIUS_DP));
        // The page's tint: the space's, or incognito's purple.
        fab.setColor(
                mIncognito ? INCOGNITO_TINT : space == null ? accent : SpaceStore.tint(space.hue));
        mAdd.setBackground(fab);
        mAdd.setContentDescription(mActivity.getString(Home.newTabName(mIncognito)));
        // The bar's space button says which space's page is in view.
        if (mShown) mShell.showOnBar(space);
        GradientDrawable pill = new GradientDrawable();
        pill.setCornerRadius(dp(20));
        pill.setColor(accent);
        mDone.setBackground(pill);
    }

    int accentForTesting() {
        return accent();
    }

    int addColourForTesting() {
        return ((GradientDrawable) mAdd.getBackground()).getColor().getDefaultColor();
    }

    LinearLayout footerForTesting() {
        return mFooter;
    }

    private int themeColor(int attr) {
        TypedArray array = mActivity.obtainStyledAttributes(new int[] {attr});
        int color = array.getColor(0, Color.WHITE);
        array.recycle();
        return color;
    }

    static TextView text(Context context, String text, int sp) {
        TextView view = new TextView(context);
        view.setText(text);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        return view;
    }

    private int dp(int dp) {
        return Math.round(dp * mActivity.getResources().getDisplayMetrics().density);
    }

    private static int match() {
        return ViewGroup.LayoutParams.MATCH_PARENT;
    }

    private static int wrap() {
        return ViewGroup.LayoutParams.WRAP_CONTENT;
    }

    private static ViewGroup.LayoutParams matchParams() {
        return new ViewGroup.LayoutParams(match(), match());
    }
}
