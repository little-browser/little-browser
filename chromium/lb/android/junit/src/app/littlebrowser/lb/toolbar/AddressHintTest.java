// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.toolbar;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import android.view.View;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RuntimeEnvironment;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** The phone bar's address hint: the shell's where it gives one, else Chromium's. */
@RunWith(BaseRobolectricTestRunner.class)
public class AddressHintTest {
    @Test
    public void theShellsHintOutlastsChromiumsUntilTheShellLetsGo() {
        View address = new View(RuntimeEnvironment.getApplication());
        assertEquals("Search Google", AddressHint.shown(address, "Search Google"));
        assertNull(AddressHint.shown(address, null));

        AddressHint.set(address, "Search or address");
        // Chromium setting its hint again (the search engine loaded) doesn't take the shell's.
        assertEquals("Search or address", AddressHint.shown(address, "Search Google"));
        assertEquals("Search or address", AddressHint.shown(address, null));

        AddressHint.set(address, null);
        assertEquals("Search Google", AddressHint.shown(address, "Search Google"));
    }

    @Test
    public void eachAddressHasItsOwn() {
        View phone = new View(RuntimeEnvironment.getApplication());
        View other = new View(RuntimeEnvironment.getApplication());
        AddressHint.set(phone, "Search or address");
        assertEquals("Chromium's", AddressHint.shown(other, "Chromium's"));
        AddressHint.set(phone, null);
    }
}
