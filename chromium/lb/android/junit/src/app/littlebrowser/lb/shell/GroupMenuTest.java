// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.shell.GroupMenu.Action;
import app.littlebrowser.lb.tabs.PinnedGroups.Command;

import java.util.Arrays;
import java.util.Collections;

/** What holding a group's header on home offers. */
@RunWith(BaseRobolectricTestRunner.class)
public class GroupMenuTest {
    // A today group can be renamed, pinned whole, ungrouped or deleted.
    @Test
    public void aTodayGroupCanBePinned() {
        assertEquals(
                Arrays.asList(Action.RENAME, Action.PIN, Action.UNGROUP, Action.DELETE),
                GroupMenu.items(/* pinned= */ false, Collections.emptyList()));
    }

    // A pinned group's items are lb-core's, in its order, but Colour: phones show none.
    @Test
    public void aPinnedGroupTakesLbCoresMenuButColour() {
        assertEquals(
                Arrays.asList(Action.RENAME, Action.UNPIN, Action.UNGROUP, Action.CLOSE),
                GroupMenu.items(
                        /* pinned= */ true,
                        Arrays.asList(
                                Command.RENAME, Command.COLOR, Command.UNPIN, Command.UNGROUP,
                                Command.CLOSE)));
        // All its tabs asleep: Remove Group in Close Group's place, as lb-core says.
        assertEquals(
                Arrays.asList(Action.RENAME, Action.UNPIN, Action.UNGROUP, Action.REMOVE),
                GroupMenu.items(
                        /* pinned= */ true,
                        Arrays.asList(
                                Command.RENAME, Command.COLOR, Command.UNPIN, Command.UNGROUP,
                                Command.REMOVE)));
    }
}
