// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.List;

/** Settings › Profiles: each profile's spaces, and when Delete is offered. */
@RunWith(BaseRobolectricTestRunner.class)
public class ProfilesSettingsTest {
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
}
