// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.mockito.Mockito.doReturn;

import androidx.preference.PreferenceFragmentCompat;

import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.profiles.Profile;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.List;

/** Settings › Profiles: each profile's spaces, when Delete is offered, and its rows in cards. */
@RunWith(BaseRobolectricTestRunner.class)
public class ProfilesSettingsTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Profiles.Natives mProfiles;
    @Mock private SpaceStore.Natives mStore;
    @Mock private Profile mProfile;

    private final List<Space> mSpaces =
            List.of(
                    new Space("a", "Personal", "🏠", 220, "Default"),
                    new Space("b", "Clients", "📁", 30, "Profile 1"),
                    new Space("c", "Work", "💼", 90, "Profile 1"));

    @Test
    public void aProfileNamesItsSpacesInOrder() {
        assertEquals(
                "2 spaces: 📁 Clients, 💼 Work",
                ProfilesSettings.spacesOf(mSpaces, "Profile 1", "-"));
        assertEquals("1 space: 🏠 Personal", ProfilesSettings.spacesOf(mSpaces, "Default", "-"));
        assertEquals("No spaces", ProfilesSettings.spacesOf(mSpaces, "Profile 2", "No spaces"));
    }

    @Test
    public void deleteIsOfferedWhenAllowedAndNotForThisPagesProfile() {
        assertEquals(
                List.of(ProfilesSettings.RENAME, ProfilesSettings.DELETE),
                ProfilesSettings.options(true, false));
        assertEquals(List.of(ProfilesSettings.RENAME), ProfilesSettings.options(false, false));
        assertEquals(List.of(ProfilesSettings.RENAME), ProfilesSettings.options(true, true));
    }

    @Test
    public void rowsBuiltAgainAreGroupedIntoCardsAgain() {
        Profiles.setNativesForTesting(mProfiles);
        SpaceStore.setNativesForTesting(mStore);
        doReturn(new String[] {"Default", "Profile 1"}).when(mProfiles).dirs();
        doReturn(new String[] {"", "Work"}).when(mProfiles).names();
        doReturn("Default").when(mProfiles).dirOf(mProfile);
        doReturn(new String[] {"a"}).when(mStore).ids();
        doReturn(new String[] {"Personal"}).when(mStore).names();
        doReturn(new String[] {"🏠"}).when(mStore).spaceIcons();
        doReturn(new int[] {220}).when(mStore).hues();
        doReturn(new String[] {"Default"}).when(mStore).profiles();

        ProfilesSettings page = new ProfilesSettings();
        page.setProfile(mProfile);
        List<PreferenceFragmentCompat> updates = new SettingsPageHost(page).updates;
        assertFalse(updates.isEmpty());
        assertEquals("Work", page.findPreference("profile_Profile 1").getTitle());

        // Back in front, it builds its rows again (a profile may have been made meanwhile).
        int shown = updates.size();
        page.onResume();
        assertEquals(shown + 1, updates.size());
    }
}
