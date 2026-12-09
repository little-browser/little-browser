// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import org.chromium.build.annotations.NullMarked;

import app.littlebrowser.lb.tabs.PinnedGroups;

import java.util.ArrayList;
import java.util.List;

/**
 * A group's hold menu on home (docs/ux.md §6.1, Phones): what holding a group's header offers.
 * Pure: AllTabsView shows it and LbPhoneShell acts on the choice.
 */
@NullMarked
public final class GroupMenu {
    /** What an item does. */
    public enum Action {
        RENAME,
        PIN,
        UNPIN,
        UNGROUP,
        /** A pinned group's Close Group: its tabs go to sleep. */
        CLOSE,
        /** A pinned group whose tabs are all asleep: Remove Group, with its tabs. */
        REMOVE,
        /** A today group's Delete Group: its tabs close for good. */
        DELETE
    }

    private GroupMenu() {}

    /**
     * The items for a group: a today group's Rename Group…, Pin Group, Ungroup and Delete Group;
     * a pinned group's are lb-core's ({@code pinnedMenu}, PinnedGroups.menu) but Colour, as a
     * phone shows no group's colour.
     */
    public static List<Action> items(boolean pinned, List<PinnedGroups.Command> pinnedMenu) {
        List<Action> items = new ArrayList<>();
        if (!pinned) {
            items.add(Action.RENAME);
            items.add(Action.PIN);
            items.add(Action.UNGROUP);
            items.add(Action.DELETE);
            return items;
        }
        for (PinnedGroups.Command command : pinnedMenu) {
            switch (command) {
                case RENAME -> items.add(Action.RENAME);
                case UNPIN -> items.add(Action.UNPIN);
                case UNGROUP -> items.add(Action.UNGROUP);
                case CLOSE -> items.add(Action.CLOSE);
                case REMOVE -> items.add(Action.REMOVE);
                case COLOR -> {}
            }
        }
        return items;
    }
}
