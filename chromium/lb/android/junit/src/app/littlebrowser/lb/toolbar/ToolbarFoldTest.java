// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.toolbar;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** When Chromium's toolbar folds away into the tablet sidebar. */
@RunWith(BaseRobolectricTestRunner.class)
public class ToolbarFoldTest {
    @Test
    public void itFoldsAwayOnlyIntoTheSidebar() {
        ToolbarFold fold = new ToolbarFold();
        assertFalse(fold.isFoldedAway());
        fold.setIntoSidebar(true);
        assertTrue(fold.isFoldedAway());
        fold.setIntoSidebar(false);
        assertFalse(fold.isFoldedAway());
    }

    @Test
    public void typingBringsItBackUntilTheAddressLosesFocus() {
        ToolbarFold fold = new ToolbarFold();
        fold.setIntoSidebar(true);
        fold.startTyping();
        assertFalse(fold.isFoldedAway());
        fold.typing(/* addressFocused= */ true);
        assertFalse(fold.isFoldedAway());
        fold.typing(/* addressFocused= */ false);
        assertTrue(fold.isFoldedAway());
    }

    @Test
    public void aStartToTypeThatGetsNoFocusFoldsItAgain() {
        ToolbarFold fold = new ToolbarFold();
        fold.setIntoSidebar(true);
        fold.startTyping();
        // Chromium didn't focus the address (no page to show).
        fold.typing(/* addressFocused= */ false);
        assertTrue(fold.isFoldedAway());
    }

    @Test
    public void findBringsItBackWhileOpen() {
        ToolbarFold fold = new ToolbarFold();
        fold.setIntoSidebar(true);
        fold.setFinding(true);
        assertFalse(fold.isFoldedAway());
        fold.setFinding(false);
        assertTrue(fold.isFoldedAway());
    }
}
