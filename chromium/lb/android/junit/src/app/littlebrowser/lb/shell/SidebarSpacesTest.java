// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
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
 * space in the header, "+ New Tab" above today's tabs, the spaces and ＋ in the footer.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class SidebarSpacesTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private SpaceStore.Natives mStore;
    @Mock private Profiles.Natives mProfiles;

    private Activity mActivity;

    // Chromium's rail, as vertical_tab_layout.xml makes it.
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

        mRail = new ConstraintLayout(mActivity);
        mHeader = new LinearLayout(mActivity);
        mCollapse = new View(mActivity);
        mSpacer = new View(mActivity);
        mSearch = new View(mActivity);
        mHeader.addView(mCollapse, new LinearLayout.LayoutParams(40, 40));
        mHeader.addView(mSpacer, new LinearLayout.LayoutParams(0, 10, /* weight= */ 1));
        mHeader.addView(mSearch, new LinearLayout.LayoutParams(40, 40));
        mRail.addView(mHeader);
        mSeparator = new View(mActivity);
        mSeparator.setId(View.generateViewId());
        mRail.addView(mSeparator);
        mTabList = new View(mActivity);
        mTabList.setId(View.generateViewId());
        mRail.addView(
                mTabList,
                new ConstraintLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        mFooter = new LinearLayout(mActivity);
        mFooter.setId(View.generateViewId());
        mNewTab = new View(mActivity);
        mFooter.addView(
                mNewTab, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 40));
        mRail.addView(mFooter);
        mActivity.setContentView(mRail);
    }

    private SidebarSpaces decorate() {
        SidebarSpaces.decorate(
                mRail, mHeader, mFooter, mCollapse, mSpacer, mSearch, mNewTab, mSeparator,
                mTabList);
        SidebarSpaces sidebar = SidebarSpaces.of(mActivity);
        assertNotNull(sidebar);
        return sidebar;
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
        // The title row starts with Chromium's sidebar toggle.
        assertSame(mCollapse, rows.titleRow().getChildAt(0));
        // Chromium's spacer and tab search have no place in it.
        assertEquals(View.GONE, mSpacer.getVisibility());
        assertEquals(View.GONE, mSearch.getVisibility());
    }

    @Test
    public void newTabIsARowAboveTodaysTabsWhichRunDownToTheFooter() {
        SidebarSpaces sidebar = decorate();
        TextView row = sidebar.newTabRowForTesting();
        assertSame(mRail, row.getParent());
        assertEquals("New Tab", row.getText().toString());
        ConstraintLayout.LayoutParams rowParams =
                (ConstraintLayout.LayoutParams) row.getLayoutParams();
        // After the pinned tabs' divider, which shows only when there are pinned tabs.
        assertEquals(mSeparator.getId(), rowParams.topToBottom);
        ConstraintLayout.LayoutParams list =
                (ConstraintLayout.LayoutParams) mTabList.getLayoutParams();
        assertEquals(row.getId(), list.topToBottom);
        // Today's tabs fill the room down to the footer, which stays at the bottom.
        assertEquals(0, list.height);
        assertEquals(mFooter.getId(), list.bottomToTop);
        ConstraintLayout.LayoutParams footer =
                (ConstraintLayout.LayoutParams) mFooter.getLayoutParams();
        assertEquals(ConstraintLayout.LayoutParams.PARENT_ID, footer.bottomToBottom);
    }

    @Test
    public void theFooterHasTheSpacesThenPlusInTheCorner() {
        SidebarSpaces sidebar = decorate();
        assertEquals(LinearLayout.HORIZONTAL, mFooter.getOrientation());
        assertSame(sidebar.dotsForTesting().getParent(), mFooter.getChildAt(0));
        View plus = mFooter.getChildAt(mFooter.getChildCount() - 1);
        assertEquals(
                mActivity.getString(R.string.lb_sidebar_add), plus.getContentDescription());
        // Chromium's new tab button gives way to "+ New Tab" and ＋.
        assertEquals(View.GONE, mNewTab.getVisibility());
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
        int regularText = sidebar.newTabRowForTesting().getCurrentTextColor();
        sidebar.setIncognito(false);
        assertEquals(
                SidebarSpaces.washed(Color.DKGRAY, 0xff3366cc),
                ((ColorDrawable) mRail.getBackground()).getColor());
        assertTrue(
                sidebar.headerForTesting().getCurrentTextColor()
                        != SidebarRows.INCOGNITO_FOREGROUND);
        assertTrue(regularText == SidebarRows.INCOGNITO_FOREGROUND);
        assertTrue(
                sidebar.newTabRowForTesting().getCurrentTextColor()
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
