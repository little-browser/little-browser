// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.toolbar;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** When the focused address shifts by the status icon on a new tab page. */
@RunWith(BaseRobolectricTestRunner.class)
public class NewTabFocusOffsetTest {
    @Test
    public void itShiftsOnlyWhereTheBarStandsInForThePagesSearchBox() {
        assertTrue(
                NewTabFocusOffset.applies(
                        /* hasFocus= */ true,
                        /* newTabPageShown= */ true,
                        /* barStandsInForSearchBox= */ true));
        // A phone's home covers the page: the bar is the plain bar, with nothing to grow out of.
        assertFalse(
                NewTabFocusOffset.applies(
                        /* hasFocus= */ true,
                        /* newTabPageShown= */ true,
                        /* barStandsInForSearchBox= */ false));
    }

    @Test
    public void itNeedsFocusOverAShownNewTabPage() {
        assertFalse(
                NewTabFocusOffset.applies(
                        /* hasFocus= */ false,
                        /* newTabPageShown= */ true,
                        /* barStandsInForSearchBox= */ true));
        assertFalse(
                NewTabFocusOffset.applies(
                        /* hasFocus= */ true,
                        /* newTabPageShown= */ false,
                        /* barStandsInForSearchBox= */ true));
    }
}
