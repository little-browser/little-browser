// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.Mockito.doReturn;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.view.View;
import android.view.ViewGroup;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.constraintlayout.widget.ConstraintLayout;
import androidx.core.graphics.Insets;
import androidx.core.view.WindowInsetsCompat;
import androidx.recyclerview.widget.RecyclerView;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.List;

/**
 * The tablet sidebar laid out as the desktop's on Chromium's rail: the toolbar's rows and the shown
 * space and "Pinned" in the header, the divider and "Tabs" above today's tabs, the spaces and ＋
 * in the footer.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class SidebarSpacesTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private SpaceStore.Natives mStore;
    @Mock private Profiles.Natives mProfiles;

    private Activity mActivity;

    private Rail mRailViews;
    private ConstraintLayout mRail;
    private LinearLayout mHeader;
    private LinearLayout mFooter;
    private View mCollapse;
    private View mSpacer;
    private View mSearch;
    private View mNewTab;
    private View mSeparator;
    private View mTabList;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        SpaceStore.setNativesForTesting(mStore);
        Profiles.setNativesForTesting(mProfiles);
        doReturn(new String[] {"Default", "Profile 1"}).when(mProfiles).dirs();
        doReturn(new String[] {"", "Work"}).when(mProfiles).names();
        doReturn(0xff3366cc).when(mStore).tint(anyInt());

        mRailViews = new Rail(mActivity);
        mRail = mRailViews.rail;
        mHeader = mRailViews.header;
        mFooter = mRailViews.footer;
        mCollapse = mRailViews.collapse;
        mSpacer = mRailViews.spacer;
        mSearch = mRailViews.search;
        mNewTab = mRailViews.newTab;
        mSeparator = mRailViews.separator;
        mTabList = mRailViews.tabList;
    }

    /** Chromium's rail in {@code activity}'s window, as vertical_tab_layout.xml makes it. */
    static final class Rail {
        final Activity activity;
        final ConstraintLayout rail;
        final LinearLayout header;
        final LinearLayout footer;
        final View collapse;
        final View spacer;
        final View search;
        final View newTab;
        final View separator;
        final View tabList;

        Rail(Activity activity) {
            this.activity = activity;
            rail = new ConstraintLayout(activity);
            header = new LinearLayout(activity);
            collapse = new View(activity);
            spacer = new View(activity);
            search = new View(activity);
            header.addView(collapse, new LinearLayout.LayoutParams(40, 40));
            header.addView(spacer, new LinearLayout.LayoutParams(0, 10, /* weight= */ 1));
            header.addView(search, new LinearLayout.LayoutParams(40, 40));
            rail.addView(header);
            separator = new View(activity);
            separator.setId(View.generateViewId());
            rail.addView(separator);
            tabList = new RecyclerView(activity);
            tabList.setId(View.generateViewId());
            rail.addView(
                    tabList,
                    new ConstraintLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
            footer = new LinearLayout(activity);
            footer.setId(View.generateViewId());
            newTab = new View(activity);
            footer.addView(
                    newTab, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 40));
            rail.addView(footer);
            activity.setContentView(rail);
        }

        SidebarSpaces decorate() {
            SidebarSpaces.decorate(
                    rail, header, footer, collapse, spacer, search, newTab, separator, tabList);
            SidebarSpaces sidebar = SidebarSpaces.of(activity);
            assertNotNull(sidebar);
            return sidebar;
        }
    }

    private int dp(int dp) {
        return Math.round(dp * mActivity.getResources().getDisplayMetrics().density);
    }

    private SidebarSpaces decorate() {
        return mRailViews.decorate();
    }

    // The toggle's icon is the desktop's: shown, the one that hides; slid in, the one that keeps
    // it shown.
    @Test
    public void theTogglesIconIsTheDesktops() {
        assertEquals(R.drawable.lb_sidebar_hide, SidebarSpaces.toggleIcon(true));
        assertEquals(R.drawable.lb_sidebar_keep, SidebarSpaces.toggleIcon(false));
    }

    @Test
    public void theHeaderIsTheToolbarsRowsThenTheShownSpace() {
        assertNull(SidebarSpaces.of(mActivity));
        SidebarSpaces sidebar = decorate();
        // It is kept on the window, not in a list that would outlive it.
        assertSame(sidebar, mActivity.getWindow().getDecorView().getTag(R.id.lb_sidebar_spaces));

        assertEquals(LinearLayout.VERTICAL, mHeader.getOrientation());
        SidebarRows rows = sidebar.rowsForTesting();
        assertSame(rows.titleRow(), mHeader.getChildAt(0));
        assertSame(rows.addressRow(), mHeader.getChildAt(1));
        assertSame(sidebar.headerForTesting(), mHeader.getChildAt(2));
        // Then the pinned tabs' heading, above them.
        assertSame(sidebar.pinnedHeadingForTesting(), mHeader.getChildAt(3));
        assertEquals("Pinned", sidebar.pinnedHeadingForTesting().getText().toString());
        // The title row starts with Chromium's sidebar toggle.
        assertSame(mCollapse, rows.titleRow().getChildAt(0));
        // Chromium's spacer and tab search have no place in it.
        assertEquals(View.GONE, mSpacer.getVisibility());
        assertEquals(View.GONE, mSearch.getVisibility());
    }

    // While a new tab's search is up no tab row looks selected: Chromium's rows bind again, and
    // its binder asks hidesSelection; after, they bind again with the shown tab's selected look.
    @Test
    public void tabRowsLookUnselectedWhileANewTabsSearchIsUp() {
        SidebarSpaces sidebar = decorate();
        RecyclerView list = (RecyclerView) mTabList;
        int[] rebound = {0};
        RecyclerView.Adapter<RecyclerView.ViewHolder> adapter =
                new RecyclerView.Adapter<>() {
                    @Override
                    public RecyclerView.ViewHolder onCreateViewHolder(ViewGroup parent, int type) {
                        return new RecyclerView.ViewHolder(new View(parent.getContext())) {};
                    }

                    @Override
                    public void onBindViewHolder(RecyclerView.ViewHolder holder, int position) {}

                    @Override
                    public int getItemCount() {
                        return 3;
                    }
                };
        adapter.registerAdapterDataObserver(
                new RecyclerView.AdapterDataObserver() {
                    @Override
                    public void onItemRangeChanged(int start, int count) {
                        assertEquals(0, start);
                        assertEquals(3, count);
                        rebound[0]++;
                    }
                });
        list.setAdapter(adapter);
        View row = new View(mActivity);
        assertFalse(SidebarSpaces.hidesSelection(row));

        sidebar.setNewTabPending(true);
        assertTrue(sidebar.newTabPendingForTesting());
        assertTrue(SidebarSpaces.hidesSelection(row));
        assertEquals(1, rebound[0]);
        // Saying so again binds nothing.
        sidebar.setNewTabPending(true);
        assertEquals(1, rebound[0]);

        sidebar.setNewTabPending(false);
        assertFalse(sidebar.newTabPendingForTesting());
        assertFalse(SidebarSpaces.hidesSelection(row));
        assertEquals(2, rebound[0]);
    }

    // A row of a window with no sidebar looks as Chromium binds it.
    @Test
    public void rowsOfAWindowWithNoSidebarKeepTheirSelection() {
        assertFalse(SidebarSpaces.hidesSelection(new View(mActivity)));
    }

    // The divider, always shown, then "Tabs" above today's tabs.
    @Test
    public void tabsIsAHeadingAboveTodaysTabsWhichRunDownToTheFooter() {
        mSeparator.setVisibility(View.GONE);
        SidebarSpaces sidebar = decorate();
        TextView row = sidebar.tabsHeadingForTesting();
        assertSame(mRail, row.getParent());
        assertEquals("Tabs", row.getText().toString());
        assertFalse(row.isClickable());
        ConstraintLayout.LayoutParams rowParams =
                (ConstraintLayout.LayoutParams) row.getLayoutParams();
        // After the pinned tabs' divider, which shows with no pinned tabs too.
        assertEquals(mSeparator.getId(), rowParams.topToBottom);
        assertEquals(View.VISIBLE, mSeparator.getVisibility());
        // The rail hides it again (no pinned tabs); its next layout shows it.
        mSeparator.setVisibility(View.GONE);
        SidebarSpaces.fit(mRail);
        assertEquals(View.VISIBLE, mSeparator.getVisibility());
        ConstraintLayout.LayoutParams list =
                (ConstraintLayout.LayoutParams) mTabList.getLayoutParams();
        assertEquals(row.getId(), list.topToBottom);
        // Today's tabs fill the room down to the footer, which stays at the bottom.
        assertEquals(0, list.height);
        assertEquals(mFooter.getId(), list.bottomToTop);
        ConstraintLayout.LayoutParams footer =
                (ConstraintLayout.LayoutParams) mFooter.getLayoutParams();
        assertEquals(ConstraintLayout.LayoutParams.PARENT_ID, footer.bottomToBottom);
        // On one line, however narrow the sidebar is as it slides in.
        assertEquals(1, row.getMaxLines());
        assertEquals(1, sidebar.pinnedHeadingForTesting().getMaxLines());
        // The divider runs across the sidebar, every time Chromium makes it its short dash again.
        int dash = dp(24);
        for (int pass = 0; pass < 2; pass++) {
            ConstraintLayout.LayoutParams chromiums =
                    (ConstraintLayout.LayoutParams) mSeparator.getLayoutParams();
            chromiums.width = dash;
            chromiums.setMarginStart(0);
            chromiums.setMarginEnd(0);
            mSeparator.setLayoutParams(chromiums);
            SidebarSpaces.fit(mRail);
            ConstraintLayout.LayoutParams divider =
                    (ConstraintLayout.LayoutParams) mSeparator.getLayoutParams();
            assertEquals(ConstraintLayout.LayoutParams.MATCH_CONSTRAINT, divider.width);
            assertEquals(dp(12), divider.getMarginStart());
            assertEquals(dp(12), divider.getMarginEnd());
        }
    }

    @Test
    public void theFooterHasTheSpacesThenPlusInTheCorner() {
        SidebarSpaces sidebar = decorate();
        assertEquals(LinearLayout.HORIZONTAL, mFooter.getOrientation());
        assertSame(sidebar.dotsForTesting().getParent(), mFooter.getChildAt(0));
        View plus = mFooter.getChildAt(mFooter.getChildCount() - 1);
        assertEquals(
                mActivity.getString(R.string.lb_sidebar_add), plus.getContentDescription());
        // Chromium's new tab button gives way to ＋.
        assertEquals(View.GONE, mNewTab.getVisibility());
    }

    // The spaces are centred in the footer, as on the desktop: they fill the room left of ＋,
    // centred, with a margin as wide as ＋ on the other side.
    @Test
    public void theFootersSpacesAreCentred() {
        SidebarSpaces sidebar = decorate();
        LinearLayout dots = sidebar.dotsForTesting();
        android.widget.HorizontalScrollView scroller =
                (android.widget.HorizontalScrollView) dots.getParent();
        assertTrue(scroller.isFillViewport());
        assertEquals(
                android.view.Gravity.CENTER_HORIZONTAL,
                dots.getGravity() & android.view.Gravity.HORIZONTAL_GRAVITY_MASK);
        View plus = mFooter.getChildAt(mFooter.getChildCount() - 1);
        assertEquals(
                plus.getLayoutParams().width,
                ((LinearLayout.LayoutParams) scroller.getLayoutParams()).getMarginStart());
    }

    @Test
    public void afterTheRailsOwnLayoutTheSidebarsIsPutBack() {
        decorate();
        // Chromium's layout has the footer follow today's tabs.
        ConstraintLayout.LayoutParams footer =
                (ConstraintLayout.LayoutParams) mFooter.getLayoutParams();
        footer.topToBottom = mTabList.getId();
        mFooter.setLayoutParams(footer);
        // The rail lays its buttons out again, as it does when it collapses or expands.
        mHeader.setOrientation(LinearLayout.HORIZONTAL);
        mSpacer.setVisibility(View.VISIBLE);
        mSearch.setVisibility(View.VISIBLE);
        mFooter.setOrientation(LinearLayout.VERTICAL);
        mNewTab.setVisibility(View.VISIBLE);
        SidebarSpaces.fit(mRail);
        assertEquals(LinearLayout.VERTICAL, mHeader.getOrientation());
        assertEquals(View.GONE, mSpacer.getVisibility());
        assertEquals(View.GONE, mSearch.getVisibility());
        assertEquals(LinearLayout.HORIZONTAL, mFooter.getOrientation());
        assertEquals(View.GONE, mNewTab.getVisibility());
        footer = (ConstraintLayout.LayoutParams) mFooter.getLayoutParams();
        assertEquals(ConstraintLayout.LayoutParams.UNSET, footer.topToBottom);
        assertEquals(ConstraintLayout.LayoutParams.PARENT_ID, footer.bottomToBottom);
    }

    private static WindowInsetsCompat bottomInsets(int bar, int gestures) {
        return new WindowInsetsCompat.Builder()
                .setInsets(WindowInsetsCompat.Type.navigationBars(), Insets.of(0, 0, 0, bar))
                .setInsets(
                        WindowInsetsCompat.Type.mandatorySystemGestures(),
                        Insets.of(0, 0, 0, gestures))
                .build();
    }

    /** Lays the rail out to end {@code below} above the window's bottom. */
    private void layOutRail(int below) {
        int[] at = new int[2];
        mRail.getLocationInWindow(at);
        mRail.layout(0, 0, 300, mRail.getRootView().getHeight() - below - at[1]);
    }

    // The insets arrive after the rail is made, and may change with the rail staying as it is.
    @Test
    public void theFootersButtonsStayAboveTheSystemsBarAndGestureZone() {
        SidebarSpaces sidebar = decorate();
        layOutRail(0);
        assertEquals(0, mFooter.getPaddingBottom());
        sidebar.setInsetsForTesting(bottomInsets(24, 32));
        mRail.getViewTreeObserver().dispatchOnGlobalLayout();
        assertEquals(32, mFooter.getPaddingBottom());
        // The rail's own layout of its buttons keeps it.
        SidebarSpaces.fit(mRail);
        assertEquals(32, mFooter.getPaddingBottom());
        sidebar.setInsetsForTesting(bottomInsets(0, 0));
        mRail.getViewTreeObserver().dispatchOnGlobalLayout();
        assertEquals(0, mFooter.getPaddingBottom());
    }

    // Where Chromium ends the rail above the bar (3-button navigation) or the keyboard, the footer
    // stays at the rail's bottom.
    @Test
    public void aRailAboveTheSystemsBarKeepsItsFooterAtItsBottom() {
        SidebarSpaces sidebar = decorate();
        sidebar.setInsetsForTesting(bottomInsets(48, 48));
        layOutRail(48);
        mRail.getViewTreeObserver().dispatchOnGlobalLayout();
        assertEquals(0, mFooter.getPaddingBottom());
        layOutRail(20);
        mRail.getViewTreeObserver().dispatchOnGlobalLayout();
        assertEquals(28, mFooter.getPaddingBottom());
        assertEquals(0, SidebarSpaces.overlap(48, 300));
        assertEquals(48, SidebarSpaces.overlap(48, -10));
    }

    // Fitting again asks for no layout: from a layout, that would never end.
    @Test
    public void fittingAgainAsksForNoLayout() {
        SidebarSpaces sidebar = decorate();
        sidebar.setInsetsForTesting(bottomInsets(24, 32));
        SidebarSpaces.fit(mRail);
        mFooter.measure(
                View.MeasureSpec.makeMeasureSpec(300, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(80, View.MeasureSpec.EXACTLY));
        mFooter.layout(0, 0, 300, 80);
        assertFalse(mFooter.isLayoutRequested());
        SidebarSpaces.fit(mRail);
        mRail.getViewTreeObserver().dispatchOnGlobalLayout();
        assertFalse(mFooter.isLayoutRequested());
    }

    @Test
    public void theBottomInsetIsTheDeeperOfTheBarAndTheGestureZone() {
        assertEquals(0, SidebarSpaces.bottomInset(null));
        assertEquals(48, SidebarSpaces.bottomInset(bottomInsets(48, 32)));
        assertEquals(32, SidebarSpaces.bottomInset(bottomInsets(24, 32)));
        // A side bar's inset isn't the bottom's.
        WindowInsetsCompat side =
                new WindowInsetsCompat.Builder()
                        .setInsets(WindowInsetsCompat.Type.navigationBars(), Insets.of(0, 0, 40, 0))
                        .build();
        assertEquals(0, SidebarSpaces.bottomInset(side));
    }

    @Test
    public void aRailWithoutTheSidebarIsLeftAlone() {
        SidebarSpaces.fit(mRail);
        assertEquals(View.VISIBLE, mSpacer.getVisibility());
        assertEquals(View.VISIBLE, mNewTab.getVisibility());
    }

    @Test
    public void theToolbarShowsTheShownTab() {
        SidebarSpaces sidebar = decorate();
        sidebar.showToolbar(true, false, false, "example.com", SidebarRows.SECURITY_OK);
        SidebarRows rows = sidebar.rowsForTesting();
        assertEquals("example.com", rows.addressForTesting());
        assertEquals(true, rows.backEnabledForTesting());
        assertEquals(false, rows.forwardEnabledForTesting());
    }

    @Test
    public void theToggleKeepsItsSquareWhateverChromiumSetsOnIt() {
        decorate();
        // Chromium's header layout sizes its collapse button for itself (updateHeaderLayout).
        LinearLayout.LayoutParams chromium = new LinearLayout.LayoutParams(44, 36);
        chromium.setMarginStart(12);
        mCollapse.setLayoutParams(chromium);
        SidebarSpaces.fit(mRail);
        LinearLayout.LayoutParams toggle = (LinearLayout.LayoutParams) mCollapse.getLayoutParams();
        int square = Math.round(40 * mActivity.getResources().getDisplayMetrics().density);
        assertEquals(square, toggle.width);
        assertEquals(square, toggle.height);
        assertEquals(0, toggle.getMarginStart());
    }

    @Test
    public void chromiumRepaintingTheRailKeepsTheSpacesTint() {
        SidebarSpaces sidebar = decorate();
        sidebar.show(List.of(new Space("a", "Personal", "🏠", 222, "Default")), "a");
        // Chromium paints the rail its own colour again (on a switch of tab model).
        SidebarSpaces.railRepainted(mRail, Color.BLACK);
        int rail = ((ColorDrawable) mRail.getBackground()).getColor();
        assertEquals(SidebarSpaces.washed(Color.BLACK, 0xff3366cc), rail);
        assertEquals(rail, sidebar.color());
    }

    // ＋'s New tab is among the tabs shown, and says so while those are the incognito ones.
    @Test
    public void addMenuNamesAnIncognitoTab() {
        SidebarSpaces sidebar = decorate();
        assertEquals("New tab", newTabItem(sidebar));
        sidebar.setIncognito(true);
        assertEquals("New incognito tab", newTabItem(sidebar));
    }

    private String newTabItem(SidebarSpaces sidebar) {
        android.view.Menu menu =
                new android.widget.PopupMenu(mRail.getContext(), mRail).getMenu();
        sidebar.fillAddMenu(menu);
        return String.valueOf(
                menu.findItem(SidebarSpaces.AddAction.NEW_TAB.ordinal()).getTitle());
    }

    @Test
    public void incognitoTabsTakeChromiumsColoursWithNoTint() {
        SidebarSpaces sidebar = decorate();
        sidebar.show(List.of(new Space("a", "Personal", "🏠", 222, "Default")), "a");
        sidebar.setIncognito(true);
        SidebarSpaces.railRepainted(mRail, Color.DKGRAY);
        assertEquals(Color.DKGRAY, ((ColorDrawable) mRail.getBackground()).getColor());
        // The window around the page follows the rail.
        assertEquals(Color.DKGRAY, sidebar.color());
        // Its text and icons are light on it.
        assertEquals(
                SidebarRows.INCOGNITO_FOREGROUND, sidebar.headerForTesting().getCurrentTextColor());
        assertEquals(
                SidebarRows.INCOGNITO_FOREGROUND,
                sidebar.rowsForTesting().addressColorForTesting());
        int regularText = sidebar.tabsHeadingForTesting().getCurrentTextColor();
        assertEquals(
                SidebarRows.INCOGNITO_FOREGROUND,
                sidebar.pinnedHeadingForTesting().getCurrentTextColor());
        sidebar.setIncognito(false);
        assertEquals(
                SidebarSpaces.washed(Color.DKGRAY, 0xff3366cc),
                ((ColorDrawable) mRail.getBackground()).getColor());
        assertTrue(
                sidebar.headerForTesting().getCurrentTextColor()
                        != SidebarRows.INCOGNITO_FOREGROUND);
        assertTrue(regularText == SidebarRows.INCOGNITO_FOREGROUND);
        assertTrue(
                sidebar.tabsHeadingForTesting().getCurrentTextColor()
                        != SidebarRows.INCOGNITO_FOREGROUND);
        assertTrue(
                sidebar.pinnedHeadingForTesting().getCurrentTextColor()
                        != SidebarRows.INCOGNITO_FOREGROUND);
    }

    @Test
    public void plusWithoutAShellDoesNothing() {
        SidebarSpaces sidebar = decorate();
        for (SidebarSpaces.AddAction action : SidebarSpaces.AddAction.values()) {
            sidebar.add(action);
        }
    }

    @Test
    public void theSidebarTakesASubtleTintOfTheShownSpace() {
        mRail.setBackgroundColor(Color.WHITE);
        SidebarSpaces sidebar = decorate();
        sidebar.show(List.of(new Space("a", "Personal", "🏠", 222, "Default")), "a");
        int washed = ((ColorDrawable) mRail.getBackground()).getColor();
        assertEquals(SidebarSpaces.washed(Color.WHITE, 0xff3366cc), washed);
        // A tint, not the colour: mostly the rail's own white.
        assertTrue(Color.red(washed) > 0xe0);
        assertTrue(Color.red(washed) < 0xff);
    }

    @Test
    public void theWindowAroundThePageTakesTheSidebarsColour() {
        mRail.setBackgroundColor(Color.WHITE);
        SidebarSpaces sidebar = decorate();
        // The sidebar shows its spaces before the window frames the page.
        sidebar.show(List.of(new Space("a", "Personal", "🏠", 222, "Default")), "a");
        PageFrame.attach(
                mActivity,
                org.mockito.Mockito.mock(
                        org.chromium.chrome.browser.browser_controls.TopControlsStacker.class),
                org.mockito.Mockito.mock(
                        org.chromium.chrome.browser.browser_controls.BottomControlsStacker.class));
        int rail = ((ColorDrawable) mRail.getBackground()).getColor();
        assertEquals(rail, PageFrame.colorOf(mActivity));
        assertTrue(rail != Color.WHITE);
    }

    @Test
    public void anotherSpacesColourRedrawsTheWindowAroundThePage() {
        SidebarSpaces sidebar = decorate();
        PageFrame frame =
                PageFrame.attach(
                        mActivity,
                        org.mockito.Mockito.mock(
                                org.chromium.chrome.browser.browser_controls.TopControlsStacker
                                        .class),
                        org.mockito.Mockito.mock(
                                org.chromium.chrome.browser.browser_controls.BottomControlsStacker
                                        .class));
        frame.setActive(true);
        // Work's colour is its own.
        doReturn(0xffcc6633).when(mStore).tint(30);
        int[] changes = {0};
        frame.setOnChange(() -> changes[0]++);
        List<Space> spaces =
                List.of(
                        new Space("a", "Personal", "🏠", 222, "Default"),
                        new Space("b", "Work", "💼", 30, "Default"));
        sidebar.show(spaces, "a");
        assertEquals(1, changes[0]);
        // The same space again: nothing to draw.
        sidebar.show(spaces, "a");
        assertEquals(1, changes[0]);
        sidebar.show(spaces, "b");
        assertEquals(2, changes[0]);
        int rail = ((ColorDrawable) mRail.getBackground()).getColor();
        assertEquals(rail, PageFrame.colorOf(mActivity));
    }

    @Test
    public void aSpaceOutsideTheDefaultProfileHasTheProfileBadge() {
        SidebarSpaces sidebar = decorate();
        sidebar.show(List.of(new Space("c", "Clients", "📁", 30, "Profile 1")), "c");
        assertEquals("📁  Clients   🔒 Work", sidebar.headerForTesting().getText().toString());
        assertEquals(
                "🏠  Personal",
                SidebarSpaces.headerText(new Space("a", "Personal", "🏠", 222, "Default")));
    }

    @Test
    public void theHeaderNamesTheShownSpaceAndEachSpaceHasADot() {
        SidebarSpaces sidebar = decorate();
        sidebar.show(
                List.of(
                        new Space("a", "Personal", "🏠", 222, "Default"),
                        new Space("b", "Work", "💼", 30, "Default")),
                "b");
        assertEquals("💼  Work", sidebar.headerForTesting().getText().toString());
        LinearLayout dots = sidebar.dotsForTesting();
        assertEquals(2, dots.getChildCount());
        assertEquals("🏠", ((TextView) dots.getChildAt(0)).getText().toString());
        assertNull(dots.getChildAt(0).getBackground());
        // The shown space's dot sits on its colour.
        assertNotNull(dots.getChildAt(1).getBackground());
        // Showing again replaces the dots.
        sidebar.show(List.of(new Space("a", "Personal", "🏠", 222, "Default")), "a");
        assertEquals(1, dots.getChildCount());
        assertEquals("🏠  Personal", sidebar.headerForTesting().getText().toString());
    }
}
