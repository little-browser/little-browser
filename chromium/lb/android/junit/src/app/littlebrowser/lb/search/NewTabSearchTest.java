// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.search;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Activity;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** A search for a new tab is its window's, and lasts until one load or its end. */
@RunWith(BaseRobolectricTestRunner.class)
public class NewTabSearchTest {
    @Test
    public void aSearchIsItsWindowsAndEndsWithOneLoad() {
        Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        Activity other = Robolectric.buildActivity(Activity.class).setup().get();
        assertFalse(NewTabSearch.isOn(activity));
        assertFalse(NewTabSearch.takeForLoad(activity));
        assertFalse(NewTabSearch.isOn(null));
        assertFalse(NewTabSearch.takeForLoad(null));

        NewTabSearch.start(activity);
        assertTrue(NewTabSearch.isOn(activity));
        assertFalse(NewTabSearch.isOn(other));
        assertFalse(NewTabSearch.takeForLoad(other));
        // The pick opens in a new tab; a second load (the next search) is the tab's own.
        assertTrue(NewTabSearch.takeForLoad(activity));
        assertFalse(NewTabSearch.isOn(activity));
        assertFalse(NewTabSearch.takeForLoad(activity));
    }

    // The tab searched over keeps no typing once the pick shows in its own tab; still shown (the
    // pick opened nothing), its typing is Chromium's to end.
    @Test
    public void theTabSearchedOverIsLeftBehindByThePicksTab() {
        Object searched = new Object();
        assertTrue(NewTabSearch.leftBehind(searched, new Object()));
        assertTrue(NewTabSearch.leftBehind(searched, null));
        assertFalse(NewTabSearch.leftBehind(searched, searched));
    }

    // A window made again while typing goes on with the search once, and only in that window.
    @Test
    public void aSearchGoesOnInTheWindowMadeAgain() {
        Activity again = Robolectric.buildActivity(Activity.class).setup().get();
        Activity other = Robolectric.buildActivity(Activity.class).setup().get();
        assertFalse(NewTabSearch.takeResumed(again));
        NewTabSearch.resume(again);
        // Not on until the typing is back.
        assertFalse(NewTabSearch.isOn(again));
        assertFalse(NewTabSearch.takeResumed(other));
        assertTrue(NewTabSearch.takeResumed(again));
        assertFalse(NewTabSearch.takeResumed(again));
    }

    // Cancel (the address losing focus without a pick) leaves no search on.
    @Test
    public void endingLeavesNoSearch() {
        Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        NewTabSearch.start(activity);
        NewTabSearch.end(activity);
        assertFalse(NewTabSearch.isOn(activity));
        assertFalse(NewTabSearch.takeForLoad(activity));
        // Ending with none on is harmless.
        NewTabSearch.end(activity);
    }
}
