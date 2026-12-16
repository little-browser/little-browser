// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.ui.base.WindowAndroid;

import java.util.function.Consumer;
import java.util.function.Supplier;

/**
 * A Peek belongs to the tab it was opened over (docs/ux.md §7), as on the desktop: showing another
 * tab closes its sheet but keeps its page, which shows again, as it was, when that tab is shown,
 * and goes with that tab. lb-core decides (TabRules.peekTabAction); the Peek, Chromium's
 * link-preview sheet (android/patches/peek-follows-tab.patch), does.
 */
@NullMarked
public final class PeekTabFollower {
    /** The window's Peek, as the follower sees it. */
    public interface Peek {
        /** The tab it was opened over, or null when there is none. */
        @Nullable Tab tab();

        /** Its sheet is open. */
        boolean isShown();

        /** Closes the sheet, keeping the page for its tab. */
        void hide();

        /** Opens the sheet again on the page it kept. */
        void showAgain();

        /** Ends it: its sheet and its page. */
        void close();
    }

    private final Peek mPeek;
    private final WindowAndroid mWindow;
    private final Supplier<@Nullable Tab> mShownTab;
    private final Consumer<Runnable> mAfterTabChange;

    /**
     * @param shownTab The tab the window shows.
     * @param afterTabChange Runs a task once Chromium has handled a tab change (which clears the
     *     window's sheets).
     */
    public PeekTabFollower(
            Peek peek,
            WindowAndroid window,
            Supplier<@Nullable Tab> shownTab,
            Consumer<Runnable> afterTabChange) {
        mPeek = peek;
        mWindow = window;
        mShownTab = shownTab;
        mAfterTabChange = afterTabChange;
    }

    /** The window shows {@code shown}. */
    public void onShownTabChanged(@Nullable Tab shown) {
        Tab peekTab = mPeek.tab();
        if (peekTab == null || shown == null) return;
        boolean peekShown = mPeek.isShown();
        switch (TabRules.peekTabAction(isInWindow(peekTab), shown == peekTab, peekShown)) {
            case TabRules.PeekTabAction.HIDE:
                mPeek.hide();
                break;
            case TabRules.PeekTabAction.SHOW:
                mAfterTabChange.accept(
                        () -> {
                            if (mShownTab.get() == peekTab && mPeek.tab() == peekTab) {
                                mPeek.showAgain();
                            }
                        });
                break;
            case TabRules.PeekTabAction.CLOSE:
                mPeek.close();
                break;
            default:
                break;
        }
    }

    /**
     * Whether the Peek's sheet, just closed by Chromium, was closed for another tab: its page then
     * waits for its tab rather than going.
     */
    public boolean closedForAnotherTab() {
        Tab peekTab = mPeek.tab();
        return peekTab != null && mShownTab.get() != peekTab && isInWindow(peekTab);
    }

    private boolean isInWindow(Tab tab) {
        return !tab.isDestroyed() && !tab.isClosing() && tab.getWindowAndroid() == mWindow;
    }
}
