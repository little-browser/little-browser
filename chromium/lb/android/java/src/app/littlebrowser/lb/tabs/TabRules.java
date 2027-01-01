// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import androidx.annotation.IntDef;

import org.chromium.build.annotations.NullMarked;
import org.chromium.content_public.browser.WebContents;
import org.jni_zero.JNINamespace;
import org.jni_zero.NativeMethods;

import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.util.List;

/**
 * lb-core's tab rules (core/lb-core/src/tabs.rs), the same ones the desktop calls: what closing a
 * pinned tab does, and which tab to show when the shown one goes. The native side is
 * chromium/lb/android/tabs/tab_rules_android.cc, over the C++ binding lb/core_bridge/tabs.rs.
 */
@NullMarked
@JNINamespace("lb")
public final class TabRules {
    private TabRules() {}

    /** What closing a tab does (lb-core's PinnedCloseOutcome, in its order). */
    @IntDef({
        CloseOutcome.CLOSE,
        CloseOutcome.SLEEP,
        CloseOutcome.SLEEP_ASKING_FIRST,
        CloseOutcome.ALREADY_SLEEPING
    })
    @Retention(RetentionPolicy.SOURCE)
    public @interface CloseOutcome {
        /** Closes as usual. */
        int CLOSE = 0;

        /** Stays in place and unloads. */
        int SLEEP = 1;

        /** Stays in place; its page is asked before it is left, then it sleeps. */
        int SLEEP_ASKING_FIRST = 2;

        /** It sleeps already, or is about to: nothing more to do. */
        int ALREADY_SLEEPING = 3;
    }

    /**
     * The tab being closed (lb-core's PinnedCloseState), with its defaults: the user closing an
     * awake pinned tab, with nothing typed into it.
     */
    public static final class CloseState {
        /** The user closed it (not the browser, an extension or a window close). */
        public boolean userGesture = true;

        /** The whole window is closing. */
        public boolean closingAll;

        public boolean pinned = true;

        /** In a split view. */
        public boolean split;

        /** Its page isn't loaded. */
        public boolean asleep;

        /**
         * Closed already, while it was awake: its sleep hasn't run yet, or ran so lately that this
         * close can only be the rest of that one (a double tap's second on its "✕", which is "−"
         * by then).
         */
        public boolean closedAlready;

        /** Its page has a beforeunload handler (many register one and never ask). */
        public boolean asksBeforeLeaving;

        /** The user has typed into the page (forms or contenteditable). */
        public boolean hadUserEdits;

        /**
         * Its page was asked first (SLEEP_ASKING_FIRST) and may be left: the close goes on, with
         * the tab as it is by now.
         */
        public boolean pageAgreed;
    }

    /** A tab that could be shown instead (lb-core's TabToShowCandidate). */
    public static final class Candidate {
        public final boolean asleep;

        /** When it was last shown: higher is later. */
        public final long lastFocused;

        public final boolean inCollapsedGroup;

        public Candidate(boolean asleep, long lastFocused, boolean inCollapsedGroup) {
            this.asleep = asleep;
            this.lastFocused = lastFocused;
            this.inCollapsedGroup = inCollapsedGroup;
        }
    }

    /** What closing the tab in {@code state} does: a pinned tab the user closes sleeps. */
    public static @CloseOutcome int decideClose(CloseState state) {
        return TabRulesJni.get()
                .decideClose(
                        state.userGesture,
                        state.closingAll,
                        state.pinned,
                        state.split,
                        state.asleep,
                        state.closedAlready,
                        state.asksBeforeLeaving,
                        state.hadUserEdits,
                        state.pageAgreed);
    }

    /**
     * Which of {@code others} to show when the shown tab goes: visible before hidden in a collapsed
     * group, awake before asleep, then the one shown last. -1 when there is none.
     */
    public static int chooseTabToShow(List<Candidate> others) {
        int n = others.size();
        boolean[] asleep = new boolean[n];
        long[] lastFocused = new long[n];
        boolean[] inCollapsedGroup = new boolean[n];
        for (int i = 0; i < n; i++) {
            Candidate c = others.get(i);
            asleep[i] = c.asleep;
            lastFocused[i] = c.lastFocused;
            inCollapsedGroup[i] = c.inCollapsedGroup;
        }
        return TabRulesJni.get().chooseTabToShow(asleep, lastFocused, inCollapsedGroup);
    }

    @IntDef({PeekTabAction.NONE, PeekTabAction.HIDE, PeekTabAction.SHOW, PeekTabAction.CLOSE})
    @Retention(RetentionPolicy.SOURCE)
    public @interface PeekTabAction {
        int NONE = 0;
        int HIDE = 1;
        int SHOW = 2;
        int CLOSE = 3;
    }

    /**
     * What a change of the shown tab does to a Peek, which belongs to the tab it was opened over:
     * showing another tab hides it, showing its tab again brings it back as it was, and it goes
     * with its tab. {@code tabInWindow}: its tab is still one of the window's; {@code tabShown}:
     * it is the tab shown; {@code peekShown}: the Peek is showing.
     */
    public static @PeekTabAction int peekTabAction(
            boolean tabInWindow, boolean tabShown, boolean peekShown) {
        return TabRulesJni.get().peekTabAction(tabInWindow, tabShown, peekShown);
    }

    /** {@link #pageInput}'s bits. */
    public static final int ASKS_BEFORE_LEAVING = 1;

    public static final int HAD_USER_EDITS = 2;

    /**
     * Whether the page in {@code contents} may hold unsaved input, as the desktop's pinned close
     * reads it: ASKS_BEFORE_LEAVING (it has a beforeunload handler) and HAD_USER_EDITS (the user
     * typed into a form or editable content), or 0.
     */
    public static int pageInput(WebContents contents) {
        return TabRulesJni.get().pageInput(contents);
    }

    /**
     * Whether the page {@code contents} shows has drawn something of its own yet: false while a
     * tab just brought up, or a page just gone to, is still blank.
     */
    public static boolean hasPainted(WebContents contents) {
        return TabRulesJni.get().hasPainted(contents);
    }

    /** Replaces the native side, for tests in other packages (the shell's). */
    public static void setNativesForTesting(Natives natives) {
        TabRulesJni.setInstanceForTesting(natives);
    }

    @NativeMethods
    public interface Natives {
        int decideClose(
                boolean userGesture,
                boolean closingAll,
                boolean pinned,
                boolean split,
                boolean asleep,
                boolean closedAlready,
                boolean asksBeforeLeaving,
                boolean hadUserEdits,
                boolean pageAgreed);

        int chooseTabToShow(boolean[] asleep, long[] lastFocused, boolean[] inCollapsedGroup);

        int pageInput(WebContents contents);

        boolean hasPainted(WebContents contents);

        int peekTabAction(boolean tabInWindow, boolean tabShown, boolean peekShown);
    }
}
