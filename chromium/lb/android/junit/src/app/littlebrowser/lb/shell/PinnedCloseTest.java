// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.tabs.TabRules;
import app.littlebrowser.lb.tabs.TabRules.CloseOutcome;

import java.util.Arrays;
import java.util.List;

/**
 * Closing one tab: each of lb-core's outcomes (faked here) becomes what the shell does, and the
 * tab to show instead is asked of lb-core with each other tab's state.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PinnedCloseTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private TabRules.Natives mRules;

    private final TabInfo mPinned = new TabInfo(1, "https://mail.example/", "Mail", true);
    private final List<TabInfo> mOthers =
            Arrays.asList(
                    new TabInfo(2, "https://a/", "A", false), new TabInfo(3, "https://b/", "B", true));
    private final long[] mLastShown = {10, 20};

    @Before
    public void setUp() {
        TabRules.setNativesForTesting(mRules);
        mOthers.get(1).asleep = true;
        mOthers.get(0).groupId = "g";
        mOthers.get(0).groupCollapsed = true;
        doReturn(1).when(mRules).chooseTabToShow(any(), any(), any());
    }

    private void outcome(@CloseOutcome int outcome) {
        doReturn(outcome)
                .when(mRules)
                .decideClose(
                        anyBoolean(), anyBoolean(), anyBoolean(), anyBoolean(), anyBoolean(),
                        anyBoolean(), anyBoolean(), anyBoolean(), anyBoolean());
    }

    @Test
    public void theRulesOutcomeComesBackAsIs() {
        for (int outcome :
                new int[] {
                    CloseOutcome.CLOSE,
                    CloseOutcome.SLEEP,
                    CloseOutcome.SLEEP_ASKING_FIRST,
                    CloseOutcome.ALREADY_SLEEPING
                }) {
            outcome(outcome);
            assertEquals(outcome, PinnedClose.decide(mPinned, false, false));
        }
    }

    // The state lb-core decides on: a user close of the tab as it is.
    @Test
    public void theStatePassedIsTheTabsOwn() {
        TabInfo today = new TabInfo(4, "https://t/", "T", false);
        today.asleep = true;
        PinnedClose.decide(today, /* closedAlready= */ false, /* pageAgreed= */ false);
        verify(mRules)
                .decideClose(
                        eq(true), eq(false), eq(false), eq(false), eq(true), eq(false), eq(false),
                        eq(false), eq(false));
    }

    // What became of an earlier close reaches lb-core too: the tab's own state doesn't tell it.
    @Test
    public void anEarlierCloseReachesTheRule() {
        PinnedClose.decide(mPinned, /* closedAlready= */ true, /* pageAgreed= */ false);
        verify(mRules)
                .decideClose(
                        eq(true), eq(false), eq(true), eq(false), eq(false), eq(true), eq(false),
                        eq(false), eq(false));
        PinnedClose.decide(mPinned, /* closedAlready= */ false, /* pageAgreed= */ true);
        verify(mRules)
                .decideClose(
                        eq(true), eq(false), eq(true), eq(false), eq(false), eq(false), eq(false),
                        eq(false), eq(true));
    }

    // Each half of what tells that a page may hold unsaved input reaches lb-core as its own.
    @Test
    public void unsavedInputReachesTheRule() {
        mPinned.asksBeforeLeaving = true;
        PinnedClose.decide(mPinned, false, false);
        verify(mRules)
                .decideClose(
                        eq(true), eq(false), eq(true), eq(false), eq(false), eq(false), eq(true),
                        eq(false), eq(false));
        mPinned.asksBeforeLeaving = false;
        mPinned.hadUserEdits = true;
        PinnedClose.decide(mPinned, false, false);
        verify(mRules)
                .decideClose(
                        eq(true), eq(false), eq(true), eq(false), eq(false), eq(false), eq(false),
                        eq(true), eq(false));
    }

    @Test
    public void theTabToShowIsAskedWithEachOthersState() {
        assertEquals(1, PinnedClose.tabToShow(mOthers, mLastShown));
        ArgumentCaptor<boolean[]> asleep = ArgumentCaptor.forClass(boolean[].class);
        ArgumentCaptor<long[]> last = ArgumentCaptor.forClass(long[].class);
        ArgumentCaptor<boolean[]> collapsed = ArgumentCaptor.forClass(boolean[].class);
        verify(mRules).chooseTabToShow(asleep.capture(), last.capture(), collapsed.capture());
        assertArrayEquals(new boolean[] {false, true}, asleep.getValue());
        assertArrayEquals(new long[] {10, 20}, last.getValue());
        assertArrayEquals(new boolean[] {true, false}, collapsed.getValue());
    }
}
