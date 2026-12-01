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

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.List;

/** Settings › Spaces: which options a space gets, and what the moves and Delete do. */
@RunWith(BaseRobolectricTestRunner.class)
public class SpacesSettingsTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private SpaceStore.Natives mStore;
    @Mock private LbPhoneShell mShell;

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
}
