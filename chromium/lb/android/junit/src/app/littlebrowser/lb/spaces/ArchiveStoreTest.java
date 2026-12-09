// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.spaces;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.content_public.browser.WebContents;

import app.littlebrowser.lb.spaces.ArchiveStore.Entry;
import app.littlebrowser.lb.spaces.SpaceStore.SavedTab;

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
        doReturn(new String[] {"t1", "t2", "t3"}).when(mNatives).ids();
        doReturn(new String[] {"https://a.example/", "https://b.example/", "https://c.example/"})
                .when(mNatives)
                .urls();
        doReturn(new String[] {"A", "B", "C"}).when(mNatives).titles();
        doReturn(new String[] {"Mine", "", ""}).when(mNatives).names();
        doReturn(new String[] {"Mine", "B", "C"}).when(mNatives).displayTitles();
        doReturn(new String[] {"s1", "s2", "s2"}).when(mNatives).spaces();
        doReturn(new String[] {"", "g", "g"}).when(mNatives).groupIds();
        doReturn(new String[] {"", "Trip", "Trip"}).when(mNatives).groupTitles();
        doReturn(new int[] {0, 4, 4}).when(mNatives).groupColors();
        doReturn(new long[] {300L, 200L, 200L}).when(mNatives).archivedMs();
        doReturn(new int[] {0, 1, 1}).when(mNatives).rows();
        doReturn(new int[] {0, 2, 2}).when(mNatives).daysAgo();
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

    @Test
    public void aRowsIdsAreItsTabs() {
        giveArchive();
        List<Entry> archive = ArchiveStore.read();
        assertArrayEquals(new String[] {"t1"}, ArchiveStore.rowIds(archive, 0));
        assertArrayEquals(new String[] {"t2", "t3"}, ArchiveStore.rowIds(archive, 1));
        assertEquals(0, ArchiveStore.rowIds(archive, 5).length);
    }

    @Test
    public void anEntryComesBackAsATodayTabKeepingItsIdAndGroup() {
        giveArchive();
        SavedTab tab = ArchiveStore.read().get(1).restored();
        assertEquals("https://b.example/", tab.url);
        assertEquals("B", tab.title);
        assertFalse(tab.pinned);
        assertEquals("g", tab.groupId);
        assertEquals("Trip", tab.groupTitle);
        assertEquals(4, tab.groupColor);
        assertEquals("t2", tab.syncId);
        assertEquals("Mine", ArchiveStore.read().get(0).restored().name);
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
        ArchiveStore.add("s1", Arrays.asList(lone, grouped));
        verify(mNatives)
                .add(
                        "s1",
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
        String[] ids = {"t1"};
        ArchiveStore.remove(ids);
        verify(mNatives).remove(ids);
        ArchiveStore.clear();
        verify(mNatives).clear();
        WebContents contents = mock(WebContents.class);
        doReturn(true).when(mNatives).isAudible(contents);
        assertTrue(ArchiveStore.isAudible(contents));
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
