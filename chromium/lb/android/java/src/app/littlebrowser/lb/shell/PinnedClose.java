// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import org.chromium.build.annotations.NullMarked;

import app.littlebrowser.lb.tabs.TabRules;
import app.littlebrowser.lb.tabs.TabRules.CloseOutcome;

import java.util.ArrayList;
import java.util.List;

/**
 * What the user closing one tab does (docs/ux.md §6, and §10: tabs work as on desktop): a pinned
 * tab goes to sleep instead, once its page is asked if unloading it could lose unsaved input, and
 * the tab shown instead is lb-core's choice (TabRules). Pure: LbPhoneShell carries it out.
 */
@NullMarked
public final class PinnedClose {
    private PinnedClose() {}

    /**
     * What the user closing {@code tab} does, by its state and its page's. {@code closedAlready}:
     * it is on its way to sleep, or has only just fallen asleep; {@code pageAgreed}: its page was
     * asked, and may be left (PinnedSleeper).
     */
    public static @CloseOutcome int decide(
            TabInfo tab, boolean closedAlready, boolean pageAgreed) {
        TabRules.CloseState state = new TabRules.CloseState();
        state.pinned = tab.pinned;
        state.asleep = tab.asleep;
        state.closedAlready = closedAlready;
        state.asksBeforeLeaving = tab.asksBeforeLeaving;
        state.hadUserEdits = tab.hadUserEdits;
        state.pageAgreed = pageAgreed;
        return TabRules.decideClose(state);
    }

    /**
     * The index into {@code others}, the space's other tabs, of the one to show instead of a tab
     * that goes to sleep, or -1 with none. {@code lastShown}: when each was last shown.
     */
    public static int tabToShow(List<TabInfo> others, long[] lastShown) {
        List<TabRules.Candidate> candidates = new ArrayList<>(others.size());
        for (int i = 0; i < others.size(); i++) {
            TabInfo other = others.get(i);
            candidates.add(
                    new TabRules.Candidate(
                            other.asleep,
                            lastShown[i],
                            other.inGroup() && other.groupCollapsed));
        }
        return TabRules.chooseTabToShow(candidates);
    }
}
