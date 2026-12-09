// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import androidx.preference.PreferenceFragmentCompat;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.spaces.ArchiveStore;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.List;

/**
 * Settings › Spaces: which options a space gets, what the moves and Delete do, and its rows in
 * cards.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class SpacesSettingsTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private SpaceStore.Natives mStore;
    @Mock private LbPhoneShell mShell;
    @Mock private Profiles.Natives mProfiles;

    private final Space mWork = new Space("b", "Work", "💼", 30, "Default");

    @Before
    public void setUp() {
        SpaceStore.setNativesForTesting(mStore);
    }

    @Test
    public void aSpaceInTheMiddleCanMoveBothWays() {
        assertEquals(
                List.of(
                        SpacesSettings.RENAME,
                        SpacesSettings.ICON,
                        SpacesSettings.COLOUR,
                        SpacesSettings.MOVE_UP,
                        SpacesSettings.MOVE_DOWN),
                SpacesSettings.options(1, 3, false));
    }

    @Test
    public void theEndsMoveOneWayAndDeleteOnlyWhenAllowed() {
        List<Integer> first = SpacesSettings.options(0, 2, true);
        assertFalse(first.contains(SpacesSettings.MOVE_UP));
        assertTrue(first.contains(SpacesSettings.MOVE_DOWN));
        assertTrue(first.contains(SpacesSettings.DELETE));
        List<Integer> last = SpacesSettings.options(1, 2, false);
        assertTrue(last.contains(SpacesSettings.MOVE_UP));
        assertFalse(last.contains(SpacesSettings.MOVE_DOWN));
        assertFalse(last.contains(SpacesSettings.DELETE));
        // A lone space neither moves nor goes.
        assertEquals(
                List.of(SpacesSettings.RENAME, SpacesSettings.ICON, SpacesSettings.COLOUR),
                SpacesSettings.options(0, 1, false));
    }

    @Test
    public void everyOptionHasALabel() {
        assertEquals(R.string.lb_rename_space, SpacesSettings.labelOf(SpacesSettings.RENAME));
        assertEquals(R.string.lb_move_up, SpacesSettings.labelOf(SpacesSettings.MOVE_UP));
        assertEquals(R.string.lb_move_down, SpacesSettings.labelOf(SpacesSettings.MOVE_DOWN));
        assertEquals(R.string.lb_delete_space, SpacesSettings.labelOf(SpacesSettings.DELETE));
    }

    @Test
    public void theArchiveRowNamesTheSetting() {
        assertEquals(R.string.lb_archive_day, SpacesSettings.archiveLabelOf(ArchiveStore.DAY));
        assertEquals(R.string.lb_archive_week, SpacesSettings.archiveLabelOf(ArchiveStore.WEEK));
        assertEquals(R.string.lb_archive_month, SpacesSettings.archiveLabelOf(ArchiveStore.MONTH));
        assertEquals(R.string.lb_archive_never, SpacesSettings.archiveLabelOf(ArchiveStore.NEVER));
        assertEquals(R.string.lb_archive_week, SpacesSettings.archiveLabelOf(9));
    }

    @Test
    public void aRowShowsTheIconAndName() {
        assertEquals("💼  Work", SpacesSettings.titleOf(mWork));
    }

    @Test
    public void movingUpAndDownGoesToTheStore() {
        assertTrue(SpacesSettings.apply(SpacesSettings.MOVE_UP, mWork, 1, null));
        verify(mStore).move("b", 0);
        assertTrue(SpacesSettings.apply(SpacesSettings.MOVE_DOWN, mWork, 1, null));
        verify(mStore).move("b", 2);
    }

    @Test
    public void deleteGoesThroughAWindowThatCanMoveOffTheSpace() {
        assertFalse(SpacesSettings.apply(SpacesSettings.DELETE, mWork, 1, null));
        assertFalse(SpacesSettings.apply(SpacesSettings.DELETE, mWork, 1, mShell));
        verify(mShell, never()).deleteSpace(any());
        doReturn(true).when(mShell).canDeleteSpace("b");
        assertTrue(SpacesSettings.apply(SpacesSettings.DELETE, mWork, 1, mShell));
        verify(mShell).deleteSpace("b");
        verify(mStore, never()).move(any(), anyInt());
    }

    @Test
    public void rowsBuiltAgainAreGroupedIntoCardsAgain() {
        Profiles.setNativesForTesting(mProfiles);
        doReturn(new String[] {"Default"}).when(mProfiles).dirs();
        doReturn(new String[] {""}).when(mProfiles).names();
        doReturn(new String[] {"a", "b"}).when(mStore).ids();
        doReturn(new String[] {"Personal", "Work"}).when(mStore).names();
        doReturn(new String[] {"🏠", "💼"}).when(mStore).spaceIcons();
        doReturn(new int[] {220, 30}).when(mStore).hues();
        doReturn(new String[] {"Default", "Default"}).when(mStore).profiles();

        LbPhoneShellTest.FakeArchive archive = new LbPhoneShellTest.FakeArchive();
        archive.setting = ArchiveStore.MONTH;
        ArchiveStore.setNativesForTesting(archive);

        SpacesSettings page = new SpacesSettings();
        List<PreferenceFragmentCompat> updates = new SettingsPageHost(page).updates;
        assertFalse(updates.isEmpty());
        assertEquals("💼  Work", page.findPreference("space_b").getTitle());
        // Below the spaces, the auto-archive setting as it is.
        assertEquals("Archive unused tabs after", page.findPreference("auto_archive").getTitle());
        assertEquals("30 days", page.findPreference("auto_archive").getSummary());

        // Back in front, it builds its rows again (a window may have changed the spaces).
        int shown = updates.size();
        page.onResume();
        assertEquals(shown + 1, updates.size());
    }
}
