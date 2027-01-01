// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.os.SystemClock;
import android.view.ViewConfiguration;

import org.chromium.base.Callback;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tabmodel.BeforeUnloadTabClosePrompter;
import org.chromium.chrome.browser.tabmodel.TabClosureParams;
import org.chromium.chrome.browser.tabmodel.TabRemover;
import org.chromium.content_public.browser.WebContents;

import app.littlebrowser.lb.tabs.TabRules.CloseOutcome;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Queue;
import java.util.Set;

/**
 * The pinned tabs of a window that the user closes, on their way to sleep (docs/ux.md §6): the
 * pages of one close that may hold unsaved input are asked first, one after another, as Chromium
 * asks before a close ("Leave site?"); then its tabs that may be left sleep together. What closing
 * each does is PinnedClose's rule; LbPhoneShell, the window, carries it out.
 */
@NullMarked
final class PinnedSleeper {
    /** The window the tabs are in. */
    interface Window {
        /**
         * {@code tab} as it is now, with whether its page may hold unsaved input, or null once it
         * isn't one of the window's regular tabs.
         */
        @Nullable TabInfo closing(Tab tab);

        /** Puts awake {@code tabs} to sleep. None of them is shown instead of another. */
        void sleep(List<Tab> tabs);

        /** Closes {@code tab} for good, asking nothing. */
        void closeForGood(Tab tab);
    }

    /**
     * For how long after a pinned tab fell asleep the second tap of a double tap on its ✕ may
     * still come: the gap between the two, and the time that tap takes.
     */
    static final long DOUBLE_TAP_MS =
            ViewConfiguration.getDoubleTapTimeout() + ViewConfiguration.getTapTimeout();

    /**
     * The closes with pages to ask, of every window: the first one's are being asked. One question
     * at a time: an open one holds up its page's renderer, and Chromium takes another page there,
     * which can't answer meanwhile, for one that may be left.
     */
    private static final Queue<Runnable> sToAsk = new ArrayDeque<>();

    private final Window mWindow;
    // The tabs of closes that wait for an answer.
    private final Set<Tab> mLeaving = new HashSet<>();
    // The one of them whose page is being asked.
    private @Nullable Tab mAsked;
    // The ids of the tabs that fell asleep last, together, and when (uptimeMillis).
    private final Set<Integer> mSlept = new HashSet<>();
    private long mSleptAtMs;

    PinnedSleeper(Window window) {
        mWindow = window;
    }

    static void clearForTesting() {
        sToAsk.clear();
    }

    /** What the user closing {@code tab} does now. */
    @CloseOutcome int outcomeOf(Tab tab) {
        TabInfo info = mWindow.closing(tab);
        return info == null
                ? CloseOutcome.CLOSE
                : PinnedClose.decide(info, isClosedAlready(tab, info), /* pageAgreed= */ false);
    }

    /**
     * Whether {@code tab} is on its way to sleep: closed, with its close's pages still to answer.
     */
    boolean isLeaving(Tab tab) {
        return mLeaving.contains(tab);
    }

    /** Whether {@code tab}'s page is being asked: if it has a question, that shows the tab. */
    boolean isAsked(Tab tab) {
        return tab == mAsked;
    }

    private boolean isClosedAlready(Tab tab, TabInfo info) {
        return isLeaving(tab)
                || (info.asleep
                        && mSlept.contains(info.id)
                        && SystemClock.uptimeMillis() - mSleptAtMs < DOUBLE_TAP_MS);
    }

    /**
     * Puts {@code tabs}, which the user closed together, to sleep; those that sleep already, or are
     * about to, are left to it. Returns true if that is done. False when pages are asked first:
     * {@code answered} is then told, after those that may be left have gone to sleep, whether all
     * of them were left.
     */
    boolean close(List<Tab> tabs, Callback<Boolean> answered) {
        List<Tab> closing = new ArrayList<>();
        boolean asks = false;
        for (Tab tab : tabs) {
            @CloseOutcome int outcome = outcomeOf(tab);
            asks |= outcome == CloseOutcome.SLEEP_ASKING_FIRST;
            if (outcome == CloseOutcome.SLEEP || outcome == CloseOutcome.SLEEP_ASKING_FIRST) {
                closing.add(tab);
            }
        }
        if (!asks) {
            sleep(closing);
            return true;
        }
        mLeaving.addAll(closing);
        sToAsk.add(() -> ask(closing, answered));
        if (sToAsk.size() == 1) sToAsk.element().run();
        return false;
    }

    /** Asks the pages of {@code closing}, with Chromium's walk for a close, then goes on. */
    private void ask(List<Tab> closing, Callback<Boolean> answered) {
        TabRemover.checkBeforeUnloadAndProceed(
                TabClosureParams.closeTabs(closing).build(),
                closing,
                (params, tab, onProceed, onCancel) -> askPage(tab, onProceed, onCancel),
                /* abandonBatchOnCancel= */ false,
                /* listener= */ null,
                left -> {
                    mLeaving.removeAll(closing);
                    mAsked = null;
                    leave(left);
                    answered.onResult(left.size() == closing.size());
                    sToAsk.remove();
                    Runnable next = sToAsk.peek();
                    if (next != null) next.run();
                });
    }

    /** Asks {@code tab}'s page if it may (still) hold unsaved input; false when it needn't be. */
    private boolean askPage(Tab tab, Runnable onProceed, Runnable onCancel) {
        TabInfo info = mWindow.closing(tab);
        WebContents page = info == null ? null : tab.getWebContents();
        if (info == null
                || page == null
                || PinnedClose.decide(info, /* closedAlready= */ false, /* pageAgreed= */ false)
                        != CloseOutcome.SLEEP_ASKING_FIRST) {
            return false;
        }
        mAsked = tab;
        BeforeUnloadTabClosePrompter.ask(tab, page, onProceed, onCancel);
        return true;
    }

    /**
     * The pages of {@code tabs} may be left: each tab sleeps, or closes if it was unpinned since;
     * one that has gone to sleep or left the window since is left as it is.
     */
    private void leave(List<Tab> tabs) {
        List<Tab> sleeping = new ArrayList<>();
        for (Tab tab : tabs) {
            TabInfo info = mWindow.closing(tab);
            if (info == null) continue;
            @CloseOutcome
            int outcome =
                    PinnedClose.decide(info, /* closedAlready= */ false, /* pageAgreed= */ true);
            if (outcome == CloseOutcome.SLEEP) {
                sleeping.add(tab);
            } else if (outcome == CloseOutcome.CLOSE) {
                mWindow.closeForGood(tab);
            }
        }
        sleep(sleeping);
    }

    private void sleep(List<Tab> tabs) {
        if (tabs.isEmpty()) return;
        mWindow.sleep(tabs);
        mSlept.clear();
        for (Tab tab : tabs) mSlept.add(tab.getId());
        mSleptAtMs = SystemClock.uptimeMillis();
    }
}
