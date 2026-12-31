// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.verifyNoMoreInteractions;

import android.app.Activity;
import android.content.Intent;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.util.ReflectionHelpers;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.ChromeTabbedActivity;
import org.chromium.chrome.browser.app.tabmodel.DefaultPersistentStoreMigrationManager;
import org.chromium.chrome.browser.dragdrop.DragAndDropLauncherActivity;
import org.chromium.chrome.browser.multiwindow.MultiInstanceManager;
import org.chromium.chrome.browser.multiwindow.MultiWindowUtils;
import org.chromium.chrome.browser.tabmodel.PersistentStoreMigrationManager;
import org.chromium.chrome.browser.tabmodel.TabbedModeTabPersistencePolicy;
import org.chromium.chrome.browser.tabpersistence.TabStateDirectory;
import org.chromium.chrome.browser.tabwindow.TabWindowManager;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.shell.LbPhoneShell;

import java.io.File;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;

/** Chromium's browser windows and our profiles (android/patches/profile-windows.patch). */
@RunWith(BaseRobolectricTestRunner.class)
public class ProfileWindowsPatchTest {
    @After
    public void tearDown() {
        LbPhoneShell.setWindowIdLookup(null);
        LbPhoneShell.setProfileWindowOpener(null);
        LbPhoneShell.setWindowCloser(null);
    }

    // One of the windows Chromium has is of the profile that had it; a new one, whose id was
    // another's, isn't, and gets none of its tabs.
    @Test
    public void aWindowStartsInTheProfileThatHadItsTabs() throws Exception {
        MultiWindowUtils.setMultiInstanceApi31EnabledForTesting(true);
        had(4, "Profile 1");
        had(5, "Profile 1");
        chromiumHas(4);
        File four = tabList(4);
        File five = tabList(5);
        assertEquals("Profile 1", Profiles.ofWindow(started(4)));
        assertEquals("Default", Profiles.ofWindow(started(5)));
        assertTrue(four.exists());
        assertFalse(five.exists());
    }

    // After an upgrade to an Android that gives a browser several windows, Chromium has a record of
    // none yet: the first to start is the one there was.
    @Test
    public void theOnlyWindowKeepsItsTabsOnceThereCanBeSeveral() throws Exception {
        MultiWindowUtils.setMultiInstanceApi31EnabledForTesting(false);
        File list = tabList(0);
        assertEquals("Default", Profiles.ofWindow(started(0)));
        chromiumHas();
        MultiWindowUtils.setMultiInstanceApi31EnabledForTesting(true);
        assertEquals("Default", Profiles.ofWindow(started(0)));
        assertTrue(list.exists());
    }

    @Test
    public void theOnlyWindowADeviceHasIsTheDefaultProfiles() throws Exception {
        MultiWindowUtils.setMultiInstanceApi31EnabledForTesting(false);
        File list = tabList(0);
        assertEquals("Default", Profiles.ofWindow(started(0)));
        assertTrue(list.exists());
        had(0, "Profile 1");
        assertEquals("Default", Profiles.ofWindow(started(0)));
        assertFalse(list.exists());
    }

    // Chromium closes a deleted profile's windows for good, where it can have several.
    @Test
    public void aDeletedProfilesWindowsCloseThroughChromium() {
        MultiWindowUtils.setMultiInstanceApi31EnabledForTesting(true);
        ChromeTabbedActivity window = started(0);
        LbPhoneShell.WindowCloser closer =
                ReflectionHelpers.getStaticField(LbPhoneShell.class, "sWindowCloser");
        assertFalse(closer.close(window, List.of(3, 4)));
        MultiInstanceManager windows = mock(MultiInstanceManager.class);
        ReflectionHelpers.setField(window, "mMultiInstanceManager", windows);
        assertTrue(closer.close(window, List.of(3, 4)));
        verify(windows)
                .closeWindows(List.of(3, 4), MultiInstanceManager.CloseWindowAppSource.OTHER);

        MultiWindowUtils.setMultiInstanceApi31EnabledForTesting(false);
        assertFalse(closer.close(window, List.of(3, 4)));
        verifyNoMoreInteractions(windows);
    }

    // A window's tabs are kept from another profile by deleting Chromium's list of them
    // (ProfileWindows.forgetTabs): that list is where Chromium restores them from.
    @Test
    public void chromiumRestoresTabsFromTheListWeDelete() {
        assertEquals(
                PersistentStoreMigrationManager.StoreType.LEGACY,
                new DefaultPersistentStoreMigrationManager("4").getAuthoritativeStoreType());
    }

    /** Chromium has a record of these windows only. */
    private static void chromiumHas(int... windowIds) throws Exception {
        Class<?> store =
                Class.forName(
                        "org.chromium.chrome.browser.multiwindow"
                                + ".ChromeMultiInstancePersistentStore");
        Set<Integer> old = ReflectionHelpers.callStaticMethod(store, "readAllInstanceIds");
        for (int id : new ArrayList<>(old)) {
            ReflectionHelpers.callStaticMethod(
                    store,
                    "deleteInstanceState",
                    ReflectionHelpers.ClassParameter.from(int.class, id));
        }
        for (int id : windowIds) {
            ReflectionHelpers.callStaticMethod(
                    store,
                    "writeLastAccessedTime",
                    ReflectionHelpers.ClassParameter.from(int.class, id));
        }
    }

    private static void had(int windowId, String profile) {
        ContextUtils.getAppSharedPreferences()
                .edit()
                .putString("lb.window_profile." + windowId, profile)
                .apply();
    }

    private static File tabList(int windowId) throws IOException {
        File list =
                new File(
                        TabStateDirectory.getOrCreateTabbedModeStateDirectory(),
                        TabbedModeTabPersistencePolicy.getMetadataFileNameForIndex(windowId));
        list.getParentFile().mkdirs();
        list.createNewFile();
        assertTrue(list.exists());
        return list;
    }

    private static ChromeTabbedActivity started(int windowId) {
        ChromeTabbedActivity window = new ChromeTabbedActivity();
        window.setIntent(new Intent(Intent.ACTION_MAIN));
        ReflectionHelpers.setField(window, "mWindowId", windowId);
        ReflectionHelpers.callInstanceMethod(window, "createProfileProvider");
        return window;
    }

    // A link dragged out of a window to make a new one opens in that window's profile; dropped on
    // a window, in the profile that has it.
    @Test
    public void aWindowMadeByDraggingIsOfTheProfileItCameFrom() {
        Activity work = Robolectric.buildActivity(Activity.class).get();
        Profiles.setWindowProfile(work, "Profile 1");
        Intent made =
                DragAndDropLauncherActivity.getLinkLauncherIntent(
                        work, "https://a/", TabWindowManager.INVALID_WINDOW_ID, 0);
        assertEquals("Profile 1", made.getStringExtra(Profiles.WINDOW_EXTRA));
        Intent dropped =
                DragAndDropLauncherActivity.getLinkLauncherIntent(work, "https://a/", 3, 0);
        assertFalse(dropped.hasExtra(Profiles.WINDOW_EXTRA));
    }
}
