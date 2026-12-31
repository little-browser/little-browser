// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyString;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.TextView;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;
import org.robolectric.shadows.ShadowLooper;

import androidx.recyclerview.widget.GridLayoutManager;
import androidx.recyclerview.widget.ItemTouchHelper;
import androidx.recyclerview.widget.LinearLayoutManager;
import androidx.recyclerview.widget.RecyclerView;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabObscuringHandler;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabModelSelector;

import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;
import app.littlebrowser.lb.tabs.PinnedGroups;
import app.littlebrowser.lb.tabs.TabNames;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.TimeUnit;

/** The all-tabs view covers the window while shown, and leaves no trace once dismissed. */
@RunWith(BaseRobolectricTestRunner.class)
public class AllTabsViewTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private LbPhoneShell mShell;
    @Mock private TabModelSelector mSelector;
    @Mock private TabModel mIncognito;
    @Mock private PinnedGroups.Natives mPinnedGroups;
    @Mock private TabNames.Natives mTabNames;
    @Mock private SpaceStore.Natives mStore;

    private Activity mActivity;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        PinnedGroups.setNativesForTesting(mPinnedGroups);
        TabNames.setNativesForTesting(mTabNames);
        SpaceStore.setNativesForTesting(mStore);
        doReturn(new int[0]).when(mPinnedGroups).rows(any(), any(), any(), any());
        // A tab without a name or link shows its page title, as lb-core's rule does.
        doAnswer(call -> call.getArgument(4))
                .when(mTabNames)
                .titleToShow(any(), any(), anyBoolean(), any(), any(), anyBoolean());
        doReturn(mSelector).when(mShell).selector();
        doReturn(mIncognito).when(mSelector).getModel(true);
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new Space("a", "Personal", "🏠", 220, "Default"),
                                        new Space("b", "Work", "💼", 30, "Default"))))
                .when(mShell)
                .spaces();
        doReturn("a").when(mShell).currentSpaceId();
        doReturn(new ArrayList<>(Arrays.asList(new TabInfo(1, "https://a/", "A", false))))
                .when(mShell)
                .snapshot();
        doReturn(new ArrayList<TabInfo>()).when(mShell).tabsOfSpace("b");
    }

    // A tab's row and card each have ✕, which closes it as its menu's Close does.
    @Test
    public void rowsAndCardsCloseTheirTab() {
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(7, "https://p.example/", "P", true),
                                        new TabInfo(8, "https://a.example/", "A", false))))
                .when(mShell)
                .snapshot();
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        // "Pinned", P's row, "Tabs", A's card.
        View row = bind(pageAdapter(view, 0), 1);
        TextView rowClose = (TextView) row.findViewWithTag("close");
        assertEquals("✕", rowClose.getText().toString());
        rowClose.performClick();
        verify(mShell).closeFromHome(7, false);
        View card = bind(pageAdapter(view, 0), 3);
        card.findViewWithTag("close").performClick();
        verify(mShell).closeFromHome(8, false);
        view.dismiss();
    }

    // A card's ✕ is in its top end corner, over the preview and not faded with a sleeping tab's;
    // the caption under the preview has the icon and the title alone.
    @Test
    public void aCardsCloseIsInItsTopCorner() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        ViewGroup card = (ViewGroup) bind(pageAdapter(view, 0), 2);
        assertCloseInTopCorner(card, "✕");
        view.dismiss();
    }

    @Test
    public void aSleepingPinnedCardsRemoveIsInItsTopCorner() {
        TabInfo asleep = new TabInfo(7, "https://p.example/", "P", true);
        asleep.asleep = true;
        doReturn(new ArrayList<>(Arrays.asList(asleep))).when(mShell).snapshot();
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        // The Pinned section's switch: cards.
        ((ViewGroup) bind(pageAdapter(view, 0), 0)).getChildAt(1).performClick();
        ViewGroup card = (ViewGroup) bind(pageAdapter(view, 0), 1);
        assertCloseInTopCorner(card, "−");
        View preview = ((ViewGroup) card.getChildAt(0)).getChildAt(0);
        assertEquals(AllTabsView.FADED, preview.getAlpha(), 0);
        view.dismiss();
    }

    // In a right-to-left language rows and cards are mirrored, with the wide side of the padding on
    // the right.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "ar-ldrtl")
    public void rowsAndCardsAreMirroredRightToLeft() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        // As Chromium's manifest says; the tests' own doesn't.
        mActivity.getApplicationInfo().flags |=
                android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL;
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        ViewGroup card = (ViewGroup) bind(pageAdapter(view, 0), 2);
        View title = card.findViewWithTag("title");
        View host = card.getChildAt(card.getChildCount() - 1);
        for (View padded : new View[] {title, host}) {
            padded.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
            assertTrue(padded.getPaddingRight() > padded.getPaddingLeft());
        }
        view.dismiss();
    }

    private void assertCloseInTopCorner(ViewGroup card, String label) {
        ViewGroup top = (ViewGroup) card.getChildAt(0);
        TextView close = (TextView) card.findViewWithTag("close");
        assertEquals(label, close.getText().toString());
        assertEquals(top, close.getParent());
        assertEquals(1f, close.getAlpha(), 0);
        assertEquals(1f, top.getAlpha(), 0);
        android.widget.FrameLayout.LayoutParams place =
                (android.widget.FrameLayout.LayoutParams) close.getLayoutParams();
        assertEquals(android.view.Gravity.TOP | android.view.Gravity.END, place.gravity);
        // Drawn above the preview, and laid out against the card's top right.
        assertEquals(top.getChildCount() - 1, top.indexOfChild(close));
        card.measure(
                View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED));
        card.layout(0, 0, card.getMeasuredWidth(), card.getMeasuredHeight());
        assertEquals(400, close.getRight());
        assertEquals(0, close.getTop());
        // Its press shows, as round as the disc under it: one background, whose changes redraw it.
        assertNull(close.getForeground());
        android.graphics.drawable.RippleDrawable ripple =
                (android.graphics.drawable.RippleDrawable) close.getBackground();
        assertSame(close, ripple.getCallback());
        ripple.setBounds(0, 0, 40, 40);
        SpaceButton.DiscDrawable disc = (SpaceButton.DiscDrawable) ripple.getDrawable(0);
        assertEquals(new android.graphics.Rect(7, 7, 33, 33), disc.disc());
        // The whole button is for the sign, which stays centred at any font size.
        assertEquals(0, close.getPaddingLeft());
        assertEquals(0, close.getPaddingTop());
        assertEquals(0, close.getPaddingRight());
        assertEquals(0, close.getPaddingBottom());
        assertNull(card.getChildAt(1).findViewWithTag("close"));
    }

    // A row's and a card's surface and title take home's colours for the theme, so a title reads
    // on its surface in dark mode too.
    @Test
    public void rowsAndCardsAreLightInTheLightTheme() {
        assertRowsAndCardsIn(HomeColors.LIGHT);
    }

    @Test
    @org.robolectric.annotation.Config(qualifiers = "night")
    public void rowsAndCardsAreDarkInDarkMode() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        assertRowsAndCardsIn(HomeColors.NIGHT);
    }

    private void assertRowsAndCardsIn(HomeColors colors) {
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(7, "https://p.example/", "P", true),
                                        new TabInfo(8, "https://a.example/", "A", false))))
                .when(mShell)
                .snapshot();
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        // "Pinned", P's row, "Tabs", A's card.
        for (int position : new int[] {1, 3}) {
            View tab = bind(pageAdapter(view, 0), position);
            assertEquals(
                    colors.surface,
                    ((GradientDrawable) tab.getBackground()).getColor().getDefaultColor());
            assertEquals(
                    colors.ink(0xff),
                    ((TextView) tab.findViewWithTag("title")).getCurrentTextColor());
        }
        view.dismiss();
    }

    // A group's header collapses it on a tap and gives its menu when held; a line follows the
    // group, before the loose tab after it.
    @Test
    public void aGroupsHeaderHeldGivesItsMenu() {
        TabInfo grouped = new TabInfo(7, "https://g.example/", "G", false);
        grouped.groupId = "g";
        TabInfo loose = new TabInfo(8, "https://a.example/", "A", false);
        doReturn(new ArrayList<>(Arrays.asList(grouped, loose))).when(mShell).snapshot();
        doReturn(true).when(mShell).showGroupMenu(any(), any(), any());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        // "Pinned" (empty), "Tabs", the group's header, its card, the line, A's card.
        View header = bind(pageAdapter(view, 0), 2);
        header.performClick();
        verify(mShell).toggleGroup(grouped);
        header.performLongClick();
        verify(mShell).showGroupMenu(eq(header), eq(grouped), any());
        assertNotNull(bind(pageAdapter(view, 0), 4).findViewWithTag("divider"));
        view.dismiss();
    }

    // A sleeping pinned tab's ✕ is −, Remove; it and its title are faded.
    @Test
    public void aSleepingPinnedTabsCloseIsRemove() {
        TabInfo asleep = new TabInfo(7, "https://p.example/", "P", true);
        asleep.asleep = true;
        doReturn(new ArrayList<>(Arrays.asList(asleep))).when(mShell).snapshot();
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        ViewGroup row = (ViewGroup) bind(pageAdapter(view, 0), 1);
        TextView close = (TextView) row.findViewWithTag("close");
        assertEquals("−", close.getText().toString());
        assertEquals("Remove P", close.getContentDescription());
        assertEquals(AllTabsView.FADED, row.getChildAt(1).getAlpha(), 0);
        view.dismiss();
    }

    // Another space's page has the same ✕ as the shown space's, for a tab that is only saved too:
    // it says which space, and where the tab was listed there.
    @Test
    public void anotherSpacesTabsCloseThere() {
        TabInfo pin = new TabInfo(-1, "https://p.example/", "P", true);
        pin.asleep = true;
        TabInfo saved = new TabInfo(-1, "https://w.example/", "W", false);
        saved.asleep = true;
        doReturn(new ArrayList<>(Arrays.asList(pin, saved))).when(mShell).tabsOfSpace("b");
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        // "Pinned", P's row, "Tabs", W's card.
        TextView remove = (TextView) bind(pageAdapter(view, 1), 1).findViewWithTag("close");
        assertEquals("−", remove.getText().toString());
        remove.performClick();
        verify(mShell).closeInSpace("b", 0, pin);
        ViewGroup card = (ViewGroup) bind(pageAdapter(view, 1), 3);
        assertCloseInTopCorner(card, "✕");
        card.findViewWithTag("close").performClick();
        verify(mShell).closeInSpace("b", 1, saved);
        verify(mShell, never()).closeFromHome(org.mockito.ArgumentMatchers.anyInt(), anyBoolean());
        view.dismiss();
    }

    // Each row's and card's icon is the site's initial on a tile until its favicon comes.
    @Test
    @SuppressWarnings("unchecked")
    public void aTabsIconIsItsSitesInitialThenItsFavicon() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        ViewGroup card = (ViewGroup) bind(pageAdapter(view, 0), 2);
        ViewGroup caption = (ViewGroup) card.getChildAt(1);
        ImageView icon = (ImageView) caption.getChildAt(0);
        assertEquals("A", ((AllTabsView.LetterTile) icon.getDrawable()).letter());
        org.mockito.ArgumentCaptor<org.chromium.base.Callback<android.graphics.Bitmap>> got =
                org.mockito.ArgumentCaptor.forClass(org.chromium.base.Callback.class);
        verify(mShell)
                .loadFavicon(
                        org.mockito.ArgumentMatchers.eq("https://a/"),
                        org.mockito.ArgumentMatchers.anyInt(),
                        org.mockito.ArgumentMatchers.eq(false),
                        got.capture());
        android.graphics.Bitmap favicon =
                android.graphics.Bitmap.createBitmap(4, 4, android.graphics.Bitmap.Config.ARGB_8888);
        got.getValue().onResult(favicon);
        assertTrue(icon.getDrawable() instanceof android.graphics.drawable.BitmapDrawable);
        view.dismiss();
    }

    // A space with no tabs says so under its two empty headings, with its icon, and a button for
    // a new tab in it.
    @Test
    public void anEmptySpaceSaysSoAndOffersANewTab() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        ViewGroup empty = (ViewGroup) bind(pageAdapter(view, 1), 2);
        TextView icon = empty.findViewWithTag("emptyIcon");
        assertEquals("💼", icon.getText().toString());
        assertEquals(android.view.Gravity.CENTER, icon.getGravity() & android.view.Gravity.CENTER);
        assertEquals(
                mActivity.getString(R.string.lb_no_tabs_in, "Work"),
                ((TextView) empty.findViewWithTag("emptyText")).getText().toString());
        assertNull(empty.findViewWithTag("emptyHeading"));
        Button add = (Button) empty.findViewWithTag("emptyAdd");
        // New tab is in the accent colour.
        assertEquals(
                view.accentForTesting(),
                ((GradientDrawable) add.getBackground()).getColor().getDefaultColor());
        assertEquals(
                "＋  " + mActivity.getString(R.string.lb_new_tab), add.getText().toString());
        add.performClick();
        // It does what ＋ does: the search for a new tab in that space.
        verify(mShell).searchForNewTab("b");
        view.dismiss();
    }

    // With no incognito tabs, their page says nothing there is saved, and offers one.
    @Test
    public void noIncognitoTabsSaysNothingIsSaved() {
        doReturn(0).when(mIncognito).getCount();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false, /* incognito= */ true);
        ViewGroup empty = (ViewGroup) bind(pageAdapter(view, 0), 0);
        // Its heading stays, over 🕶 and the words; ＋ takes incognito's purple.
        TextView heading = empty.findViewWithTag("emptyHeading");
        assertEquals(mActivity.getString(R.string.lb_incognito_tabs), heading.getText().toString());
        // Light on the dark page.
        assertEquals(0xFFEEEEEE, heading.getCurrentTextColor());
        assertEquals("🕶", ((TextView) empty.findViewWithTag("emptyIcon")).getText().toString());
        assertEquals(
                mActivity.getString(R.string.lb_incognito_empty),
                ((TextView) empty.findViewWithTag("emptyText")).getText().toString());
        assertEquals(AllTabsView.INCOGNITO_TINT, view.addColourForTesting());
        empty.findViewWithTag("emptyAdd").performClick();
        verify(mShell).openNewTab(true);
        view.dismiss();
    }

    // Back: over a page home goes; on a new tab's home the new tab closes (the shell shows the tab
    // before); as the only tab, Back goes on to Chromium.
    @Test
    public void backOnHome() {
        androidx.activity.ComponentActivity activity =
                Robolectric.buildActivity(androidx.activity.ComponentActivity.class).setup().get();
        int[] chromiums = new int[1];
        activity.getOnBackPressedDispatcher()
                .addCallback(
                        new androidx.activity.OnBackPressedCallback(true) {
                            @Override
                            public void handleOnBackPressed() {
                                chromiums[0]++;
                            }
                        });
        AllTabsView overPage = new AllTabsView(activity, mShell);
        overPage.show(/* forNewTab= */ false);
        activity.getOnBackPressedDispatcher().onBackPressed();
        assertFalse(overPage.isShown());

        AllTabsView forNewTab = new AllTabsView(activity, mShell);
        forNewTab.show(/* forNewTab= */ true);
        doReturn(1).when(mShell).otherRegularTabs();
        activity.getOnBackPressedDispatcher().onBackPressed();
        verify(mShell).leaveNewTab();
        assertEquals(0, chromiums[0]);

        doReturn(0).when(mShell).otherRegularTabs();
        activity.getOnBackPressedDispatcher().onBackPressed();
        assertEquals(1, chromiums[0]);
        forNewTab.dismiss();

        // While a search is up over home, Back is the search's (Cancel too): home stays, and is
        // back when the search goes.
        AllTabsView typedOver = new AllTabsView(activity, mShell);
        typedOver.show(/* forNewTab= */ false);
        typedOver.setTyping(true);
        activity.getOnBackPressedDispatcher().onBackPressed();
        assertEquals(2, chromiums[0]);
        assertTrue(typedOver.isShown());
        typedOver.setTyping(false);
        assertEquals(View.VISIBLE, typedOver.viewForTesting().getVisibility());
        typedOver.dismiss();
    }

    @Test
    public void aCardWithoutAPreviewShowsItsSitesInitial() {
        assertEquals("G", AllTabsView.previewInitial("github.com", "Repo"));
        assertEquals("E", AllTabsView.previewInitial("www.example.com", ""));
        // No site (a browser page): the title's, and with neither, none.
        assertEquals("S", AllTabsView.previewInitial("", " settings"));
        assertEquals("", AllTabsView.previewInitial("", ""));
    }

    @Test
    public void showCoversTheWindowAndDismissRemovesIt() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        FrameLayout root = view.viewForTesting();
        assertNotNull(root);
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        assertSame(content, root.getParent());
        view.dismiss();
        assertNull(view.viewForTesting());
        assertNull(root.getParent());
        verify(mShell).onAllTabsDismissed();
    }

    // A blank new tab's home is its own: it says so while shown.
    @Test
    public void homeForANewTabSaysSo() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ true);
        assertTrue(view.isForNewTab());
        view.show(/* forNewTab= */ false);
        assertFalse(view.isForNewTab());
        view.dismiss();
        assertFalse(view.isForNewTab());
    }

    // Docked to the bar, home ends above it and has no Done (Back, a tab or the bar leave it);
    // with no bar laid out it takes the whole screen and keeps Done.
    @Test
    public void homeDocksAboveTheBar() {
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(false);
        Button done = footerButton(view, 1);
        assertEquals(View.VISIBLE, done.getVisibility());
        view.dismiss();

        content.layout(0, 0, 400, 800);
        doReturn(new int[] {744, 800}).when(mShell).barEdgesIn(content);
        view = new AllTabsView(mActivity, mShell);
        view.show(false);
        FrameLayout.LayoutParams params =
                (FrameLayout.LayoutParams) view.viewForTesting().getLayoutParams();
        assertEquals(56, params.bottomMargin);
        assertEquals(0, params.topMargin);
        assertEquals(View.GONE, footerButton(view, 1).getVisibility());
        // The bar slid up (the keyboard was up) and back, which lays nothing out: home follows it
        // before the next frame.
        doReturn(new int[] {700, 756}).when(mShell).barEdgesIn(content);
        content.getViewTreeObserver().dispatchOnPreDraw();
        assertEquals(100, params.bottomMargin);
        doReturn(new int[] {744, 800}).when(mShell).barEdgesIn(content);
        content.getViewTreeObserver().dispatchOnPreDraw();
        assertEquals(56, params.bottomMargin);
        // Typing in the bar's address puts it out of the way.
        view.setTyping(true);
        assertEquals(View.GONE, view.viewForTesting().getVisibility());
        view.setTyping(false);
        assertEquals(View.VISIBLE, view.viewForTesting().getVisibility());
        // A bottom sheet (the spaces sheet) opens over it: it stays.
        view.setSheetOpen(true);
        assertEquals(View.VISIBLE, view.viewForTesting().getVisibility());
        view.setSheetOpen(false);
        view.dismiss();
    }

    // Home goes just under Chromium's bottom sheets, so the spaces sheet or a Peek opens over it,
    // and docks to the bar in their parent; it leaves with dismiss.
    @Test
    public void homeGoesUnderTheBottomSheets() {
        FrameLayout window = new FrameLayout(mActivity);
        View page = new View(mActivity);
        View sheets = new FrameLayout(mActivity);
        window.addView(page);
        window.addView(sheets);
        ((ViewGroup) mActivity.findViewById(android.R.id.content)).addView(window);
        doReturn(sheets).when(mShell).sheetContainer();
        window.layout(0, 0, 400, 800);
        doReturn(new int[] {744, 800}).when(mShell).barEdgesIn(window);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        FrameLayout root = view.viewForTesting();
        assertSame(window, root.getParent());
        assertEquals(1, window.indexOfChild(root));
        assertEquals(2, window.indexOfChild(sheets));
        assertEquals(56, ((ViewGroup.MarginLayoutParams) root.getLayoutParams()).bottomMargin);
        view.dismiss();
        assertNull(root.getParent());
        assertEquals(2, window.getChildCount());
    }

    /** The footer's button {@code fromEnd} from its end (1: Done, 2: ＋). */
    private static Button footerButton(AllTabsView view, int fromEnd) {
        ViewGroup footer = view.footerForTesting();
        return (Button) footer.getChildAt(footer.getChildCount() - fromEnd);
    }

    // The tabs take the whole of home: the pager alone in its column, the footer floating over
    // them at the bottom end, with no strip of its own.
    @Test
    public void nothingIsAboveOrBelowTheTabs() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        ViewGroup column = (ViewGroup) view.viewForTesting().getChildAt(0);
        assertEquals(1, column.getChildCount());
        assertTrue(column.getChildAt(0) instanceof RecyclerView);
        FrameLayout.LayoutParams footer =
                (FrameLayout.LayoutParams) view.footerForTesting().getLayoutParams();
        assertEquals(android.view.Gravity.BOTTOM | android.view.Gravity.END, footer.gravity);
        assertEquals(view.viewForTesting(), view.footerForTesting().getParent());
        view.dismiss();
    }

    // ＋ is a floating button: a rounded square filled with the space's colour, a white ＋.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "mdpi")
    public void addIsAFloatingButton() {
        doReturn(0xFF112233).when(mStore).tint(220);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        Button add = footerButton(view, 2);
        assertEquals(56, add.getLayoutParams().width);
        assertEquals(56, add.getLayoutParams().height);
        assertEquals(Color.WHITE, add.getCurrentTextColor());
        assertEquals(18f, ((GradientDrawable) add.getBackground()).getCornerRadius(), 0);
        assertTrue(add.getElevation() > 0);
        view.dismiss();
    }

    // Done is filled with Little Blue's accent; ＋ is in the colour of the space in view.
    @Test
    public void theFooterIsInTheAccent() {
        doReturn(0xFF112233).when(mStore).tint(220);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        assertEquals(0xFF245BDB, view.accentForTesting());
        Button done = footerButton(view, 1);
        assertEquals(mActivity.getString(R.string.lb_done), done.getText().toString());
        assertEquals(
                0xFF245BDB, ((GradientDrawable) done.getBackground()).getColor().getDefaultColor());
        assertEquals(0xFF112233, view.addColourForTesting());
        view.dismiss();
    }

    // ＋ follows the page in view: the shown space's colour, then the other's once paged to.
    @Test
    public void addIsInTheColourOfTheSpaceInView() {
        doReturn(0xFF112233).when(mStore).tint(220);
        doReturn(0xFF445566).when(mStore).tint(30);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        layOut(view);
        assertEquals(0xFF112233, view.addColourForTesting());
        pager(view).scrollToPosition(1);
        layOut(view);
        view.refresh();
        layOut(view);
        assertEquals(0xFF445566, view.addColourForTesting());
        view.dismiss();
    }

    // ＋ searches for a new tab in the space in view, made only once something is picked.
    @Test
    public void addSearchesForANewTabInTheSpaceInView() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        layOut(view);
        footerButton(view, 2).performClick();
        verify(mShell).searchForNewTab("a");
        verify(mShell, never()).openNewTab(org.mockito.ArgumentMatchers.anyBoolean());
        view.dismiss();
    }

    // ＋ is spoken as what it makes, on a home that shows one kind of page and then the other.
    @Test
    public void addSaysWhichKindOfTabItMakes() {
        doReturn(1).when(mIncognito).getCount();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        View add = footerButton(view, 2);
        assertEquals("New tab", String.valueOf(add.getContentDescription()));
        view.show(/* forNewTab= */ false, /* incognito= */ true);
        assertEquals("New incognito tab", String.valueOf(add.getContentDescription()));
        view.show(/* forNewTab= */ false, /* incognito= */ false);
        assertEquals("New tab", String.valueOf(add.getContentDescription()));
        view.dismiss();
    }

    // Incognito's ＋ opens an incognito tab at once.
    @Test
    public void incognitosAddOpensAnIncognitoTab() {
        doReturn(1).when(mIncognito).getCount();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false, /* incognito= */ true);
        footerButton(view, 2).performClick();
        verify(mShell).openNewTab(true);
        verify(mShell, never()).searchForNewTab(anyString());
        view.dismiss();
    }

    // The shell lays the bar's buttons out for home (address, count, ⌃) when told of the address,
    // so home is shown by then.
    @Test
    public void homeIsShownWhenItTellsTheShellOfTheAddress() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        boolean[] shown = new boolean[1];
        org.mockito.Mockito.doAnswer(
                        call -> {
                            shown[0] = view.isShown();
                            return null;
                        })
                .when(mShell)
                .setAddressBlank(true);
        view.show(/* forNewTab= */ false);
        assertTrue(shown[0]);
        view.dismiss();
    }

    // Home for a new tab hides Chromium's new tab page under it, again as the search starts (a new
    // window makes the page after home shows); home over a page leaves the page alone, and home
    // going shows the new tab page again.
    @Test
    public void aNewTabsHomeHidesChromiumsNewTabPage() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ true);
        verify(mShell, org.mockito.Mockito.atLeastOnce()).setNewTabPageHidden(true);
        org.mockito.Mockito.clearInvocations(mShell);
        view.setTyping(true);
        verify(mShell).setNewTabPageHidden(true);
        view.setTyping(false);
        view.show(/* forNewTab= */ false);
        org.mockito.Mockito.clearInvocations(mShell);
        view.setTyping(true);
        verify(mShell, never()).setNewTabPageHidden(true);
        view.setTyping(false);
        view.dismiss();
        verify(mShell).setNewTabPageHidden(false);
    }

    // The bar's space button follows the page in view; home going gives it back to the window's.
    @Test
    public void theBarsSpaceIsThePageInViews() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle();
        org.mockito.ArgumentCaptor<Space> shown = org.mockito.ArgumentCaptor.forClass(Space.class);
        verify(mShell, org.mockito.Mockito.atLeastOnce()).showOnBar(shown.capture());
        assertEquals("a", shown.getValue().id);
        view.dismiss();
        verify(mShell).showOnBar(null);
    }

    // A search left over home over a page: once Chromium has put the page's address back, home
    // blanks it again.
    @Test
    public void leavingASearchBlanksTheAddressAgain() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        verify(mShell, org.mockito.Mockito.times(1)).setAddressBlank(true);
        view.setTyping(true);
        view.setTyping(false);
        verify(mShell, org.mockito.Mockito.times(1)).setAddressBlank(true);
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle();
        verify(mShell, org.mockito.Mockito.times(2)).setAddressBlank(true);
        view.dismiss();
    }

    // Over a page of the regular tabs the address is blank, and comes back when home goes; a new
    // tab's home leaves it.
    @Test
    public void homeOverAPageBlanksTheAddress() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        verify(mShell).setAddressBlank(true);
        view.dismiss();
        verify(mShell).setAddressBlank(false);
        AllTabsView forNewTab = new AllTabsView(mActivity, mShell);
        forNewTab.show(/* forNewTab= */ true);
        verify(mShell, org.mockito.Mockito.times(2)).setAddressBlank(false);
        forNewTab.dismiss();
    }

    // Holding a tab drags it (a heading doesn't move); where it lands goes to the shell.
    @Test
    public void draggingATabMovesItWhereItLands() {
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(1, "https://a/", "A", false),
                                        new TabInfo(2, "https://b/", "B", false))))
                .when(mShell)
                .snapshot();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        layOut(view);
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        // "Pinned", "Tabs", A, B.
        RecyclerView.ViewHolder pinned = page.findViewHolderForAdapterPosition(0);
        RecyclerView.ViewHolder label = page.findViewHolderForAdapterPosition(1);
        RecyclerView.ViewHolder a = page.findViewHolderForAdapterPosition(2);
        RecyclerView.ViewHolder b = page.findViewHolderForAdapterPosition(3);
        AllTabsView.DragTabs drag = view.new DragTabs();
        assertEquals(0, drag.getMovementFlags(page, pinned));
        assertEquals(0, drag.getMovementFlags(page, label));
        assertTrue(drag.getMovementFlags(page, a) != 0);
        // Nothing goes above the first heading.
        assertFalse(drag.onMove(page, a, pinned));
        drag.onSelectedChanged(b, ItemTouchHelper.ACTION_STATE_DRAG);
        assertTrue(drag.onMove(page, b, a));
        drag.clearView(page, b);
        verify(mShell).dropTab(2, false, Tab.INVALID_TAB_ID);
        view.dismiss();
    }

    // A card held up between the headings (into the empty Pinned section) keeps its half width,
    // and "Tabs" below it keeps the whole row: the grid sizes what the drag has moved.
    @Test
    public void aCardHeldBetweenTheHeadingsKeepsItsSize() {
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(1, "https://a/", "A", false),
                                        new TabInfo(2, "https://b/", "B", false))))
                .when(mShell)
                .snapshot();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        layOut(view);
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        GridLayoutManager grid = (GridLayoutManager) page.getLayoutManager();
        // "Pinned", "Tabs", A, B: the tabs as cards.
        assertEquals(1, grid.getSpanSizeLookup().getSpanSize(2));
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView.ViewHolder label = page.findViewHolderForAdapterPosition(1);
        RecyclerView.ViewHolder a = page.findViewHolderForAdapterPosition(2);
        drag.onSelectedChanged(a, ItemTouchHelper.ACTION_STATE_DRAG);
        assertTrue(drag.onMove(page, a, label));
        // "Pinned", A, "Tabs", B.
        assertEquals(2, grid.getSpanSizeLookup().getSpanSize(0));
        assertEquals(1, grid.getSpanSizeLookup().getSpanSize(1));
        assertEquals(2, grid.getSpanSizeLookup().getSpanSize(2));
        assertEquals(1, grid.getSpanSizeLookup().getSpanSize(3));
        view.dismiss();
    }

    // Held and let go without moving, a tab shows its menu and moves nothing.
    @Test
    public void holdingATabWithoutMovingShowsItsMenu() {
        doReturn(new int[0]).when(mTabNames).menuCommands(anyBoolean(), anyBoolean());
        doReturn(new String[0]).when(mTabNames).menuLabels(anyBoolean(), anyBoolean());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        layOut(view);
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        // "Pinned", "Tabs", then the tab.
        RecyclerView.ViewHolder a = page.findViewHolderForAdapterPosition(2);
        AllTabsView.DragTabs drag = view.new DragTabs();
        float rest = a.itemView.getElevation();
        assertTrue(rest > 0);
        drag.onSelectedChanged(a, ItemTouchHelper.ACTION_STATE_DRAG);
        assertTrue(a.itemView.getElevation() > rest);
        drag.clearView(page, a);
        // Put down, it has its shadow again.
        assertEquals(rest, a.itemView.getElevation(), 0);
        // The shell shows the tab's hold menu at its card (LbPhoneShellTest shows the menu).
        verify(mShell)
                .showHoldMenu(
                        org.mockito.ArgumentMatchers.eq(a.itemView),
                        org.mockito.ArgumentMatchers.any(),
                        org.mockito.ArgumentMatchers.any());
        verify(mShell, never())
                .dropTab(
                        org.mockito.ArgumentMatchers.anyInt(),
                        anyBoolean(),
                        org.mockito.ArgumentMatchers.anyInt());
        view.dismiss();
    }

    // Incognito's ＋ takes incognito's purple, as a space's takes its tint.
    @Test
    public void incognitosAddIsPurple() {
        doReturn(1).when(mIncognito).getCount();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false, /* incognito= */ true);
        assertEquals(AllTabsView.INCOGNITO_TINT, view.addColourForTesting());
        view.dismiss();
    }

    // The spaces sheet shows the incognito tabs' page over a page; a new tab's home is never it.
    @Test
    public void theIncognitoPageIsShownOnlyOverAPage() {
        doReturn(0).when(mIncognito).getCount();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false, /* incognito= */ true);
        assertEquals(1, pager(view).getAdapter().getItemCount());
        view.show(/* forNewTab= */ true, /* incognito= */ true);
        assertEquals(2, pager(view).getAdapter().getItemCount());
        view.dismiss();
    }

    // Each section's heading has its own rows / cards switch; a tap flips that section only,
    // and the choice is kept for the next home.
    @Test
    public void aSectionsSwitchFlipsItAndIsKept() {
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(1, "https://p/", "P", true),
                                        new TabInfo(2, "https://a/", "A", false))))
                .when(mShell)
                .snapshot();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        // "Pinned", P's row, "Tabs", A's card.
        ViewGroup pinnedHeading = (ViewGroup) bind(pageAdapter(view, 0), 0);
        View pinnedSwitch = pinnedHeading.getChildAt(1);
        assertEquals(
                mActivity.getString(R.string.lb_show_as_cards),
                pinnedSwitch.getContentDescription());
        ViewGroup tabsHeading = (ViewGroup) bind(pageAdapter(view, 0), 2);
        assertEquals(
                mActivity.getString(R.string.lb_tabs_section),
                ((TextView) tabsHeading.getChildAt(0)).getText().toString());
        assertEquals(
                mActivity.getString(R.string.lb_show_as_rows),
                tabsHeading.getChildAt(1).getContentDescription());
        assertFalse(AllTabsView.look().pinnedCards);

        pinnedSwitch.performClick();
        assertTrue(AllTabsView.look().pinnedCards);
        assertTrue(AllTabsView.look().tabCards);
        ViewGroup again = (ViewGroup) bind(pageAdapter(view, 0), 0);
        assertEquals(
                mActivity.getString(R.string.lb_show_as_rows),
                again.getChildAt(1).getContentDescription());
        view.dismiss();

        // A new home keeps it.
        AllTabsView next = new AllTabsView(mActivity, mShell);
        next.show(/* forNewTab= */ false);
        assertTrue(AllTabsView.look().pinnedCards);
        next.dismiss();
    }

    // Opened over a page, home has that page's tab in view, as a card or a row; one in view
    // already moves nothing, and once open the scroll is the user's.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void homeOpensAtTheShownPagesTab() {
        manyTabs(/* shown= */ 30);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        // "Pinned", "Tabs", then the tabs.
        assertInView(page, 32);
        page.scrollToPosition(0);
        drawFrames();
        assertInView(page, 0);
        view.dismiss();
    }

    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void homeOpensAtTheShownPagesRow() {
        manyTabs(/* shown= */ 38);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        ((ViewGroup) bind(pageAdapter(view, 0), 1)).getChildAt(1).performClick(); // rows
        drawFrames();
        assertInView((RecyclerView) pager(view).getChildAt(0), 40);
        view.dismiss();
    }

    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void homeStaysAtTheTopWhenTheShownTabIsInView() {
        manyTabs(/* shown= */ 1);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        assertInView(page, 0);
        assertInView(page, 3);
        view.dismiss();
    }

    // A new tab's home has no page's tab to show: it opens at the top.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void aNewTabsHomeOpensAtTheTop() {
        manyTabs(/* shown= */ 30);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ true);
        drawFrames();
        assertInView((RecyclerView) pager(view).getChildAt(0), 0);
        view.dismiss();
    }

    // Whichever tab the window's edge or ＋ would cut off, home shows it whole.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void homeShowsAnyShownTabWhole() {
        for (int shown = 0; shown < 12; shown++) {
            manyTabs(shown);
            AllTabsView view = new AllTabsView(mActivity, mShell);
            view.show(/* forNewTab= */ false);
            drawFrames();
            assertInView((RecyclerView) pager(view).getChildAt(0), shown + 2);
            view.dismiss();
        }
    }

    // In a window with little more room than a card, a quarter down would leave it under ＋.
    @Test
    @org.robolectric.annotation.Config(qualifiers = "w411dp-h480dp")
    public void homeShowsTheShownTabWholeInAShortWindow() {
        manyTabs(/* shown= */ 30);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        View card = page.findViewHolderForAdapterPosition(32).itemView;
        int room = page.getHeight() - page.getPaddingTop() - page.getPaddingBottom();
        assertTrue("room " + room + ", card " + card.getHeight(), card.getHeight() <= room);
        assertTrue("room " + room + ", card " + card.getHeight(), card.getHeight() > room * 3 / 4);
        assertInView(page, 32);
        view.dismiss();
    }

    // The window turned or resized with home open: the space's page, whichever it is, fills it,
    // with no part of the next one beside it.
    @Test
    public void aSpacesPageFillsTheWindowWhenItsSizeChanges() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        assertPagesFillAnySize(view);
        view.dismiss();
    }

    @Test
    @org.robolectric.annotation.Config(qualifiers = "ar-ldrtl")
    public void aSpacesPageFillsTheWindowWhenItsSizeChangesRightToLeft() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        // As Chromium's manifest says; the tests' own doesn't.
        mActivity.getApplicationInfo().flags |=
                android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL;
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        view.viewForTesting().setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
        assertEquals(View.LAYOUT_DIRECTION_RTL, pager(view).getLayoutDirection());
        assertPagesFillAnySize(view);
        view.dismiss();
    }

    private static void assertPagesFillAnySize(AllTabsView view) {
        View root = view.viewForTesting();
        RecyclerView pager = pager(view);
        String[] spaces = {"a", "b"};
        for (int space = 0; space < spaces.length; space++) {
            view.scrollToSpace(spaces[space]);
            for (int[] size : new int[][] {{1080, 2000}, {2142, 860}, {1080, 2000}}) {
                layOut(root, size[0], size[1]);
                assertEquals(size[0], pager.getWidth());
                assertFills(pager, space);
            }
        }
    }

    // Turned in the middle of a swipe that is nearer the next space, home ends on that space,
    // filling the window, and ＋ and the bar are its.
    @Test
    public void turningInMidSwipeEndsOnTheSpaceSwipedTo() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        RecyclerView pager = pager(view);
        resizeTo(view, 1080);
        assertFills(pager, 0);
        // A finger drags 700 of the 1080 px, and stays down.
        touch(pager, android.view.MotionEvent.ACTION_DOWN, 1000);
        for (int x = 900; x >= 200; x -= 100) {
            touch(pager, android.view.MotionEvent.ACTION_MOVE, x);
        }
        assertEquals(RecyclerView.SCROLL_STATE_DRAGGING, pager.getScrollState());
        int dragged = pager.computeHorizontalScrollOffset();
        assertTrue("dragged " + dragged, dragged > 1080 / 2 && dragged < 1080);
        resizeTo(view, 2400);
        // Held still for a while before it lifts, so it isn't a fling.
        for (int i = 0; i < 50; i++) touch(pager, android.view.MotionEvent.ACTION_MOVE, 200);
        touch(pager, android.view.MotionEvent.ACTION_UP, 200);
        settle();
        assertFills(pager, 1);
        assertEquals(RecyclerView.SCROLL_STATE_IDLE, pager.getScrollState());
        assertEquals("b", view.spaceIdInView());
        org.mockito.ArgumentCaptor<Space> shown = org.mockito.ArgumentCaptor.forClass(Space.class);
        verify(mShell, org.mockito.Mockito.atLeastOnce()).showOnBar(shown.capture());
        assertEquals("b", shown.getValue().id);
        view.dismiss();
    }

    private static void touch(View view, int action, int x) {
        ShadowLooper.idleMainLooper(8, TimeUnit.MILLISECONDS);
        long now = android.os.SystemClock.uptimeMillis();
        android.view.MotionEvent event =
                android.view.MotionEvent.obtain(now, now, action, x, 200, 0);
        view.dispatchTouchEvent(event);
        event.recycle();
    }

    /** Gives home another width in the window's own layout, as turning the phone does. */
    private static void resizeTo(AllTabsView view, int width) {
        View root = view.viewForTesting();
        root.getLayoutParams().width = width;
        root.requestLayout();
        ShadowLooper.idleMainLooper(17, TimeUnit.MILLISECONDS);
        assertEquals(width, root.getWidth());
    }

    private void spacesAre(String... ids) {
        List<Space> spaces = new ArrayList<>();
        for (String id : ids) {
            spaces.add(new Space(id, id, "🏠", 220, "Default"));
            doReturn(new ArrayList<TabInfo>()).when(mShell).tabsOfSpace(id);
        }
        doReturn(spaces).when(mShell).spaces();
    }

    /** The space whose page the pager shows. */
    static String pageShown(AllTabsView view) {
        return (String) pageInView(view).getTag();
    }

    /** The preview on the first card of the page shown, or null. */
    static android.graphics.drawable.Drawable firstPreview(AllTabsView view) {
        View initial = pageInView(view).findViewWithTag("initial");
        return ((ImageView) ((ViewGroup) initial.getParent()).getChildAt(1)).getDrawable();
    }

    private static RecyclerView pageInView(AllTabsView view) {
        LinearLayoutManager pages = (LinearLayoutManager) pager(view).getLayoutManager();
        return (RecyclerView)
                pages.findViewByPosition(pages.findFirstCompletelyVisibleItemPosition());
    }

    /** How many items (headings and tabs) the page shown lists. */
    static int itemsShown(AllTabsView view) {
        return pageInView(view).getAdapter().getItemCount();
    }

    // The spaces reordered, or one before it deleted, home stays on the space in view; that one
    // deleted, it goes to the window's own.
    @Test
    public void homeStaysOnItsSpaceWhenTheSpacesChange() {
        spacesAre("a", "b", "c");
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        view.scrollToSpace("b");
        layOut(view);
        assertEquals("b", pageShown(view));
        spacesAre("b", "c", "a");
        view.refresh();
        layOut(view);
        assertEquals("b", pageShown(view));
        spacesAre("c", "a", "b");
        view.refresh();
        layOut(view);
        assertEquals("b", pageShown(view));
        spacesAre("a", "b");
        view.refresh();
        layOut(view);
        assertEquals("b", pageShown(view));
        // Scrolled to and not laid out yet, as when the shown space is deleted.
        spacesAre("a", "b", "c");
        view.refresh();
        view.scrollToSpace("b");
        spacesAre("b", "c");
        view.refresh();
        layOut(view);
        assertEquals("b", pageShown(view));
        doReturn("c").when(mShell).currentSpaceId();
        spacesAre("a", "c");
        view.refresh();
        layOut(view);
        assertEquals("c", pageShown(view));
        assertEquals("c", view.spaceIdInView());
        view.dismiss();
        assertNull(view.spaceIdInView());
    }

    // From the incognito tabs' page, home goes to the window's space, not to the first one.
    @Test
    public void homeFromTheIncognitoPageShowsTheWindowsSpace() {
        doReturn("b").when(mShell).currentSpaceId();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false, /* incognito= */ true);
        layOut(view);
        assertNull(view.spaceIdInView());
        view.show(/* forNewTab= */ false, /* incognito= */ false);
        layOut(view);
        assertEquals("b", pageShown(view));
        assertEquals("b", view.spaceIdInView());
        view.dismiss();
    }

    // The keyboard's Tab, and Shift+Tab, into home stays on the space in view.
    @Test
    public void tabbingIntoHomeStaysOnTheSpaceInView() {
        spacesAre("a", "b", "c");
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        view.scrollToSpace("b");
        layOut(view);
        RecyclerView pager = pager(view);
        for (int direction : new int[] {View.FOCUS_FORWARD, View.FOCUS_BACKWARD}) {
            ArrayList<View> found = new ArrayList<>();
            pager.addFocusables(found, direction);
            if (found.contains(pager)) pager.requestFocus(direction);
            layOut(view);
            assertEquals("b", pageShown(view));
        }
        view.dismiss();
    }

    // ------------------------------------------------------------------ dragging as home changes

    /** Home over a page with tabs A (1) and B (2) as cards: "Pinned", "Tabs", A, B. */
    private AllTabsView homeOfTwoTabs() {
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(1, "https://a/", "A", false),
                                        new TabInfo(2, "https://b/", "B", false))))
                .when(mShell)
                .snapshot();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        layOut(view);
        return view;
    }

    private static RecyclerView.ViewHolder hold(
            RecyclerView page, AllTabsView.DragTabs drag, int position) {
        ItemTouchHelper helper = new ItemTouchHelper(drag);
        helper.attachToRecyclerView(page);
        RecyclerView.ViewHolder held = page.findViewHolderForAdapterPosition(position);
        helper.startDrag(held);
        return held;
    }

    /** The finger lifts; the tab settles over the next frames. */
    private static void letGo(RecyclerView page) {
        android.view.MotionEvent up =
                android.view.MotionEvent.obtain(0, 0, android.view.MotionEvent.ACTION_UP, 0, 0, 0);
        page.onInterceptTouchEvent(up);
        up.recycle();
    }

    private static void settle() {
        ShadowLooper.idleMainLooper(1000, TimeUnit.MILLISECONDS);
    }

    private void verifyMenus(int times) {
        verify(mShell, org.mockito.Mockito.times(times)).showHoldMenu(any(), any(), any());
    }

    private void verifyDrops(int times) {
        verify(mShell, org.mockito.Mockito.times(times))
                .dropTab(
                        org.mockito.ArgumentMatchers.anyInt(),
                        anyBoolean(),
                        org.mockito.ArgumentMatchers.anyInt());
    }

    // Home told to draw again while a tab is held (a title loads) leaves the tab in the hand: its
    // menu comes when it is let go, not before.
    @Test
    public void aRefreshLeavesAHeldTabInTheHand() {
        AllTabsView view = homeOfTwoTabs();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        RecyclerView.ViewHolder a = hold(page, view.new DragTabs(), 2);
        view.refresh();
        layOut(view);
        assertSame(page, a.itemView.getParent());
        settle();
        verifyMenus(0);
        letGo(page);
        settle();
        verifyMenus(1);
        verifyDrops(0);
        view.dismiss();
    }

    // The same with the tab held between the headings, where the list as saved has "Tabs".
    @Test
    public void aRefreshLeavesATabHeldBetweenTheHeadings() {
        AllTabsView view = homeOfTwoTabs();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView.ViewHolder a = hold(page, drag, 2);
        assertTrue(drag.onMove(page, a, page.findViewHolderForAdapterPosition(1)));
        view.refresh();
        layOut(view);
        settle();
        letGo(page);
        settle();
        verify(mShell).dropTab(1, true, Tab.INVALID_TAB_ID);
        verifyDrops(1);
        view.dismiss();
    }

    // A refresh as the tab settles doesn't lose where it was let go, and home is drawn again after.
    @Test
    public void aRefreshAsATabSettlesKeepsItsMove() {
        AllTabsView view = homeOfTwoTabs();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        RecyclerView.Adapter<?> before = page.getAdapter();
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView.ViewHolder a = hold(page, drag, 2);
        assertTrue(drag.onMove(page, a, page.findViewHolderForAdapterPosition(3)));
        letGo(page);
        view.refresh();
        layOut(view);
        settle();
        verify(mShell).dropTab(1, false, 2);
        verifyDrops(1);
        verifyMenus(0);
        layOut(view);
        assertTrue(before != ((RecyclerView) pager(view).getChildAt(0)).getAdapter());
        view.dismiss();
    }

    // Home turned to something else under a held tab (a new tab's home): nothing moves, and no
    // menu opens.
    @Test
    public void homeChangedUnderAHeldTabDropsNothing() {
        AllTabsView view = homeOfTwoTabs();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView.ViewHolder a = hold(page, drag, 2);
        assertTrue(drag.onMove(page, a, page.findViewHolderForAdapterPosition(1)));
        view.show(/* forNewTab= */ true);
        layOut(view);
        settle();
        verifyDrops(0);
        verifyMenus(0);
        view.dismiss();
    }

    // A tab caught again while it settles is still on its first move.
    @Test
    public void aTabCaughtAgainAsItSettlesKeepsItsMove() {
        AllTabsView view = homeOfTwoTabs();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView.ViewHolder a = page.findViewHolderForAdapterPosition(2);
        float rest = a.itemView.getElevation();
        drag.onSelectedChanged(a, ItemTouchHelper.ACTION_STATE_DRAG);
        assertTrue(drag.onMove(page, a, page.findViewHolderForAdapterPosition(3)));
        layOut(view);
        drag.onSelectedChanged(a, ItemTouchHelper.ACTION_STATE_DRAG);
        drag.clearView(page, a);
        verify(mShell).dropTab(1, false, 2);
        verifyMenus(0);
        assertEquals(rest, a.itemView.getElevation(), 0);
        view.dismiss();
    }

    // Dragged away and back to its place, a tab moves nothing and shows no menu: that is for one
    // let go without moving.
    @Test
    public void aTabDraggedBackToItsPlaceDoesNothing() {
        AllTabsView view = homeOfTwoTabs();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView.ViewHolder a = page.findViewHolderForAdapterPosition(2);
        RecyclerView.ViewHolder b = page.findViewHolderForAdapterPosition(3);
        drag.onSelectedChanged(a, ItemTouchHelper.ACTION_STATE_DRAG);
        assertTrue(drag.onMove(page, a, b));
        layOut(view);
        assertTrue(drag.onMove(page, a, b));
        drag.clearView(page, a);
        verifyDrops(0);
        verifyMenus(0);
        // The next one held and let go has its menu.
        drag.onSelectedChanged(b, ItemTouchHelper.ACTION_STATE_DRAG);
        drag.clearView(page, b);
        verifyMenus(1);
        view.dismiss();
    }

    // Only what does something is a button to a screen reader and the keyboard: a tab is, a
    // heading isn't, also in a view that was a tab's.
    @Test
    public void headingsAreNotButtons() {
        AllTabsView view = homeOfTwoTabs();
        RecyclerView.Adapter<RecyclerView.ViewHolder> rows = pageAdapter(view, 0);
        RecyclerView.ViewHolder holder = rows.createViewHolder(new RecyclerView(mActivity), 0);
        for (int heading = 0; heading < 2; heading++) {
            rows.bindViewHolder(holder, heading);
            assertFalse(holder.itemView.isClickable());
            assertFalse(holder.itemView.isLongClickable());
            assertFalse(holder.itemView.isFocusable());
            rows.bindViewHolder(holder, 2);
            assertTrue(holder.itemView.isClickable());
        }
        view.dismiss();
    }

    // ------------------------------------------------------------------ keyboard, screen readers

    /** The window's address, before home and the page in it, as Chromium's bar is. */
    private android.widget.EditText address() {
        android.widget.EditText address = new android.widget.EditText(mActivity);
        ((ViewGroup) mActivity.findViewById(android.R.id.content))
                .addView(address, new FrameLayout.LayoutParams(400, 80));
        return address;
    }

    /** A page in the window, with the keyboard. */
    private View page() {
        View page = new View(mActivity);
        page.setFocusableInTouchMode(true);
        ((ViewGroup) mActivity.findViewById(android.R.id.content))
                .addView(page, new FrameLayout.LayoutParams(400, 400));
        page.requestFocus();
        assertTrue(page.isFocused());
        return page;
    }

    private static void close(View page) {
        ((ViewGroup) page.getParent()).removeView(page);
    }

    // The page under home closed: Android gives the keyboard of a view that goes to the first that
    // takes it, the address, whose search would take home away. Home has it, so it stays put.
    @Test
    public void closingThePageUnderHomeLeavesTheAddressAlone() {
        android.widget.EditText address = address();
        View page = page();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        assertTrue(view.viewForTesting().isFocused());
        close(page);
        drawFrames();
        assertFalse(address.isFocused());
        assertTrue(view.viewForTesting().hasFocus());
        view.dismiss();
    }

    // Leaving home, the page has the keyboard, not the address.
    @Test
    public void leavingHomeGivesThePageTheKeyboard() {
        android.widget.EditText address = address();
        View page = page();
        doAnswer(i -> page.requestFocus()).when(mShell).focusPage();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        assertFalse(page.isFocused());
        view.dismiss();
        assertTrue(page.isFocused());
        assertFalse(address.isFocused());
    }

    // The search has the keyboard while it is up, and leaving home then leaves it there; left,
    // home has it again. A sheet over home keeps it too, until it closes.
    @Test
    public void homeTakesTheKeyboardFromNeitherTheSearchNorASheet() {
        android.widget.EditText address = address();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        address.requestFocus();
        view.setTyping(true);
        view.blankAddressLater();
        drawFrames();
        assertTrue(address.isFocused());
        address.clearFocus();
        view.setTyping(false);
        drawFrames();
        assertTrue(view.viewForTesting().hasFocus());

        view.setSheetOpen(true);
        View sheet = page();
        view.blankAddressLater();
        drawFrames();
        assertTrue(sheet.isFocused());
        view.setSheetOpen(false);
        drawFrames();
        assertTrue(view.viewForTesting().hasFocus());

        address.requestFocus();
        view.setTyping(true);
        view.dismiss();
        assertTrue(address.isFocused());
        verify(mShell, never()).focusPage();
    }

    // Home covers the page for Chromium while it is up and not out of the search's way.
    @Test
    public void thePageIsCoveredWhileHomeIsOverIt() {
        TabObscuringHandler obscuring = new TabObscuringHandler();
        doReturn(obscuring).when(mShell).obscuring();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        assertFalse(obscuring.isTabContentObscured());
        view.show(/* forNewTab= */ false);
        assertTrue(view.coversPage());
        assertTrue(obscuring.isTabContentObscured());
        // The bar stays: home is above it.
        assertFalse(obscuring.isToolbarObscured());
        view.show(/* forNewTab= */ true);
        view.setTyping(true);
        assertFalse(view.coversPage());
        assertFalse(obscuring.isTabContentObscured());
        view.setTyping(false);
        assertTrue(obscuring.isTabContentObscured());
        view.dismiss();
        assertFalse(view.coversPage());
        assertFalse(obscuring.isTabContentObscured());
    }

    // The search's scrim, or a page's dialog, covers the page as home comes and goes: Chromium's
    // handler then says nothing, so home tells the page's frame itself.
    @Test
    public void homeTellsThePagesFrameWhateverElseCoversThePage() {
        TabObscuringHandler obscuring = new TabObscuringHandler();
        doReturn(obscuring).when(mShell).obscuring();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        List<Boolean> told = new ArrayList<>();
        doAnswer(i -> told.add(view.coversPage())).when(mShell).homeCoverChanged();
        obscuring.obscure(TabObscuringHandler.Target.TAB_CONTENT);
        view.show(/* forNewTab= */ false);
        view.setTyping(true);
        view.setTyping(false);
        view.refresh();
        view.dismiss();
        assertEquals(Arrays.asList(true, false, true, false), told);
    }

    // Closing tabs with the keyboard: its place on the page stays, on the next tab's ✕, though
    // home drew every row again.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void theKeyboardKeepsItsPlaceAsHomeIsDrawnAgain() {
        setTouchMode(false);
        android.widget.EditText address = address();
        AllTabsView view = homeOfTwoTabs();
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        View close = page.findViewHolderForAdapterPosition(2).itemView.findViewWithTag("close");
        assertTrue(close.requestFocus());
        doReturn(new ArrayList<>(Arrays.asList(new TabInfo(2, "https://b/", "B", false))))
                .when(mShell)
                .snapshot();
        close.performClick();
        assertFalse(address.isFocused());
        drawFrames();
        View focused = view.viewForTesting().findFocus();
        assertEquals("close", focused.getTag());
        assertEquals("Close B", focused.getContentDescription());

        // Every tab gone: home itself has it, not ＋ New tab, which has their place.
        doReturn(new ArrayList<TabInfo>()).when(mShell).snapshot();
        focused.performClick();
        drawFrames();
        assertFalse(address.isFocused());
        assertTrue(view.viewForTesting().isFocused());
        view.dismiss();
    }

    // An arrow key from home itself goes into its tabs, not to the bar under it.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void theArrowsGoIntoTheTabs() {
        mActivity.getApplicationInfo().flags |=
                android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL;
        setTouchMode(false);
        android.widget.EditText address = address();
        ((FrameLayout.LayoutParams) address.getLayoutParams()).gravity = Gravity.BOTTOM;
        AllTabsView view = homeOfTwoTabs();
        drawFrames();
        assertTrue(view.viewForTesting().isFocused());
        View next = view.viewForTesting().focusSearch(View.FOCUS_DOWN);
        assertNotNull(next);
        assertNotEquals(address, next);
        assertNotNull(pager(view).findContainingItemView(next));

        // Between a tab and its ✕, which is at its end.
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        View tab = page.findViewHolderForAdapterPosition(2).itemView;
        View close = tab.findViewWithTag("close");
        int left = android.view.KeyEvent.KEYCODE_DPAD_LEFT;
        int right = android.view.KeyEvent.KEYCODE_DPAD_RIGHT;
        assertTrue(tab.requestFocus());
        assertFalse(tab.dispatchKeyEvent(key(left, 0, false, false)));
        assertTrue(tab.dispatchKeyEvent(key(right, 0, false, false)));
        assertTrue(close.isFocused());
        assertFalse(tab.dispatchKeyEvent(key(right, 0, false, false)));
        assertTrue(tab.dispatchKeyEvent(key(left, 0, false, false)));
        assertTrue(tab.isFocused());
        tab.setLayoutDirection(View.LAYOUT_DIRECTION_RTL);
        assertTrue(tab.dispatchKeyEvent(key(left, 0, false, false)));
        assertTrue(close.isFocused());
        assertTrue(tab.dispatchKeyEvent(key(right, 0, false, false)));
        assertTrue(tab.isFocused());
        view.dismiss();
    }

    // Archived tabs or a first-run question over home: home leaves the keyboard alone.
    @Test
    public void homeTakesNoKeyboardUnderAScreen() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        view.setSheetOpen(true);
        View inSheet = page();
        assertFalse(view.viewForTesting().hasFocus());
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        FrameLayout screen = new FrameLayout(mActivity);
        content.addView(screen, new FrameLayout.LayoutParams(-1, -1));
        view.setSheetOpen(false);
        drawFrames();
        assertTrue(screen.isFocused());
        close(inSheet);
        drawFrames();
        assertFalse(view.viewForTesting().hasFocus());
        content.removeView(screen);
        drawFrames();
        assertTrue(view.viewForTesting().hasFocus());
        view.dismiss();
    }

    // With a keyboard: a screen over home has it, not the bar it hides, and home has it again once
    // the screen goes, though Android gave it to the bar.
    @Test
    public void aScreenOverHomeHasTheKeyboardAndHomeAfterIt() {
        setTouchMode(false);
        android.widget.EditText address = address();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        drawFrames();
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        FrameLayout screen = new FrameLayout(mActivity);
        View done = new View(mActivity);
        done.setFocusable(true);
        screen.addView(done, new FrameLayout.LayoutParams(100, 100));
        content.addView(screen, new FrameLayout.LayoutParams(-1, -1));
        drawFrames();
        assertTrue(screen.isFocused());
        assertEquals(done, screen.focusSearch(View.FOCUS_FORWARD));
        content.removeView(screen);
        assertTrue(address.isFocused());
        drawFrames();
        assertTrue(view.viewForTesting().isFocused());
        view.dismiss();
    }

    // A tab picked in the search shows as the search ends, before home, which was about to, has the
    // keyboard: the page has it. Left for the search or under a sheet, home gives it to nothing.
    @Test
    public void aTabPickedInTheSearchHasTheKeyboard() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        view.setTyping(true);
        address().requestFocus();
        view.setTyping(false);
        assertFalse(view.viewForTesting().hasFocus());
        view.dismiss();
        verify(mShell).focusPage();

        view.show(/* forNewTab= */ false);
        view.setTyping(true);
        address().requestFocus();
        view.dismiss();
        view.setTyping(false);
        view.show(/* forNewTab= */ false);
        view.setSheetOpen(true);
        address().requestFocus();
        view.dismiss();
        verify(mShell).focusPage();
    }

    // The page's frame gives up the keyboard as home covers it: home has it by then, or the address
    // would get it.
    @Test
    public void homeHasTheKeyboardBeforeItCoversThePage() {
        List<Boolean> focused = new ArrayList<>();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        TabObscuringHandler obscuring = new TabObscuringHandler();
        obscuring.addObserver(
                (page, bar) -> {
                    if (page) focused.add(view.viewForTesting().isFocused());
                });
        doReturn(obscuring).when(mShell).obscuring();
        view.show(/* forNewTab= */ false);
        assertEquals(Arrays.asList(true), focused);
        view.dismiss();
    }

    // A tab that moves keeps the keyboard: pinned, it is another row's place in the list.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void aTabThatMovesKeepsTheKeyboard() {
        setTouchMode(false);
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        AllTabsView view = homeOfTwoTabs();
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        assertTrue(page.findViewHolderForAdapterPosition(3).itemView.requestFocus());
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(2, "https://b/", "B", true),
                                        new TabInfo(1, "https://a/", "A", false))))
                .when(mShell)
                .snapshot();
        view.refresh();
        drawFrames();
        View focused = view.viewForTesting().findFocus();
        assertEquals(1, page.getChildAdapterPosition(page.findContainingItemView(focused)));
        view.dismiss();
    }

    // A right click opens the menu as the button goes down; held on, it doesn't lift the tab too.
    @Test
    public void aRightButtonHeldLiftsNothing() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView page = new RecyclerView(mActivity);
        assertTrue(drag.isLongPressDragEnabled());
        assertFalse(drag.mButtons.onInterceptTouchEvent(page, down(MotionEvent.BUTTON_SECONDARY)));
        assertFalse(drag.isLongPressDragEnabled());
        drag.mButtons.onInterceptTouchEvent(page, down(MotionEvent.BUTTON_PRIMARY));
        assertTrue(drag.isLongPressDragEnabled());
        // A stylus's button opens the menu too.
        drag.mButtons.onInterceptTouchEvent(page, down(MotionEvent.BUTTON_STYLUS_PRIMARY));
        assertFalse(drag.isLongPressDragEnabled());
    }

    // The button pressed only once the pointer is down.
    @Test
    public void aMenuOpenedByAButtonPressedLaterLiftsNothing() {
        doReturn(true).when(mShell).showHoldMenu(any(), any(), any());
        AllTabsView view = homeOfTwoTabs();
        AllTabsView.DragTabs drag = view.new DragTabs();
        RecyclerView page = new RecyclerView(mActivity);
        drag.mButtons.onInterceptTouchEvent(page, down(MotionEvent.BUTTON_PRIMARY));
        assertTrue(bind(pageAdapter(view, 0), 2).performContextClick());
        assertFalse(drag.isLongPressDragEnabled());
        drag.mButtons.onInterceptTouchEvent(page, down(MotionEvent.BUTTON_PRIMARY));
        assertTrue(drag.isLongPressDragEnabled());
        view.dismiss();
    }

    /** Home at the incognito tabs' page, of two tabs. */
    private AllTabsView incognitoHome() {
        org.chromium.chrome.browser.tab.Tab tab =
                mock(org.chromium.chrome.browser.tab.Tab.class);
        org.chromium.url.GURL url = mock(org.chromium.url.GURL.class);
        doReturn("https://i.example/").when(url).getSpec();
        doReturn(url).when(tab).getUrl();
        doReturn("I").when(tab).getTitle();
        doReturn(2).when(mIncognito).getCount();
        doReturn(tab).when(mIncognito).getTabAt(org.mockito.ArgumentMatchers.anyInt());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false, /* incognito= */ true);
        layOut(view);
        drawFrames();
        return view;
    }

    // The rows / cards switch keeps the keyboard as it is used. On the incognito tabs' page "Close
    // all" is beside it, which another Enter would press.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void theRowsOrCardsSwitchKeepsTheKeyboard() {
        setTouchMode(false);
        AllTabsView view = incognitoHome();
        View look = view.viewForTesting().findViewWithTag("look");
        assertTrue(look.requestFocus());
        String was = String.valueOf(look.getContentDescription());
        look.performClick();
        drawFrames();
        View focused = view.viewForTesting().findFocus();
        assertEquals("look", focused.getTag());
        assertNotEquals(was, String.valueOf(focused.getContentDescription()));
        view.dismiss();
    }

    // The last tab of its section closed, and a heading is in its place: the next tab has the
    // keyboard, not the heading's button.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void aHeadingInAClosedTabsPlaceTakesNoKeyboard() {
        setTouchMode(false);
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        AllTabsView view = homeOfTwoTabs();
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(1, "https://a/", "A", true),
                                        new TabInfo(2, "https://b/", "B", false))))
                .when(mShell)
                .snapshot();
        view.refresh();
        drawFrames();
        // "Pinned", A, "Tabs", B.
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        View close = page.findViewHolderForAdapterPosition(1).itemView.findViewWithTag("close");
        assertTrue(close.requestFocus());
        doReturn(new int[] {-1, -1, 0, 0}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doReturn(new ArrayList<>(Arrays.asList(new TabInfo(2, "https://b/", "B", false))))
                .when(mShell)
                .snapshot();
        view.refresh();
        drawFrames();
        View focused = view.viewForTesting().findFocus();
        assertEquals("close", focused.getTag());
        assertEquals("Close B", focused.getContentDescription());
        view.dismiss();
    }

    // The same on another space's page, whose saved tabs have no ids: the tab after the closed one
    // has the keyboard, not the heading in its place.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void aSavedTabClosedLeavesTheKeyboardToTheNext() {
        setTouchMode(false);
        TabInfo pin = new TabInfo(-1, "https://p/", "P", true);
        TabInfo saved = new TabInfo(-1, "https://w/", "W", false);
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doReturn(new ArrayList<>(Arrays.asList(pin, saved))).when(mShell).tabsOfSpace("b");
        AllTabsView view = homeOfTwoTabs();
        view.scrollToSpace("b");
        drawFrames();
        // "Pinned", P, "Tabs", W.
        View close =
                pageInView(view)
                        .findViewHolderForAdapterPosition(1)
                        .itemView
                        .findViewWithTag("close");
        assertEquals("Close P", close.getContentDescription());
        assertTrue(close.requestFocus());
        doReturn(new int[] {-1, -1, 0, 0}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doReturn(new ArrayList<>(Arrays.asList(saved))).when(mShell).tabsOfSpace("b");
        view.refresh();
        drawFrames();
        View focused = view.viewForTesting().findFocus();
        assertEquals("close", focused.getTag());
        assertEquals("Close W", focused.getContentDescription());
        view.dismiss();
    }

    /** Turns a screen reader on; its focus is a view's isAccessibilityFocused. */
    private void turnScreenReaderOn() {
        android.view.accessibility.AccessibilityManager reader =
                (android.view.accessibility.AccessibilityManager)
                        mActivity.getSystemService(android.content.Context.ACCESSIBILITY_SERVICE);
        org.robolectric.Shadows.shadowOf(reader).setEnabled(true);
        org.robolectric.Shadows.shadowOf(reader).setTouchExplorationEnabled(true);
        // Robolectric's window starts out hidden, and Android lets none of those hold its focus.
        org.robolectric.util.ReflectionHelpers.setField(
                mActivity.getWindow().getDecorView().getParent(), "mAppVisible", true);
    }

    private static boolean read(View view) {
        return view.performAccessibilityAction(
                android.view.accessibility.AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null);
    }

    /** The view tagged {@code tag} in the page's row {@code position}, as laid out now. */
    private static View inRow(AllTabsView view, int position, String tag) {
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        return page.findViewHolderForAdapterPosition(position).itemView.findViewWithTag(tag);
    }

    // Home drawn again (a preview captured, a tab closed) keeps the screen reader where it was: on
    // the same button of the same tab, or of the one in its place, and on a heading.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void theScreenReaderKeepsItsPlaceAsHomeIsDrawnAgain() {
        turnScreenReaderOn();
        AllTabsView view = homeOfTwoTabs();
        drawFrames();
        assertTrue(read(inRow(view, 2, "close")));
        // Twice before a frame, as when a preview comes right after a change.
        view.refresh();
        view.refresh();
        drawFrames();
        View close = inRow(view, 2, "close");
        assertEquals("Close A", close.getContentDescription());
        assertTrue(close.isAccessibilityFocused());
        // The keyboard's place isn't the reader's.
        assertTrue(view.viewForTesting().isFocused());

        doReturn(new ArrayList<>(Arrays.asList(new TabInfo(2, "https://b/", "B", false))))
                .when(mShell)
                .snapshot();
        view.refresh();
        drawFrames();
        close = inRow(view, 2, "close");
        assertEquals("Close B", close.getContentDescription());
        assertTrue(close.isAccessibilityFocused());

        assertTrue(read(inRow(view, 1, "label")));
        view.refresh();
        drawFrames();
        View heading = inRow(view, 1, "label");
        assertTrue(heading.isAccessibilityFocused());
        view.dismiss();
    }

    // The incognito tabs have a ✕ but no menu: the arrows reach it all the same.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void theArrowsReachAnIncognitoTabsClose() {
        setTouchMode(false);
        AllTabsView view = incognitoHome();
        View close = view.viewForTesting().findViewWithTag("close");
        View tab = pager(view).findContainingItemView(close);
        tab = ((RecyclerView) tab).findContainingItemView(close);
        assertTrue(tab.requestFocus());
        int left = android.view.KeyEvent.KEYCODE_DPAD_LEFT;
        int right = android.view.KeyEvent.KEYCODE_DPAD_RIGHT;
        assertTrue(tab.dispatchKeyEvent(key(right, 0, false, false)));
        assertTrue(close.isFocused());
        int f10 = android.view.KeyEvent.KEYCODE_F10;
        assertFalse(tab.dispatchKeyEvent(key(f10, 0, true, false)));
        assertTrue(tab.dispatchKeyEvent(key(left, 0, false, false)));
        assertTrue(tab.isFocused());
        assertFalse(tab.dispatchKeyEvent(key(f10, 0, true, false)));
        verifyMenus(0);
        view.dismiss();
    }

    // A tab with the keyboard scrolled out of view: home has it, not the address before home.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void aTabScrolledAwayLeavesTheKeyboardToHome() {
        setTouchMode(false);
        android.widget.EditText address = address();
        manyTabs(/* shown= */ 0);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        assertTrue(page.findViewHolderForAdapterPosition(2).itemView.requestFocus());
        for (int i = 0; i < 10; i++) page.scrollBy(0, 400);
        assertNull(page.findViewHolderForAdapterPosition(2));
        assertFalse(address.isFocused());
        assertTrue(view.viewForTesting().isFocused());
        view.dismiss();
    }

    // A space swiped away with the keyboard on it leaves it to home. A list never has it itself,
    // which it would lose to the bar as touch ends.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void aSpaceSwipedAwayLeavesTheKeyboardToHome() {
        android.widget.EditText address = address();
        AllTabsView view = homeOfTwoTabs();
        drawFrames();
        RecyclerView pager = pager(view);
        assertTrue(pager.getChildAt(0).requestFocus());
        pager.scrollBy(pager.getWidth(), 0);
        assertFalse(address.isFocused());
        assertTrue(view.viewForTesting().isFocused());
        assertFalse(pager.getChildAt(0).isFocusable());
        assertFalse(pager.getChildAt(0).isFocusableInTouchMode());
        view.dismiss();
    }

    // Pinned from far down a long list, the tab is out of view: home scrolls to it, and it has the
    // keyboard.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void aTabThatMovesOutOfViewIsScrolledToWithTheKeyboard() {
        setTouchMode(false);
        manyTabs(/* shown= */ 38);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        assertTrue(page.findViewHolderForAdapterPosition(40).itemView.requestFocus());
        assertNull(page.findViewHolderForAdapterPosition(2));
        List<TabInfo> tabs = new ArrayList<>(mShell.snapshot());
        tabs.add(0, tabs.remove(38));
        doReturn(tabs).when(mShell).snapshot();
        view.refresh();
        drawFrames();
        View focused = view.viewForTesting().findFocus();
        View row = page.findContainingItemView(focused);
        assertNotNull(row);
        assertEquals(2, page.getChildAdapterPosition(row));
        view.dismiss();
    }

    private static MotionEvent down(int button) {
        MotionEvent.PointerProperties[] pointer = {new MotionEvent.PointerProperties()};
        MotionEvent.PointerCoords[] at = {new MotionEvent.PointerCoords()};
        return MotionEvent.obtain(
                0,
                0,
                MotionEvent.ACTION_DOWN,
                1,
                pointer,
                at,
                0,
                button,
                1f,
                1f,
                0,
                0,
                android.view.InputDevice.SOURCE_MOUSE,
                0);
    }

    // Home isn't a button to a screen reader, though it takes what is tapped beside its tabs.
    @Test
    public void homeItselfIsNoButton() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        android.view.accessibility.AccessibilityNodeInfo info =
                view.viewForTesting().createAccessibilityNodeInfo();
        assertFalse(info.isClickable());
        assertFalse(info.isFocusable());
        assertTrue(view.viewForTesting().isClickable());
        view.dismiss();
    }

    // A tab's menu without a finger: a screen reader's long click and a right click.
    // Not a long click of the view's own, which holding the tab to drag it would set off. Another
    // space's tabs have no menu, nor does a heading in a view that was a tab's.
    @Test
    public void aTabsMenuOpensWithoutTouch() {
        doReturn(true).when(mShell).showHoldMenu(any(), any(), any());
        doReturn(new ArrayList<>(Arrays.asList(new TabInfo(-1, "https://w/", "W", false))))
                .when(mShell)
                .tabsOfSpace("b");
        AllTabsView view = homeOfTwoTabs();
        RecyclerView.Adapter<RecyclerView.ViewHolder> rows = pageAdapter(view, 0);
        RecyclerView.ViewHolder holder = rows.createViewHolder(new RecyclerView(mActivity), 0);
        rows.bindViewHolder(holder, 2);
        View tab = holder.itemView;
        assertFalse(tab.isLongClickable());
        int longClick = android.view.accessibility.AccessibilityNodeInfo.ACTION_LONG_CLICK;
        assertEquals("Open the tab's menu", actionLabel(tab, longClick));
        assertTrue(tab.performAccessibilityAction(longClick, null));
        verifyMenus(1);
        assertTrue(tab.performContextClick());
        verifyMenus(2);

        rows.bindViewHolder(holder, 0);
        assertNull(actionLabel(tab, longClick));
        assertFalse(tab.performContextClick());
        View saved = bind(pageAdapter(view, 1), 2);
        assertNull(actionLabel(saved, longClick));
        assertFalse(saved.performContextClick());
        verifyMenus(2);
        view.dismiss();
    }

    // Shift+F10 opens the menu; so does Enter held, once, and let go is no click; pressed, it is.
    @Test
    @org.robolectric.annotation.Config(qualifiers = PHONE)
    public void theKeysOpenTheMenuAndEnterPicksTheTab() {
        setTouchMode(false);
        doReturn(true).when(mShell).showHoldMenu(any(), any(), any());
        AllTabsView view = homeOfTwoTabs();
        drawFrames();
        RecyclerView page = (RecyclerView) pager(view).getChildAt(0);
        View tab = page.findViewHolderForAdapterPosition(2).itemView;
        assertTrue(tab.requestFocus());
        int f10 = android.view.KeyEvent.KEYCODE_F10;
        assertFalse(tab.dispatchKeyEvent(key(f10, 0, false, false)));
        assertTrue(tab.dispatchKeyEvent(key(f10, 0, true, false)));
        verifyMenus(1);
        // On the tab's ✕ too, where closing a tab leaves the keyboard; Enter there is the ✕'s.
        View close = tab.findViewWithTag("close");
        assertTrue(close.requestFocus());
        assertTrue(tab.dispatchKeyEvent(key(f10, 0, true, false)));
        verifyMenus(2);
        int enter = android.view.KeyEvent.KEYCODE_ENTER;
        tab.dispatchKeyEvent(key(enter, 1, false, true));
        verifyMenus(2);
        assertTrue(tab.requestFocus());
        tab.dispatchKeyEvent(key(enter, 0, false, false));
        tab.dispatchKeyEvent(key(enter, 1, false, true));
        tab.dispatchKeyEvent(key(enter, 2, false, false));
        verifyMenus(3);
        tab.dispatchKeyEvent(new android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, enter));
        ShadowLooper.idleMainLooper();
        verify(mShell, never()).showTab(anyString(), org.mockito.ArgumentMatchers.anyInt(), any());

        tab.dispatchKeyEvent(key(enter, 0, false, false));
        tab.dispatchKeyEvent(new android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, enter));
        ShadowLooper.idleMainLooper();
        verifyMenus(3);
        verify(mShell).showTab("a", 0, "https://a/");

        // The view, now a heading's, opens no tab's menu.
        RecyclerView.Adapter<RecyclerView.ViewHolder> rows = pageAdapter(view, 0);
        rows.bindViewHolder(page.getChildViewHolder(tab), 0);
        tab.setFocusable(true);
        assertTrue(tab.requestFocus());
        assertFalse(tab.dispatchKeyEvent(key(f10, 0, true, false)));
        verifyMenus(3);
        view.dismiss();
    }

    /** Whether the last input was a finger (the tests' own state) or a key. */
    private static void setTouchMode(boolean touch) {
        androidx.test.platform.app.InstrumentationRegistry.getInstrumentation()
                .setInTouchMode(touch);
        ShadowLooper.idleMainLooper();
    }

    @org.junit.After
    public void tearDown() {
        setTouchMode(true);
    }

    private static android.view.KeyEvent key(
            int code, int repeat, boolean shift, boolean longPress) {
        return new android.view.KeyEvent(
                0,
                0,
                android.view.KeyEvent.ACTION_DOWN,
                code,
                repeat,
                shift ? android.view.KeyEvent.META_SHIFT_ON : 0,
                0,
                0,
                longPress ? android.view.KeyEvent.FLAG_LONG_PRESS : 0);
    }

    /** What a screen reader says action {@code id} of {@code view} does; null without it. */
    private static String actionLabel(View view, int id) {
        for (android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction action :
                view.createAccessibilityNodeInfo().getActionList()) {
            if (action.getId() == id) return String.valueOf(action.getLabel());
        }
        return null;
    }

    // ✕ and − say which tab they are for, as its name on home is; a card's initial, a picture's
    // stand-in, isn't read; a group's header says its name, how many tabs, and whether it is open.
    @Test
    public void whatScreenReadersSayOfTabsAndGroups() {
        TabInfo sleeping = new TabInfo(7, "https://p.example/", "P", true);
        sleeping.asleep = true;
        TabInfo open = new TabInfo(8, "https://a.example/", "A", false);
        doReturn(new ArrayList<>(Arrays.asList(sleeping, open)))
                .when(mShell)
                .snapshot();
        doReturn(new int[] {-1, 0, 0, 1}).when(mPinnedGroups).rows(any(), any(), any(), any());
        doAnswer(i -> i.getArgument(0)).when(mPinnedGroups).normalize(any());
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        View row = bind(pageAdapter(view, 0), 1);
        assertEquals("Remove P", row.findViewWithTag("close").getContentDescription());
        View card = bind(pageAdapter(view, 0), 3);
        assertEquals("Close A", card.findViewWithTag("close").getContentDescription());
        assertEquals(
                View.IMPORTANT_FOR_ACCESSIBILITY_NO,
                card.findViewWithTag("initial").getImportantForAccessibility());
        view.dismiss();
    }

    @Test
    public void aGroupsHeaderSaysWhetherItIsOpen() {
        for (boolean collapsed : new boolean[] {false, true}) {
            TabInfo one = new TabInfo(1, "https://a/", "A", false);
            TabInfo two = new TabInfo(2, "https://b/", "B", false);
            for (TabInfo tab : new TabInfo[] {one, two}) {
                tab.groupId = "g";
                tab.groupTitle = "Trip";
                tab.groupCollapsed = collapsed;
            }
            doReturn(new ArrayList<>(Arrays.asList(one, two))).when(mShell).snapshot();
            AllTabsView view = new AllTabsView(mActivity, mShell);
            view.show(/* forNewTab= */ false);
            ViewGroup header = (ViewGroup) bind(pageAdapter(view, 0), 2);
            assertEquals(
                    collapsed
                            ? "Trip, group of 2 tabs, collapsed"
                            : "Trip, group of 2 tabs, expanded",
                    header.getChildAt(0).getContentDescription());
            view.dismiss();
        }
    }

    // ------------------------------------------------------------------ previews

    private void previewIs(android.graphics.Bitmap bitmap) {
        doAnswer(
                        i -> {
                            i.<org.chromium.base.Callback<android.graphics.Bitmap>>getArgument(2)
                                    .onResult(bitmap);
                            return null;
                        })
                .when(mShell)
                .loadPreview(any(), any(), any());
    }

    /** What card {@code position} of page {@code page} shows over its site's initial, or null. */
    private android.graphics.drawable.Drawable previewOn(AllTabsView view, int page, int position) {
        ViewGroup card = (ViewGroup) bind(pageAdapter(view, page), position);
        ViewGroup frame = (ViewGroup) ((ViewGroup) card.getChildAt(0)).getChildAt(0);
        assertEquals("initial", frame.getChildAt(0).getTag());
        return frame.getChildCount() < 2 ? null : ((ImageView) frame.getChildAt(1)).getDrawable();
    }

    // Every space's cards have their page's preview, a space's whose tabs are only saved too; a tab
    // without one shows its site's initial.
    @Test
    public void everySpacesCardsHaveTheirPreview() {
        TabInfo saved = new TabInfo(-1, "https://w.example/", "W", false);
        doReturn(new ArrayList<>(Arrays.asList(saved))).when(mShell).tabsOfSpace("b");
        android.graphics.Bitmap page =
                android.graphics.Bitmap.createBitmap(
                        4, 4, android.graphics.Bitmap.Config.ARGB_8888);
        previewIs(page);
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        for (int i = 0; i < 2; i++) {
            android.graphics.drawable.BitmapDrawable shown =
                    (android.graphics.drawable.BitmapDrawable) previewOn(view, i, 2);
            assertSame(page, shown.getBitmap());
        }
        verify(mShell).loadPreview(eq("b"), eq(saved), any());
        previewIs(null);
        assertNull(previewOn(view, 1, 2));
        view.dismiss();
    }

    // An incognito tab's card has the site's initial, and no preview is asked for.
    @Test
    public void anIncognitoCardHasNoPreview() {
        AllTabsView view = incognitoHome();
        assertNotNull(view.viewForTesting().findViewWithTag("initial"));
        verify(mShell, never()).loadPreview(any(), any(), any());
        view.dismiss();
    }

    // A preview covers its card's, whichever way the window was turned when it was captured: its
    // top kept, its sides cut evenly.
    @Test
    public void aPreviewCoversItsCard() {
        for (int[] captured : new int[][] {{1071, 430}, {540, 1000}, {498, 446}}) {
            AllTabsView.TopCropImageView preview = new AllTabsView.TopCropImageView(mActivity);
            preview.setImageBitmap(
                    android.graphics.Bitmap.createBitmap(
                            captured[0], captured[1], android.graphics.Bitmap.Config.ARGB_8888));
            layOut(preview, 498, 446);
            android.graphics.RectF image =
                    new android.graphics.RectF(
                            0,
                            0,
                            preview.getDrawable().getIntrinsicWidth(),
                            preview.getDrawable().getIntrinsicHeight());
            preview.getImageMatrix().mapRect(image);
            assertEquals(0, image.top, 0.01);
            assertTrue(image.bottom >= 445.99);
            assertTrue(image.left <= 0.01);
            assertTrue(image.right >= 497.99);
            assertEquals(498, image.left + image.right, 0.1);
        }
    }

    static void layOut(View view, int width, int height) {
        view.measure(
                View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, width, height);
    }

    private static void assertFills(RecyclerView pager, int position) {
        View page = pager.getLayoutManager().findViewByPosition(position);
        assertNotNull("page " + position + " isn't laid out", page);
        assertEquals(0, page.getLeft());
        assertEquals(pager.getWidth(), page.getRight());
    }

    private static final String PHONE = "w411dp-h891dp";

    /** Lays out and draws the window, as the frames after opening home do. */
    private static void drawFrames() {
        ShadowLooper.idleMainLooper(200, TimeUnit.MILLISECONDS);
    }

    private void manyTabs(int shown) {
        List<TabInfo> tabs = new ArrayList<>();
        for (int i = 0; i < 40; i++) {
            tabs.add(new TabInfo(i + 1, "https://t" + i + ".example/", "T" + i, false));
        }
        tabs.get(shown).active = true;
        doReturn(tabs).when(mShell).snapshot();
    }

    private static void assertInView(RecyclerView page, int position) {
        View tab = page.getLayoutManager().findViewByPosition(position);
        assertNotNull("item " + position + " isn't laid out", tab);
        assertTrue(tab.getTop() >= page.getPaddingTop());
        assertTrue(tab.getBottom() <= page.getHeight() - page.getPaddingBottom());
    }

    // Incognito's page is dark, so the accent is the dark one.
    @Test
    public void incognitoUsesTheDarkAccent() {
        doReturn(true).when(mSelector).isIncognitoSelected();
        doReturn(0).when(mIncognito).getCount();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        assertEquals(0xFF5581E7, view.accentForTesting());
        view.dismiss();
    }

    // A refresh while the view is open (a title loads, a hold-menu action) stays on the page in
    // view and doesn't scroll its tabs back to the top.
    @Test
    public void aRefreshStaysOnThePageInView() {
        doReturn("b").when(mShell).currentSpaceId();
        doReturn(new ArrayList<TabInfo>()).when(mShell).tabsOfSpace("a");
        ArrayList<TabInfo> many = new ArrayList<>();
        for (int i = 0; i < 60; i++) {
            many.add(new TabInfo(i, "https://t" + i + "/", "T" + i, false));
        }
        doReturn(many).when(mShell).snapshot();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        layOut(view);
        RecyclerView pager = pager(view);
        LinearLayoutManager pages = (LinearLayoutManager) pager.getLayoutManager();
        assertEquals(1, pages.findFirstVisibleItemPosition());
        RecyclerView page = (RecyclerView) pager.getChildAt(0);
        page.scrollBy(0, 2000);
        layOut(view);
        int scrolled =
                ((LinearLayoutManager) page.getLayoutManager()).findFirstVisibleItemPosition();
        assertTrue(scrolled > 0);

        view.refresh();
        layOut(view);
        assertEquals(1, pages.findFirstVisibleItemPosition());
        RecyclerView again = (RecyclerView) pager.getChildAt(0);
        assertEquals(
                scrolled,
                ((LinearLayoutManager) again.getLayoutManager()).findFirstVisibleItemPosition());
        view.dismiss();
    }

    // With no incognito tabs, the page's "New tab" opens one.
    @Test
    public void newTabOnTheEmptyIncognitoPageOpensAnIncognitoTab() {
        doReturn(true).when(mSelector).isIncognitoSelected();
        doReturn(0).when(mIncognito).getCount();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        RecyclerView.Adapter<?> page = pageAdapter(view, 0);
        assertEquals(1, page.getItemCount());
        View empty = bind(page, 0);
        empty.findViewWithTag("emptyAdd").performClick();
        verify(mShell).openNewTab(true);
        verify(mShell, never()).switchTo(anyString());
        // The shell then decides whether home stays (LbPhoneShell.homeActionDone).
        verify(mShell).homeActionDone();
    }

    // Picking a tab from a new tab's home: the shell settles home, then closes that new tab.
    @Test
    public void pickingATabFromANewTabsHomeClosesThatNewTab() {
        doReturn(7).when(mShell).shownTabId();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ true);
        // Space "a"'s page: "Pinned" (empty), "Tabs", then tab A's card.
        View card = bind(pageAdapter(view, 0), 2);
        card.performClick();
        org.mockito.InOrder order = org.mockito.Mockito.inOrder(mShell);
        order.verify(mShell).showTab("a", 0, "https://a/");
        order.verify(mShell).homeActionDone();
        order.verify(mShell).closeNewTabPage(7);
        view.dismiss();
    }

    // Picking a tab from home over a page closes nothing.
    @Test
    public void pickingATabFromHomeOverAPageClosesNothing() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        bind(pageAdapter(view, 0), 2).performClick();
        verify(mShell).showTab("a", 0, "https://a/");
        verify(mShell).homeActionDone();
        verify(mShell, never()).closeNewTabPage(org.mockito.ArgumentMatchers.anyInt());
        view.dismiss();
    }

    // A new tab's own home doesn't list that new tab.
    @Test
    public void aNewTabsHomeLeavesOutThatTab() {
        TabInfo shownNewTab = new TabInfo(2, "chrome-native://newtab/", "New tab", false);
        shownNewTab.active = true;
        doReturn(
                        new ArrayList<>(
                                Arrays.asList(
                                        new TabInfo(1, "https://a/", "A", false), shownNewTab)))
                .when(mShell)
                .snapshot();
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ true);
        // "Pinned", "Tabs", then A's card only.
        assertEquals(3, pageAdapter(view, 0).getItemCount());
        view.dismiss();
        view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        assertEquals(4, pageAdapter(view, 0).getItemCount());
        view.dismiss();
    }

    // A tab card's row, drawn again as a label, is a label's height, not a card's.
    @Test
    public void aCardRowReusedForALabelLosesTheCardHeight() {
        AllTabsView view = new AllTabsView(mActivity, mShell);
        view.show(/* forNewTab= */ false);
        // Space "a": "Pinned" (empty), the "Tabs" label, then tab A's card.
        RecyclerView.Adapter<RecyclerView.ViewHolder> page = pageAdapter(view, 0);
        assertEquals(3, page.getItemCount());
        RecyclerView parent = new RecyclerView(mActivity);
        RecyclerView.ViewHolder holder = page.createViewHolder(parent, 0);
        page.bindViewHolder(holder, 2);
        assertTrue(holder.itemView.getMinimumHeight() > 0);
        page.bindViewHolder(holder, 0);
        assertEquals(0, holder.itemView.getMinimumHeight());
        view.dismiss();
    }

    private static RecyclerView pager(AllTabsView view) {
        ViewGroup column = (ViewGroup) view.viewForTesting().getChildAt(0);
        return (RecyclerView) column.getChildAt(0);
    }

    /** The adapter of page `position`, bound outside the pager. */
    @SuppressWarnings("unchecked")
    private RecyclerView.Adapter<RecyclerView.ViewHolder> pageAdapter(
            AllTabsView view, int position) {
        RecyclerView pager = pager(view);
        RecyclerView.Adapter<RecyclerView.ViewHolder> pages =
                (RecyclerView.Adapter<RecyclerView.ViewHolder>) pager.getAdapter();
        RecyclerView.ViewHolder holder = pages.createViewHolder(pager, 0);
        pages.bindViewHolder(holder, position);
        return (RecyclerView.Adapter<RecyclerView.ViewHolder>)
                ((RecyclerView) holder.itemView).getAdapter();
    }

    @SuppressWarnings("unchecked")
    private View bind(RecyclerView.Adapter<?> adapter, int position) {
        RecyclerView.Adapter<RecyclerView.ViewHolder> rows =
                (RecyclerView.Adapter<RecyclerView.ViewHolder>) adapter;
        RecyclerView.ViewHolder holder = rows.createViewHolder(new RecyclerView(mActivity), 0);
        rows.bindViewHolder(holder, position);
        return holder.itemView;
    }

    /** Lays the view out at a phone's size, then runs what it posted. */
    static void layOut(AllTabsView view) {
        layOut(view.viewForTesting(), 1080, 1920);
        ShadowLooper.idleMainLooper(0, TimeUnit.MILLISECONDS);
    }
}
