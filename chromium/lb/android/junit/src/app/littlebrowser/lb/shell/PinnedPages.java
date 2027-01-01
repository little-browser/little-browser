// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.Mockito.atLeastOnce;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;

import org.mockito.ArgumentCaptor;

import org.chromium.base.test.RobolectricUtil;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabObserver;

import app.littlebrowser.lb.tabs.TabRules;
import app.littlebrowser.lb.tabs.TabRules.CloseOutcome;

import java.util.List;

/** Pinned tabs' pages as they are closed, for tests: lb-core's rule, and what a page answers. */
final class PinnedPages {
    private PinnedPages() {}

    /** Has {@code rules} decide a pinned tab's close as lb-core does (decide_pinned_close). */
    static void useRule(TabRules.Natives rules) {
        doAnswer(
                        i -> {
                            boolean userGesture = i.getArgument(0);
                            boolean closingAll = i.getArgument(1);
                            boolean pinned = i.getArgument(2);
                            boolean split = i.getArgument(3);
                            boolean asleep = i.getArgument(4);
                            boolean closedAlready = i.getArgument(5);
                            boolean asks = i.getArgument(6);
                            boolean edits = i.getArgument(7);
                            boolean pageAgreed = i.getArgument(8);
                            if (!userGesture || closingAll || !pinned) return CloseOutcome.CLOSE;
                            if (closedAlready) return CloseOutcome.ALREADY_SLEEPING;
                            if (pageAgreed) {
                                return asleep ? CloseOutcome.ALREADY_SLEEPING : CloseOutcome.SLEEP;
                            }
                            if (split || asleep) return CloseOutcome.CLOSE;
                            return asks && edits
                                    ? CloseOutcome.SLEEP_ASKING_FIRST
                                    : CloseOutcome.SLEEP;
                        })
                .when(rules)
                .decideClose(
                        anyBoolean(), anyBoolean(), anyBoolean(), anyBoolean(), anyBoolean(),
                        anyBoolean(), anyBoolean(), anyBoolean(), anyBoolean());
    }

    /** Every page holds typed input, and may ask before it is left. */
    static void holdTypedInput(TabRules.Natives rules) {
        doReturn(TabRules.ASKS_BEFORE_LEAVING | TabRules.HAD_USER_EDITS)
                .when(rules)
                .pageInput(any());
    }

    /** {@code tab}'s page, asked, says whether it may be left; what follows runs. */
    static void answer(Tab tab, boolean leave) {
        for (TabObserver o : observersOf(tab)) o.onBeforeUnloadFired(tab, leave);
        RobolectricUtil.runAllBackgroundAndUi();
    }

    /** All that have observed {@code tab}, a mock. */
    static List<TabObserver> observersOf(Tab tab) {
        ArgumentCaptor<TabObserver> observers = ArgumentCaptor.forClass(TabObserver.class);
        verify(tab, atLeastOnce()).addObserver(observers.capture());
        return observers.getAllValues();
    }
}
