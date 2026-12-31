// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;

import android.app.Activity;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.profiles.Profiles;

import java.util.Map;
import java.util.Set;

/** What a window had goes to the one made in its place, and to no other. */
@RunWith(BaseRobolectricTestRunner.class)
public class RemadeWindowsTest {
    @Before
    public void setUp() {
        RemadeWindows.clearForTesting();
    }

    private static Activity window(int task, String profile) {
        Activity window = mock(Activity.class);
        doReturn(task).when(window).getTaskId();
        Profiles.setWindowProfile(window, profile);
        return window;
    }

    private static RemadeWindows.Kept had(String profile, String space, int tab, boolean asleep) {
        LbPhoneShell.TabExtra extra = new LbPhoneShell.TabExtra();
        extra.asleep = asleep;
        return new RemadeWindows.Kept(profile, space, Map.of(tab, extra));
    }

    @Test
    public void theWindowMadeInItsPlaceTakesWhatAWindowHad() {
        RemadeWindows.Kept kept = had("Default", "a", 7, true);
        RemadeWindows.keep(window(1, "Default"), kept);
        assertTrue(kept.has(7));
        assertFalse(kept.has(8));
        Activity made = window(1, "Default");
        assertNull(RemadeWindows.of(window(2, "Default"), "Default"));
        // Looked at, it is still there; taken, it isn't.
        assertSame(kept, RemadeWindows.of(made, "Default"));
        assertTrue(RemadeWindows.sleeps(7));
        assertFalse(RemadeWindows.sleeps(8));
        assertSame(kept, RemadeWindows.take(made, "Default"));
        assertNull(RemadeWindows.of(made, "Default"));
        assertFalse(RemadeWindows.sleeps(7));
    }

    // A task whose window is another profile's now has nothing of it.
    @Test
    public void anotherProfilesWindowTakesNothing() {
        RemadeWindows.keep(window(1, "Default"), had("Default", "a", 7, false));
        assertNull(RemadeWindows.take(window(1, "Profile 1"), "Profile 1"));
        assertNull(RemadeWindows.of(window(1, "Default"), "Default"));
    }

    // A window still to come back is waited for while it is open, not once it is closed.
    @Test
    public void onlyAnOpenWindowIsWaitedFor() {
        RemadeWindows.Kept kept = had("Default", "a", 7, false);
        Activity old = window(1, "Default");
        RemadeWindows.keep(old, kept);
        doReturn(true).when(old).isDestroyed();
        Activity other = window(2, "Default");
        assertEquals(Set.of(), RemadeWindows.spacesComing(other));
        Activity made = window(1, "Default");
        assertEquals(Set.of("a"), RemadeWindows.spacesComing(other));
        assertEquals(Set.of(), RemadeWindows.spacesComing(made));
        doReturn(true).when(made).isFinishing();
        assertEquals(Set.of(), RemadeWindows.spacesComing(other));
    }

    @Test
    public void aSpaceThatTookAnotherIdIsFollowed() {
        RemadeWindows.Kept kept = had("Default", "a", 7, false);
        RemadeWindows.keep(window(1, "Default"), kept);
        RemadeWindows.followSpace("a", "g");
        assertEquals("g", kept.mSpaceId);
        RemadeWindows.followSpace("a", "h");
        assertEquals("g", kept.mSpaceId);
    }
}
