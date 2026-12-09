// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.activity.ComponentActivity;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.spaces.ArchiveStore;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Archived tabs on a phone: its rows by day, a group as one row with its count, a tap restoring
 * the row and closing, ✕ removing a row, Clear archive emptying it, Done and Back closing, the
 * list following the archive while it shows.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class ArchivedTabsScreenTest {
    private ComponentActivity mActivity;
    private LbPhoneShellTest.FakeArchive mArchive;
    private final List<String[]> mRestored = new ArrayList<>();
    private final Map<String, String> mSpaces = new HashMap<>();

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(ComponentActivity.class).setup().get();
        mArchive = new LbPhoneShellTest.FakeArchive();
        ArchiveStore.setNativesForTesting(mArchive);
        mSpaces.put("a", "🏠 Personal");
    }

    private final List<ArchivedTabsScreen> mScreens = new ArrayList<>();

    // A screen left showing would go on watching the archive in later tests.
    @After
    public void tearDown() {
        for (ArchivedTabsScreen screen : mScreens) screen.dismiss();
    }

    private ArchivedTabsScreen screen(ArchivedTabsScreen.Host host) {
        ArchivedTabsScreen screen = new ArchivedTabsScreen(mActivity, "Default", mSpaces, host);
        mScreens.add(screen);
        return screen;
    }

    private static List<String> rowTitles(View root) {
        List<String> titles = new ArrayList<>();
        for (View row : rowViews(root)) titles.add(texts(row).get(0));
        return titles;
    }

    /** Taps the screen's {@code index}th row, as a finger does. */
    static void clickRow(ArchivedTabsScreen screen, int index) {
        rowViews(screen.viewForTesting()).get(index).performClick();
    }

    // The rows: views that are clickable lines of text, the ✕ beside each.
    static List<View> rowViews(View root) {
        List<View> rows = new ArrayList<>();
        collect(root, rows);
        return rows;
    }

    private static void collect(View view, List<View> rows) {
        if (view instanceof LinearLayout && view.isClickable() && view.getContentDescription() != null) {
            rows.add(view);
            return;
        }
        if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) collect(group.getChildAt(i), rows);
        }
    }

    private static List<String> texts(View view) {
        List<String> texts = new ArrayList<>();
        collectTexts(view, texts);
        return texts;
    }

    private static void collectTexts(View view, List<String> texts) {
        if (view instanceof TextView text) {
            texts.add(text.getText().toString());
        } else if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) collectTexts(group.getChildAt(i), texts);
        }
    }

    /** Taps the button labelled {@code label}. */
    static void clickButton(View root, String label) {
        button(root, label).performClick();
    }

    private static Button button(View root, String label) {
        List<Button> buttons = new ArrayList<>();
        collectButtons(root, buttons);
        for (Button button : buttons) {
            if (button.getText().toString().equals(label)) return button;
        }
        throw new AssertionError("no button " + label);
    }

    private static void collectButtons(View view, List<Button> buttons) {
        if (view instanceof Button button) {
            buttons.add(button);
        } else if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) collectButtons(group.getChildAt(i), buttons);
        }
    }

    private void giveArchive() {
        // Today: a lone tab; two days ago: a group of two, from a space that is gone.
        ArchiveStore.Entry lone = mArchive.put("t1", "https://www.news.example/", "a", "", 0);
        lone.displayTitle = "Morning news";
        ArchiveStore.Entry g1 = mArchive.put("t2", "https://trip.example/1", "gone", "g", 1);
        g1.daysAgo = 2;
        g1.displayTitle = "Flights";
        ArchiveStore.Entry g2 = mArchive.put("t3", "https://trip.example/2", "gone", "g", 1);
        g2.daysAgo = 2;
    }

    @Test
    public void rowsAreTabsOrGroupsUnderTheirDay() {
        giveArchive();
        List<ArchivedTabsScreen.Row> rows =
                ArchivedTabsScreen.rows(mActivity, ArchiveStore.read(), mSpaces);
        assertEquals(2, rows.size());
        assertEquals("Morning news", rows.get(0).title);
        assertEquals("news.example · 🏠 Personal", rows.get(0).subtitle);
        assertEquals("Today", rows.get(0).heading);
        assertArrayEquals(new String[] {"t1"}, rows.get(0).ids);
        assertEquals("Trip · 2 tabs", rows.get(1).title);
        // A group names its first tab; a space that is gone isn't named.
        assertEquals("Flights", rows.get(1).subtitle);
        assertArrayEquals(new String[] {"t2", "t3"}, rows.get(1).ids);
        assertEquals(
                ArchivedTabsScreen.dayHeading(mActivity, 2, g1Time()), rows.get(1).heading);
    }

    private long g1Time() {
        return mArchive.entries.get(1).archivedMs;
    }

    // A row's tabs needn't be side by side (sync can interleave two groups' tabs): still one row
    // each, where its first tab is, restoring all of its tabs.
    @Test
    public void aRowsTabsMakeOneRowWhereverTheyAre() {
        mArchive.put("t1", "https://a.example/1", "a", "g", 1);
        mArchive.put("t2", "https://b.example/1", "a", "h", 2);
        mArchive.put("t3", "https://a.example/2", "a", "g", 1);
        mArchive.put("t4", "https://b.example/2", "a", "h", 2);
        List<ArchivedTabsScreen.Row> rows =
                ArchivedTabsScreen.rows(mActivity, ArchiveStore.read(), mSpaces);
        assertEquals(2, rows.size());
        assertEquals("Trip · 2 tabs", rows.get(0).title);
        assertArrayEquals(new String[] {"t1", "t3"}, rows.get(0).ids);
        assertArrayEquals(new String[] {"t2", "t4"}, rows.get(1).ids);
    }

    // One tab is "1 tab"; a group with no name is "Group", as on the desktop.
    @Test
    public void aGroupsTitleCountsItsTabsAndNamesAnUnnamedOneGroup() {
        ArchiveStore.Entry lone = mArchive.put("t1", "https://a.example/", "a", "g", 1);
        lone.groupTitle = "";
        lone.displayTitle = "A page";
        List<ArchivedTabsScreen.Row> rows =
                ArchivedTabsScreen.rows(mActivity, ArchiveStore.read(), mSpaces);
        assertEquals("Group · 1 tab", rows.get(0).title);
        assertEquals("A page · 🏠 Personal", rows.get(0).subtitle);
    }

    @Test
    public void aDaysRowsShareOneHeading() {
        mArchive.put("t1", "https://a.example/", "a", "", 0);
        mArchive.put("t2", "https://b.example/", "a", "", 1);
        List<ArchivedTabsScreen.Row> rows =
                ArchivedTabsScreen.rows(mActivity, ArchiveStore.read(), mSpaces);
        assertEquals("Today", rows.get(0).heading);
        assertNull(rows.get(1).heading);
    }

    @Test
    public void headingsSayTodayYesterdayOrTheDate() {
        assertEquals("Today", ArchivedTabsScreen.dayHeading(mActivity, 0, 0));
        assertEquals("Yesterday", ArchivedTabsScreen.dayHeading(mActivity, 1, 0));
        String date = ArchivedTabsScreen.dayHeading(mActivity, 5, 1_700_000_000_000L);
        assertFalse(date.isEmpty());
        assertFalse(date.equals("Today") || date.equals("Yesterday"));
    }

    @Test
    public void tappingARowRestoresItAndCloses() {
        giveArchive();
        ArchivedTabsScreen screen = screen(ids -> mRestored.add(ids));
        screen.show();
        assertTrue(screen.isShown());
        clickRow(screen, 1);
        assertEquals(1, mRestored.size());
        assertArrayEquals(new String[] {"t2", "t3"}, mRestored.get(0));
        assertFalse(screen.isShown());
    }

    @Test
    public void removingARowAndClearingTheArchive() {
        giveArchive();
        ArchivedTabsScreen screen = screen(mRestored::add);
        screen.show();
        View root = screen.viewForTesting();
        List<Button> removes = new ArrayList<>();
        collectButtons(root, removes);
        removes.removeIf(b -> !b.getText().toString().equals("✕"));
        assertEquals(2, removes.size());
        assertEquals("Remove Morning news from archive", removes.get(0).getContentDescription());
        removes.get(0).performClick();
        assertEquals(Arrays.asList("https://trip.example/1", "https://trip.example/2"), mArchive.archivedUrls());
        assertEquals(1, rowViews(root).size());
        button(root, "Clear archive").performClick();
        assertTrue(mArchive.entries.isEmpty());
        assertTrue(texts(root).contains(mActivity.getString(R.string.lb_archived_empty)));
        assertTrue(mRestored.isEmpty());
        assertTrue(screen.isShown());
    }

    // While it shows, the list follows the archive (an archive pass, sync, another window); once
    // closed, it stops watching.
    @Test
    public void theListFollowsTheArchiveWhileItShows() {
        mArchive.put("t1", "https://a.example/", "a", "", 1).displayTitle = "First";
        ArchivedTabsScreen screen = screen(mRestored::add);
        screen.show();
        View root = screen.viewForTesting();
        assertEquals(Arrays.asList("First"), rowTitles(root));
        mArchive.put("t2", "https://b.example/", "a", "", 2).displayTitle = "Second";
        ArchiveStore.onChanged();
        assertEquals(Arrays.asList("First", "Second"), rowTitles(root));
        screen.dismiss();
        mArchive.entries.clear();
        ArchiveStore.onChanged();
        assertEquals(2, rowViews(root).size());
    }

    // A row that restores nothing (its tabs left the archive meanwhile) leaves the screen up,
    // showing what is left.
    @Test
    public void aRowThatRestoresNothingLeavesTheScreenUp() {
        mArchive.put("t1", "https://a.example/", "a", "", 1).displayTitle = "First";
        mArchive.put("t2", "https://b.example/", "a", "", 2).displayTitle = "Second";
        ArchivedTabsScreen screen =
                screen(
                        ids -> {
                            mRestored.add(ids);
                            return false;
                        });
        screen.show();
        // Gone elsewhere, with no word to the list yet.
        mArchive.entries.remove(0);
        clickRow(screen, 0);
        assertEquals(1, mRestored.size());
        assertTrue(screen.isShown());
        assertEquals(Arrays.asList("Second"), rowTitles(screen.viewForTesting()));
    }

    @Test
    public void doneAndBackClose() {
        ArchivedTabsScreen screen = screen(mRestored::add);
        screen.show();
        assertTrue(texts(screen.viewForTesting()).contains(mActivity.getString(R.string.lb_archived_empty)));
        button(screen.viewForTesting(), "Done").performClick();
        assertFalse(screen.isShown());
        screen.show();
        mActivity.getOnBackPressedDispatcher().onBackPressed();
        assertFalse(screen.isShown());
    }
}
