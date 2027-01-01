// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.shadows.ShadowSystemClock;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.base.test.RobolectricUtil;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabObserver;
import org.chromium.content_public.browser.NavigationHandle;
import org.chromium.content_public.browser.WebContents;

import app.littlebrowser.lb.tabs.TabRules;
import app.littlebrowser.lb.tabs.TabRules.CloseOutcome;

import java.time.Duration;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The pinned tabs the user closes: pages that may hold unsaved input are asked one after another,
 * whatever window they are in, and the tabs of a close that may be left sleep together.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PinnedSleeperTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private TabRules.Natives mRules;

    private int mNextId = 1;

    /** A window's pinned tabs, by name; what PinnedSleeper had it do is in {@link #done}. */
    private final class FakeWindow implements PinnedSleeper.Window {
        final Map<Tab, TabInfo> tabs = new HashMap<>();
        final List<String> done = new ArrayList<>();
        final PinnedSleeper sleeper = new PinnedSleeper(this);

        /** An awake pinned tab; {@code typedInto}: its page asks before it is left. */
        Tab tab(String name, boolean typedInto) {
            Tab tab = mock(Tab.class);
            TabInfo info = new TabInfo(mNextId++, "https://" + name, name, /* pinned= */ true);
            info.asksBeforeLeaving = typedInto;
            info.hadUserEdits = typedInto;
            tabs.put(tab, info);
            doReturn(info.id).when(tab).getId();
            doAnswer(i -> info.pinned).when(tab).getIsPinned();
            doReturn(mock(WebContents.class)).when(tab).getWebContents();
            return tab;
        }

        @Override
        public @Nullable TabInfo closing(Tab tab) {
            return tabs.get(tab);
        }

        @Override
        public void sleep(List<Tab> sleeping) {
            List<String> names = new ArrayList<>();
            for (Tab tab : sleeping) {
                tabs.get(tab).asleep = true;
                names.add(tabs.get(tab).title);
            }
            done.add("sleep " + String.join(" ", names));
        }

        @Override
        public void closeForGood(Tab tab) {
            done.add("close " + tabs.remove(tab).title);
        }

        /** The user closes these together; "stayed" or "left" is added to {@link #done} later. */
        boolean close(Tab... closed) {
            return sleeper.close(
                    Arrays.asList(closed), left -> done.add(left ? "all left" : "stayed"));
        }
    }

    private final FakeWindow mWindow = new FakeWindow();

    @Before
    public void setUp() {
        TabRules.setNativesForTesting(mRules);
        PinnedPages.useRule(mRules);
        PinnedSleeper.clearForTesting();
    }

    /** How often {@code tab}'s page was asked. */
    private static void verifyAsked(Tab tab, int times) {
        verify(tab.getWebContents(), times(times)).dispatchBeforeUnload(false);
    }

    @Test
    public void tabsWithNothingTypedSleepAtOnce() {
        Tab a = mWindow.tab("a", false);
        Tab b = mWindow.tab("b", false);
        assertEquals(CloseOutcome.SLEEP, mWindow.sleeper.outcomeOf(a));
        assertTrue(mWindow.close(a, b));
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(List.of("sleep a b"), mWindow.done);
        verifyAsked(a, 0);
        assertFalse(mWindow.sleeper.isLeaving(a));
    }

    // One question at a time: the next page is asked once the one before has answered. The tabs of
    // the close, the quiet one too, wait for the last answer and sleep together, so that none is
    // shown instead of another.
    @Test
    public void pagesAreAskedInTurnAndTheirTabsSleepTogether() {
        Tab a = mWindow.tab("a", true);
        Tab quiet = mWindow.tab("quiet", false);
        Tab b = mWindow.tab("b", true);
        assertEquals(CloseOutcome.SLEEP_ASKING_FIRST, mWindow.sleeper.outcomeOf(a));
        assertFalse(mWindow.close(a, quiet, b));
        RobolectricUtil.runAllBackgroundAndUi();
        verifyAsked(a, 1);
        verifyAsked(b, 0);
        assertTrue(mWindow.sleeper.isLeaving(quiet));
        assertTrue(mWindow.sleeper.isAsked(a));
        assertFalse(mWindow.sleeper.isAsked(b));

        PinnedPages.answer(a, /* leave= */ true);
        verifyAsked(b, 1);
        assertEquals(List.of(), mWindow.done);
        assertTrue(mWindow.sleeper.isLeaving(a));
        assertFalse(mWindow.sleeper.isAsked(a));
        assertTrue(mWindow.sleeper.isAsked(b));

        PinnedPages.answer(b, /* leave= */ true);
        assertEquals(List.of("sleep a quiet b", "all left"), mWindow.done);
        assertFalse(mWindow.sleeper.isLeaving(a));
        assertFalse(mWindow.sleeper.isAsked(b));
        verifyAsked(a, 1);
        verifyAsked(quiet, 0);
    }

    // Staying on one page keeps its tab, awake, and only it. The next close asks it again.
    @Test
    public void stayingOnAPageKeepsOnlyItsTab() {
        Tab a = mWindow.tab("a", true);
        Tab b = mWindow.tab("b", true);
        mWindow.close(a, b);
        PinnedPages.answer(a, /* leave= */ false);
        PinnedPages.answer(b, /* leave= */ true);
        assertEquals(List.of("sleep b", "stayed"), mWindow.done);
        assertFalse(mWindow.sleeper.isLeaving(a));
        assertEquals(CloseOutcome.SLEEP_ASKING_FIRST, mWindow.sleeper.outcomeOf(a));

        mWindow.done.clear();
        mWindow.close(a);
        verifyAsked(a, 2);
        PinnedPages.answer(a, /* leave= */ false);
        assertEquals(List.of("stayed"), mWindow.done);
    }

    // Another close, of another window too, asks nothing until the question that is up is
    // answered: its page could be one the question holds up. One with nothing to ask doesn't wait.
    @Test
    public void anotherWindowsPagesWaitForTheirTurn() {
        FakeWindow other = new FakeWindow();
        Tab a = mWindow.tab("a", true);
        Tab b = other.tab("b", true);
        Tab quiet = other.tab("quiet", false);
        assertFalse(mWindow.close(a));
        assertFalse(other.close(b));
        RobolectricUtil.runAllBackgroundAndUi();
        verifyAsked(b, 0);
        assertTrue(other.close(quiet));
        assertEquals(List.of("sleep quiet"), other.done);

        PinnedPages.answer(a, /* leave= */ false);
        assertEquals(List.of("stayed"), mWindow.done);
        verifyAsked(b, 1);
        PinnedPages.answer(b, /* leave= */ true);
        assertEquals(List.of("sleep quiet", "sleep b", "all left"), other.done);

        // All done: the next one is asked at once.
        mWindow.close(a);
        verifyAsked(a, 2);
    }

    // Closed again while a page of its close is asked, a tab is left to that close.
    @Test
    public void closingATabAgainMeanwhileDoesNothingMore() {
        Tab a = mWindow.tab("a", true);
        Tab quiet = mWindow.tab("quiet", false);
        mWindow.close(a, quiet);
        for (Tab tab : new Tab[] {a, quiet}) {
            assertEquals(CloseOutcome.ALREADY_SLEEPING, mWindow.sleeper.outcomeOf(tab));
            assertTrue(mWindow.close(tab));
        }
        assertEquals(List.of(), mWindow.done);
        PinnedPages.answer(a, /* leave= */ true);
        assertEquals(List.of("sleep a quiet", "all left"), mWindow.done);
        verifyAsked(a, 1);
    }

    // A double tap on ✕: its second tap lands on the − that ✕ has become, and doesn't remove the
    // tab, whether it fell asleep at once or its page was asked. A later tap does.
    @Test
    public void aDoubleTapPutsATabToSleepAndNoMore() {
        Tab quiet = mWindow.tab("quiet", false);
        Tab asked = mWindow.tab("asked", true);
        for (Tab tab : new Tab[] {quiet, asked}) {
            if (!mWindow.close(tab)) PinnedPages.answer(tab, /* leave= */ true);
            assertTrue(mWindow.tabs.get(tab).asleep);
            assertEquals(CloseOutcome.ALREADY_SLEEPING, mWindow.sleeper.outcomeOf(tab));
            ShadowSystemClock.advanceBy(Duration.ofMillis(PinnedSleeper.DOUBLE_TAP_MS - 1));
            assertEquals(CloseOutcome.ALREADY_SLEEPING, mWindow.sleeper.outcomeOf(tab));
            assertTrue(mWindow.close(tab));
            ShadowSystemClock.advanceBy(Duration.ofMillis(1));
            assertEquals(CloseOutcome.CLOSE, mWindow.sleeper.outcomeOf(tab));
        }
        assertEquals(List.of("sleep quiet", "sleep asked", "all left"), mWindow.done);
    }

    // Only the tab that fell asleep just now: one asleep for longer goes at its first tap, and one
    // shown again since, which is awake, goes to sleep again.
    @Test
    public void otherTabsCloseAsUsualRightAfterOneSlept() {
        Tab a = mWindow.tab("a", false);
        Tab older = mWindow.tab("older", false);
        mWindow.tabs.get(older).asleep = true;
        mWindow.close(a);
        assertEquals(CloseOutcome.CLOSE, mWindow.sleeper.outcomeOf(older));
        mWindow.tabs.get(a).asleep = false;
        assertEquals(CloseOutcome.SLEEP, mWindow.sleeper.outcomeOf(a));
    }

    // While its close waited for answers, a tab was unpinned (by another device): it closes for
    // good, as closing it does now. One that left the window, or fell asleep by itself, stays.
    @Test
    public void aTabThatChangedMeanwhileClosesAsItIsNow() {
        Tab asked = mWindow.tab("asked", true);
        Tab unpinned = mWindow.tab("unpinned", false);
        Tab gone = mWindow.tab("gone", false);
        Tab asleep = mWindow.tab("asleep", false);
        Tab quiet = mWindow.tab("quiet", false);
        mWindow.close(asked, unpinned, gone, asleep, quiet);
        mWindow.tabs.get(unpinned).pinned = false;
        mWindow.tabs.remove(gone);
        mWindow.tabs.get(asleep).asleep = true;
        PinnedPages.answer(asked, /* leave= */ true);
        assertEquals(List.of("close unpinned", "sleep asked quiet", "all left"), mWindow.done);
        assertTrue(mWindow.tabs.containsKey(asleep));
    }

    // By the time it is a page's turn, it has nothing typed any more, or its tab has gone: nothing
    // is asked, and the closes behind it go on.
    @Test
    public void aPageWithNothingLeftToAskIsNotAsked() {
        FakeWindow other = new FakeWindow();
        Tab a = mWindow.tab("a", true);
        Tab sent = mWindow.tab("sent", true);
        Tab gone = other.tab("gone", true);
        Tab last = mWindow.tab("last", true);
        mWindow.close(a, sent);
        other.close(gone);
        mWindow.close(last);
        mWindow.tabs.get(sent).hadUserEdits = false;
        other.tabs.remove(gone);
        PinnedPages.answer(a, /* leave= */ true);
        verifyAsked(sent, 0);
        verifyAsked(gone, 0);
        assertEquals(List.of("sleep a sent", "all left"), mWindow.done);
        assertEquals(List.of("all left"), other.done);
        verifyAsked(last, 1);
    }

    // A page that goes on to another while it is asked isn't left, and its late answer doesn't
    // close the pinned tab: Chromium's mark that keeps it open, gone with the page, is set again.
    @Test
    public void aPageThatGoesOnWhileItIsAskedKeepsItsTab() {
        Tab a = mWindow.tab("a", true);
        mWindow.close(a);
        verify(a, times(1)).setSuppressBeforeUnloadAutoClose(true);
        NavigationHandle within = mock(NavigationHandle.class);
        doReturn(true).when(within).hasCommitted();
        doReturn(true).when(within).isSameDocument();
        NavigationHandle on = mock(NavigationHandle.class);
        doReturn(true).when(on).hasCommitted();
        for (TabObserver o : PinnedPages.observersOf(a)) {
            o.onDidFinishNavigationInPrimaryMainFrame(a, within);
        }
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(List.of(), mWindow.done);
        for (TabObserver o : PinnedPages.observersOf(a)) {
            o.onDidFinishNavigationInPrimaryMainFrame(a, on);
        }
        PinnedPages.answer(a, /* leave= */ true);
        assertEquals(List.of("stayed"), mWindow.done);
        verify(a, times(2)).setSuppressBeforeUnloadAutoClose(true);
        verify(a, never()).setSuppressBeforeUnloadAutoClose(false);
        verify(a.getWebContents(), never()).dispatchBeforeUnload(true);
    }

    // A page that crashes while it is asked has nothing left to lose, and one whose tab is
    // destroyed holds up nothing.
    @Test
    public void aPageThatCrashesOrGoesAnswersNothing() {
        Tab crashed = mWindow.tab("crashed", true);
        Tab destroyed = mWindow.tab("destroyed", true);
        mWindow.close(crashed);
        mWindow.close(destroyed);
        for (TabObserver o : PinnedPages.observersOf(crashed)) o.onCrash(crashed);
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(List.of("sleep crashed", "all left"), mWindow.done);
        verifyAsked(destroyed, 1);
        mWindow.tabs.remove(destroyed);
        for (TabObserver o : PinnedPages.observersOf(destroyed)) o.onDestroyed(destroyed);
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(List.of("sleep crashed", "all left", "stayed"), mWindow.done);
        Tab next = mWindow.tab("next", true);
        mWindow.close(next);
        verifyAsked(next, 1);
        verify(next.getWebContents(), times(1)).dispatchBeforeUnload(anyBoolean());
    }
}
