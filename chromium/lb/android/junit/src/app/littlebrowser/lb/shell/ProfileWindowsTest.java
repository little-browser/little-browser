// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.doThrow;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.verify;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.Context;
import android.content.SharedPreferences;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

import java.util.List;
import java.util.Set;

/** A profile's window is remembered, so it opens again with its tabs, unless it was reused. */
@RunWith(BaseRobolectricTestRunner.class)
public class ProfileWindowsTest {
    private SharedPreferences mPrefs;

    @Before
    public void setUp() {
        mPrefs =
                ApplicationProvider.getApplicationContext()
                        .getSharedPreferences("profile_windows_test", Context.MODE_PRIVATE);
        mPrefs.edit().clear().commit();
    }

    @Test
    public void aProfilesWindowIsRememberedPerProfile() {
        assertEquals(ProfileWindows.NONE, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of()));
        ProfileWindows.remember(mPrefs, "Profile 1", 3);
        ProfileWindows.remember(mPrefs, "Default", 0);
        assertEquals(3, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of()));
        assertEquals(0, ProfileWindows.windowOf(mPrefs, "Default", Set.of()));
        // A later window replaces it; "no window" doesn't.
        ProfileWindows.remember(mPrefs, "Profile 1", 5);
        ProfileWindows.remember(mPrefs, "Profile 1", ProfileWindows.NONE);
        assertEquals(5, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of()));
    }

    @Test
    public void aWindowAnotherProfileHasNowIsntReopened() {
        ProfileWindows.remember(mPrefs, "Profile 1", 3);
        assertEquals(ProfileWindows.NONE, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of(3)));
        assertEquals(3, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of(0, 4)));
    }

    @Test
    public void aWindowIdHandedOutAgainIsOnlyTheNewProfilesNow() {
        ProfileWindows.remember(mPrefs, "Profile 1", 3);
        ProfileWindows.remember(mPrefs, "Profile 2", 4);
        // Chromium gives Profile 1's old window id to Default's window.
        ProfileWindows.remember(mPrefs, "Default", 3);
        assertEquals(3, ProfileWindows.windowOf(mPrefs, "Default", Set.of()));
        assertEquals(ProfileWindows.NONE, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of()));
        assertEquals(4, ProfileWindows.windowOf(mPrefs, "Profile 2", Set.of()));
        // Remembering a profile's own window again keeps it.
        ProfileWindows.remember(mPrefs, "Default", 3);
        assertEquals(3, ProfileWindows.windowOf(mPrefs, "Default", Set.of()));
    }

    // Two windows of a profile are both its own, though it opens the last one again.
    @Test
    public void aWindowIsOfTheProfileThatHadItLast() {
        assertNull(ProfileWindows.profileOf(mPrefs, 3));
        ProfileWindows.remember(mPrefs, "Profile 1", 3);
        ProfileWindows.remember(mPrefs, "Profile 1", 12);
        ProfileWindows.remember(mPrefs, "Default", 0);
        assertEquals("Profile 1", ProfileWindows.profileOf(mPrefs, 3));
        assertEquals("Profile 1", ProfileWindows.profileOf(mPrefs, 12));
        assertEquals("Default", ProfileWindows.profileOf(mPrefs, 0));
        assertNull(ProfileWindows.profileOf(mPrefs, 4));
        assertNull(ProfileWindows.profileOf(mPrefs, ProfileWindows.NONE));
        assertEquals(12, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of()));
        // Another profile has the window from here on.
        ProfileWindows.starts(mPrefs, "Default", 12);
        assertEquals("Default", ProfileWindows.profileOf(mPrefs, 12));
        assertEquals(ProfileWindows.NONE, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of()));
        assertEquals(0, ProfileWindows.windowOf(mPrefs, "Default", Set.of()));
    }

    // Before a window had a record of its own, only its profile's told whose it was.
    @Test
    public void aWindowNotOpenedSinceTheUpdateIsOfTheProfileThatHadItLast() {
        mPrefs.edit().putInt(ProfileWindows.KEY_PREFIX + "Profile 1", 3).apply();
        assertEquals("Profile 1", ProfileWindows.profileOf(mPrefs, 3));
        ProfileWindows.profileDeleted(mPrefs, "Profile 1");
        assertEquals(List.of(3), ProfileWindows.deletedWindows(mPrefs));
    }

    // Every window of a deleted profile is to go, until Chromium has forgotten it.
    @Test
    public void aDeletedProfilesWindowsAreToGo() {
        ProfileWindows.remember(mPrefs, "Profile 1", 3);
        ProfileWindows.remember(mPrefs, "Profile 1", 12);
        ProfileWindows.remember(mPrefs, "Default", 0);
        assertEquals(List.of(), ProfileWindows.deletedWindows(mPrefs));
        ProfileWindows.profileDeleted(mPrefs, "Profile 1");
        assertEquals(Set.of(3, 12), Set.copyOf(ProfileWindows.deletedWindows(mPrefs)));
        assertEquals(ProfileWindows.DELETED, ProfileWindows.profileOf(mPrefs, 3));
        assertEquals("Default", ProfileWindows.profileOf(mPrefs, 0));
        assertEquals(ProfileWindows.NONE, ProfileWindows.windowOf(mPrefs, "Profile 1", Set.of()));
        ProfileWindows.gone(mPrefs, 3);
        assertEquals(List.of(12), ProfileWindows.deletedWindows(mPrefs));
        assertNull(ProfileWindows.profileOf(mPrefs, 3));
    }

    private static ActivityManager.AppTask task(int id) {
        ActivityManager.AppTask task = mock(ActivityManager.AppTask.class);
        ActivityManager.RecentTaskInfo info = new ActivityManager.RecentTaskInfo();
        info.taskId = id;
        doReturn(info).when(task).getTaskInfo();
        return task;
    }

    private static Activity window(ActivityManager manager, int taskId) {
        Activity activity = mock(Activity.class);
        doReturn(manager).when(activity).getSystemService(Context.ACTIVITY_SERVICE);
        doReturn(taskId).when(activity).getTaskId();
        return activity;
    }

    @Test
    public void aTaskThatGoesAwayWhileRecentsIsSetIsSkipped() {
        ActivityManager manager = mock(ActivityManager.class);
        ActivityManager.AppTask front = task(1);
        ActivityManager.AppTask gone = task(2);
        ActivityManager.AppTask other = task(3);
        // The system throws for a task removed after getAppTasks().
        doThrow(new IllegalArgumentException("Unable to find task ID 2"))
                .when(gone)
                .setExcludeFromRecents(true);
        doReturn(List.of(front, gone, other)).when(manager).getAppTasks();
        Activity frontWindow = window(manager, 1);

        ProfileWindows.listOnlyInRecents(
                frontWindow, List.of(frontWindow, window(manager, 2), window(manager, 3)));

        verify(front).setExcludeFromRecents(false);
        verify(other).setExcludeFromRecents(true);
    }

    // A profile's window that was asked for and isn't up yet isn't opened again; one that never
    // came up is, after a while.
    @Test
    public void aWindowOnItsWayIsntOpenedAgain() {
        assertFalse(ProfileWindows.stillOpening(null, 1000));
        assertTrue(ProfileWindows.stillOpening(1000L, 1000));
        assertTrue(ProfileWindows.stillOpening(1000L, 1000 + ProfileWindows.OPENING_MS - 1));
        assertFalse(ProfileWindows.stillOpening(1000L, 1000 + ProfileWindows.OPENING_MS));
    }
}
