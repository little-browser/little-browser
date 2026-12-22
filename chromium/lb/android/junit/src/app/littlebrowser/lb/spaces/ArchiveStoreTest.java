// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.spaces;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.anyLong;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.atLeastOnce;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.content_public.browser.WebContents;

import app.littlebrowser.lb.spaces.ArchiveStore.Entry;
import app.littlebrowser.lb.spaces.SpaceStore.SavedTab;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * The Java side of the archive's bridge, over a mocked native side; the store and its rules are
 * tested in lb_unittests (archive_store_unittest.cc) and lb-core (archive.rs).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class ArchiveStoreTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private ArchiveStore.Natives mNatives;

    @Before
    public void setUp() {
        ArchiveStore.setNativesForTesting(mNatives);
    }

    // A lone tab, then a group of two archived together.
    private void giveArchive() {
        doReturn(new String[] {"t1", "t2", "t3"}).when(mNatives).ids(anyLong());
        doReturn(new String[] {"https://a.example/", "https://b.example/", "https://c.example/"})
                .when(mNatives)
                .urls(anyLong());
        doReturn(new String[] {"A", "B", "C"}).when(mNatives).titles(anyLong());
        doReturn(new String[] {"Mine", "", ""}).when(mNatives).names(anyLong());
        doReturn(new String[] {"Mine", "B", "C"}).when(mNatives).displayTitles(anyLong());
        doReturn(new String[] {"s1", "s2", "s2"}).when(mNatives).spaces(anyLong());
        doReturn(new String[] {"", "g", "g"}).when(mNatives).groupIds(anyLong());
        doReturn(new String[] {"", "Trip", "Trip"}).when(mNatives).groupTitles(anyLong());
        doReturn(new int[] {0, 4, 4}).when(mNatives).groupColors(anyLong());
        doReturn(new long[] {300L, 200L, 200L}).when(mNatives).archivedMs(anyLong());
        doReturn(new int[] {0, 1, 1}).when(mNatives).rows(anyLong());
        doReturn(new int[] {0, 2, 2}).when(mNatives).daysAgo(anyLong());
    }

    @Test
    public void theArchiveArrivesWithEachEntrysRow() {
        giveArchive();
        List<Entry> entries = ArchiveStore.read();
        assertEquals(3, entries.size());
        Entry lone = entries.get(0);
        assertEquals("t1", lone.id);
        assertEquals("https://a.example/", lone.url);
        assertEquals("A", lone.title);
        assertEquals("Mine", lone.name);
        assertEquals("Mine", lone.displayTitle);
        assertEquals("s1", lone.space);
        assertFalse(lone.inGroup());
        assertEquals(300L, lone.archivedMs);
        assertEquals(0, lone.row);
        assertEquals(0, lone.daysAgo);
        Entry grouped = entries.get(2);
        assertTrue(grouped.inGroup());
        assertEquals("Trip", grouped.groupTitle);
        assertEquals(4, grouped.groupColor);
        assertEquals(1, grouped.row);
        assertEquals(2, grouped.daysAgo);
    }

    // Every part of the archive is read as of one moment: lb-core drops entries as they expire,
    // and a moment per part could drop one from some parts only.
    @Test
    public void everyPartIsReadAsOfOneMoment() {
        giveArchive();
        long before = System.currentTimeMillis();
        ArchiveStore.read();
        ArgumentCaptor<Long> first = ArgumentCaptor.forClass(Long.class);
        verify(mNatives).ids(first.capture());
        long now = first.getValue();
        assertTrue(now >= before);
        verify(mNatives).urls(now);
        verify(mNatives).titles(now);
        verify(mNatives).names(now);
        verify(mNatives).displayTitles(now);
        verify(mNatives).spaces(now);
        verify(mNatives).groupIds(now);
        verify(mNatives).groupTitles(now);
        verify(mNatives).groupColors(now);
        verify(mNatives).archivedMs(now);
        verify(mNatives).rows(now);
        verify(mNatives).daysAgo(now);
    }

    // Parts that differ in length (an entry gone between two reads) give the entries all of them
    // have, never an index out of bounds.
    @Test
    public void partsOfDifferentLengthsGiveTheEntriesAllHave() {
        giveArchive();
        doReturn(new int[] {0, 1}).when(mNatives).rows(anyLong());
        doReturn(new String[] {"Mine", "B", "C", "D"}).when(mNatives).displayTitles(anyLong());
        List<Entry> entries = ArchiveStore.read();
        assertEquals(2, entries.size());
        assertEquals("t2", entries.get(1).id);
    }

    // A window's profile's archive: the entries the shared rule lists for it, as of the same
    // moment as the rest.
    @Test
    public void aProfilesArchiveIsTheEntriesTheRuleLists() {
        giveArchive();
        doReturn(new String[] {"t3", "t1"}).when(mNatives).idsOfProfile(anyLong(), eq("Default"));
        List<Entry> entries = ArchiveStore.readForProfile("Default");
        assertEquals(2, entries.size());
        assertEquals("t1", entries.get(0).id);
        assertEquals("t3", entries.get(1).id);
        ArgumentCaptor<Long> now = ArgumentCaptor.forClass(Long.class);
        verify(mNatives).idsOfProfile(now.capture(), eq("Default"));
        verify(mNatives).ids(now.getValue());
    }

    // Watching the archive starts the native side's watch, and each change runs every watcher
    // until it stops watching.
    @Test
    public void watchersHearOfEachChange() {
        List<String> heard = new ArrayList<>();
        Runnable one = () -> heard.add("one");
        Runnable two = () -> heard.add("two");
        ArchiveStore.addObserver(one);
        ArchiveStore.addObserver(two);
        verify(mNatives, atLeastOnce()).observe();
        ArchiveStore.onChanged();
        assertEquals(Arrays.asList("one", "two"), heard);
        ArchiveStore.removeObserver(one);
        ArchiveStore.onChanged();
        assertEquals(Arrays.asList("one", "two", "two"), heard);
        ArchiveStore.removeObserver(two);
        ArchiveStore.onChanged();
        assertEquals(3, heard.size());
    }

    @Test
    public void aRowsIdsAreItsTabs() {
        giveArchive();
        List<Entry> archive = ArchiveStore.read();
        assertArrayEquals(new String[] {"t1"}, ArchiveStore.rowIds(archive, 0));
        assertArrayEquals(new String[] {"t2", "t3"}, ArchiveStore.rowIds(archive, 1));
        assertEquals(0, ArchiveStore.rowIds(archive, 5).length);
    }

    // Entries come back as today tabs with the ids lb-core's RestoredTabsOf gives (a new sync id
    // each, a group's tabs one new group id), their names, titles and group looks kept.
    @Test
    public void entriesComeBackAsTodayTabsWithNewIds() {
        giveArchive();
        doReturn(new String[] {"n1", "", "n2", "G", "n3", "G"})
                .when(mNatives)
                .restoredIds(new String[] {"", "g", "g"});
        List<SavedTab> tabs = ArchiveStore.restoredTabs(ArchiveStore.read());
        assertEquals(3, tabs.size());
        SavedTab lone = tabs.get(0);
        assertEquals("n1", lone.syncId);
        assertEquals("", lone.groupId);
        assertEquals("Mine", lone.name);
        SavedTab tab = tabs.get(1);
        assertEquals("https://b.example/", tab.url);
        assertEquals("B", tab.title);
        assertFalse(tab.pinned);
        assertEquals("n2", tab.syncId);
        assertEquals("G", tab.groupId);
        assertEquals("Trip", tab.groupTitle);
        assertEquals(4, tab.groupColor);
        assertEquals("G", tabs.get(2).groupId);
    }

    @Test
    public void addedTabsCrossAsParallelArrays() {
        SavedTab lone = new SavedTab("https://a.example/", "A", false);
        lone.name = "Mine";
        lone.syncId = "t1";
        SavedTab grouped = new SavedTab("https://b.example/", "B", false);
        grouped.groupId = "g";
        grouped.groupTitle = "Trip";
        grouped.groupColor = 4;
        ArchiveStore.add("s1", "Profile 1", Arrays.asList(lone, grouped));
        verify(mNatives)
                .add(
                        "s1",
                        "Profile 1",
                        new String[] {"https://a.example/", "https://b.example/"},
                        new String[] {"A", "B"},
                        new String[] {"Mine", ""},
                        new String[] {"", "g"},
                        new String[] {"", "Trip"},
                        new int[] {0, 4},
                        new String[] {"t1", ""});
    }

    @Test
    public void theRulesAndEditsAreTheNativeSides() {
        String[] groups = {"", "g"};
        long[] used = {1L, 2L};
        boolean[] inUse = {false, true};
        boolean[] go = {true, false};
        doReturn(go).when(mNatives).toArchive(groups, used, inUse);
        assertSame(go, ArchiveStore.toArchive(groups, used, inUse));
        boolean[] now = {true, true};
        doReturn(now).when(mNatives).toArchiveNow(groups, inUse);
        assertSame(now, ArchiveStore.toArchiveNow(groups, inUse));
        doReturn(2).when(mNatives).archiveSavedTabs("s2");
        assertEquals(2, ArchiveStore.archiveSavedTabs("s2"));
        doReturn(3).when(mNatives).archiveSavedTabsNow("s2");
        assertEquals(3, ArchiveStore.archiveSavedTabsNow("s2"));
        String[] ids = {"t1"};
        ArchiveStore.remove(ids);
        verify(mNatives).remove(ids);
        ArchiveStore.clear();
        verify(mNatives).clear();
        WebContents contents = mock(WebContents.class);
        doReturn(true).when(mNatives).todayTabInUse(contents, false);
        assertTrue(ArchiveStore.todayTabInUse(contents, false));
        // A tab with no page yet crosses as null: the rule asks only whether it is shown.
        doReturn(true).when(mNatives).todayTabInUse(null, true);
        assertTrue(ArchiveStore.todayTabInUse(null, true));
        assertFalse(ArchiveStore.todayTabInUse(null, false));
    }

    @Test
    public void theSettingAndTheQuestion() {
        doReturn(ArchiveStore.MONTH).when(mNatives).setting();
        assertEquals(ArchiveStore.MONTH, ArchiveStore.setting());
        ArchiveStore.setSetting(ArchiveStore.NEVER);
        verify(mNatives).setSetting(ArchiveStore.NEVER);
        doReturn(true).when(mNatives).shouldAsk();
        assertTrue(ArchiveStore.shouldAsk());
        ArchiveStore.markAsked();
        verify(mNatives).markAsked();
        assertArrayEquals(
                new int[] {0, 1, 2, 3},
                new int[] {
                    ArchiveStore.DAY, ArchiveStore.WEEK, ArchiveStore.MONTH, ArchiveStore.NEVER
                });
    }
}
