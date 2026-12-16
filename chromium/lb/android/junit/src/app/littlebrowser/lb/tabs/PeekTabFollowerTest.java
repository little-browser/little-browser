// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.verify;

import app.littlebrowser.lb.tabs.TabRules.PeekTabAction;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.ui.base.WindowAndroid;

import java.util.ArrayList;
import java.util.List;

/**
 * A Peek follows the tab it was opened over (android/patches/peek-follows-tab.patch): hidden, its
 * page kept, while another tab is shown; back, as it was, with its tab; gone with its tab. The rule
 * is lb-core's (TabRules.peekTabAction), given here as the desktop's (the native side is lb-core,
 * tested there); this tests what the follower asks it and does with the answer.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PeekTabFollowerTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();
    @Mock private TabRules.Natives mRules;

    private final WindowAndroid mWindow = mock(WindowAndroid.class);
    private final Tab mPeekTab = tab(mWindow);
    private final Tab mOtherTab = tab(mWindow);
    private final List<String> mDone = new ArrayList<>();
    private final List<Runnable> mAfterTabChange = new ArrayList<>();
    private @Nullable Tab mShown;
    private @Nullable Tab mTabOfPeek;
    private boolean mPeekShown;
    private PeekTabFollower mFollower;

    private static Tab tab(WindowAndroid window) {
        Tab tab = mock(Tab.class);
        doReturn(window).when(tab).getWindowAndroid();
        return tab;
    }

    @Before
    public void setUp() {
        TabRules.setNativesForTesting(mRules);
        // lb-core's rule, as the desktop's tests have it.
        for (boolean inWindow : new boolean[] {false, true}) {
            for (boolean tabShown : new boolean[] {false, true}) {
                for (boolean peekShown : new boolean[] {false, true}) {
                    int action =
                            !inWindow
                                    ? PeekTabAction.CLOSE
                                    : tabShown == peekShown
                                            ? PeekTabAction.NONE
                                            : tabShown ? PeekTabAction.SHOW : PeekTabAction.HIDE;
                    doReturn(action).when(mRules).peekTabAction(inWindow, tabShown, peekShown);
                }
            }
        }
        mFollower =
                new PeekTabFollower(
                        new PeekTabFollower.Peek() {
                            @Override
                            public @Nullable Tab tab() {
                                return mTabOfPeek;
                            }

                            @Override
                            public boolean isShown() {
                                return mPeekShown;
                            }

                            @Override
                            public void hide() {
                                mDone.add("hide");
                                mPeekShown = false;
                            }

                            @Override
                            public void showAgain() {
                                mDone.add("show");
                                mPeekShown = true;
                            }

                            @Override
                            public void close() {
                                mDone.add("close");
                                mPeekShown = false;
                                mTabOfPeek = null;
                            }
                        },
                        mWindow,
                        () -> mShown,
                        mAfterTabChange::add);
        // A Peek open over its tab.
        mShown = mPeekTab;
        mTabOfPeek = mPeekTab;
        mPeekShown = true;
    }

    private void show(Tab tab) {
        mShown = tab;
        mFollower.onShownTabChanged(tab);
    }

    private void afterTabChange() {
        List<Runnable> tasks = new ArrayList<>(mAfterTabChange);
        mAfterTabChange.clear();
        for (Runnable task : tasks) task.run();
    }

    // Another tab shown hides the Peek; its tab shown again brings it back, once Chromium has
    // handled the change.
    @Test
    public void thePeekHidesForAnotherTabAndComesBackWithItsTab() {
        show(mOtherTab);
        assertEquals(List.of("hide"), mDone);
        verify(mRules).peekTabAction(true, false, true);
        show(mPeekTab);
        assertEquals(List.of("hide"), mDone);
        afterTabChange();
        assertEquals(List.of("hide", "show"), mDone);
        assertTrue(mPeekShown);
    }

    // Its tab shown and left again before the Peek came back: it stays hidden.
    @Test
    public void thePeekStaysHiddenIfItsTabIsLeftAgainAtOnce() {
        show(mOtherTab);
        show(mPeekTab);
        show(mOtherTab);
        afterTabChange();
        assertEquals(List.of("hide"), mDone);
        assertFalse(mPeekShown);
    }

    // A new Peek opened over another tab in the meantime: the old one doesn't come back over it.
    @Test
    public void anotherPeekInTheMeantimeKeepsTheOldOneAway() {
        show(mOtherTab);
        show(mPeekTab);
        mTabOfPeek = mOtherTab;
        afterTabChange();
        assertEquals(List.of("hide"), mDone);
    }

    // Its tab closed, or moved to another window: the Peek goes, shown or hidden.
    @Test
    public void thePeekGoesWithItsTab() {
        show(mOtherTab);
        doReturn(true).when(mPeekTab).isClosing();
        show(mOtherTab);
        assertEquals(List.of("hide", "close"), mDone);
        mDone.clear();
        // Shown over a tab that moves to another window.
        Tab moved = tab(mWindow);
        mShown = moved;
        mTabOfPeek = moved;
        mPeekShown = true;
        doReturn(mock(WindowAndroid.class)).when(moved).getWindowAndroid();
        show(mOtherTab);
        assertEquals(List.of("close"), mDone);
        mDone.clear();
        Tab destroyed = tab(mWindow);
        mTabOfPeek = destroyed;
        doReturn(true).when(destroyed).isDestroyed();
        show(mOtherTab);
        assertEquals(List.of("close"), mDone);
    }

    // No Peek, or no tab shown yet: nothing to do.
    @Test
    public void nothingWithoutAPeekOrATab() {
        mTabOfPeek = null;
        show(mOtherTab);
        mTabOfPeek = mPeekTab;
        mFollower.onShownTabChanged(null);
        assertEquals(List.of(), mDone);
    }

    // Chromium closing the sheet for another tab keeps the page; for anything else the Peek goes.
    @Test
    public void aSheetClosedForAnotherTabKeepsItsPage() {
        assertFalse(mFollower.closedForAnotherTab());
        mShown = mOtherTab;
        assertTrue(mFollower.closedForAnotherTab());
        doReturn(true).when(mPeekTab).isClosing();
        assertFalse(mFollower.closedForAnotherTab());
        mTabOfPeek = null;
        assertFalse(mFollower.closedForAnotherTab());
    }
}
