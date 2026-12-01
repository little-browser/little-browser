// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;

/**
 * The Java side of the load progress bridge: it hands the native side the line it keeps and takes
 * up the line that comes back. The rules are tested in lb-core and lb_unittests (load_progress).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class LoadProgressTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private LoadProgress.Natives mNatives;

    @Before
    public void setUp() {
        LoadProgressJni.setInstanceForTesting(mNatives);
    }

    @Test
    public void itKeepsTheLineTheRulesGive() {
        LoadProgress progress = new LoadProgress();
        assertFalse(progress.isVisible());
        doReturn(new double[] {1, 0.3, 0}).when(mNatives).reset(true, 0.3);
        progress.reset(true, 0.3);
        assertTrue(progress.isVisible());
        assertEquals(0.3, progress.fraction(), 0);
        assertFalse(progress.isFinishing());

        // The line it keeps goes back to the rules with the next load.
        doReturn(new double[] {1, 1, 1}).when(mNatives).update(true, 0.3, false, false, 1);
        progress.update(false, 1);
        verify(mNatives).update(true, 0.3, false, false, 1);
        assertTrue(progress.isFinishing());
        assertEquals(1, progress.fraction(), 0);

        doReturn(new double[] {0, 0, 0}).when(mNatives).fadedOut(true, 1, true);
        progress.fadedOut();
        assertFalse(progress.isVisible());
        assertFalse(progress.isFinishing());
    }

    @Test
    public void itsSizeAndTimesComeFromTheRules() {
        doReturn(2).when(mNatives).height();
        doReturn(200L).when(mNatives).growMs();
        doReturn(250L).when(mNatives).fadeMs();
        assertEquals(2, LoadProgress.heightDp());
        assertEquals(200L, LoadProgress.growMs());
        assertEquals(250L, LoadProgress.fadeMs());
    }
}
