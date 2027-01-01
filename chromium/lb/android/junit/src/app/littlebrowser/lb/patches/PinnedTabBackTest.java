// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;

import android.os.Build.VERSION_CODES;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import org.chromium.base.supplier.ObservableSuppliers;
import org.chromium.base.supplier.SettableNullableObservableSupplier;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.base.test.RobolectricUtil;
import org.chromium.chrome.browser.ChromeTabbedActivity;
import org.chromium.chrome.browser.back_press.MinimizeAppAndCloseTabBackPressHandler;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabLaunchType;
import org.chromium.chrome.browser.tab.TabObserver;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabModelSelectorBase;

import java.util.ArrayList;
import java.util.List;

/** Back closes no pinned tab, whatever opened it (android/patches/pinned-tab-back.patch). */
@RunWith(BaseRobolectricTestRunner.class)
// Android 13, from which Back that closes no tab is left to Android, which takes the app away.
@Config(sdk = VERSION_CODES.TIRAMISU)
public class PinnedTabBackTest {
    private final ChromeTabbedActivity mWindow = new ChromeTabbedActivity();
    private final List<TabObserver> mObservers = new ArrayList<>();

    @Before
    public void setUp() {
        TabModelSelectorBase selector = mock(TabModelSelectorBase.class);
        doReturn(mock(TabModel.class)).when(selector).getModel(anyBoolean());
        ReflectionHelpers.setField(mWindow, "mTabModelSelector", selector);
    }

    /** A tab a link opened, at its first page. */
    private Tab fromLink(boolean pinned) {
        Tab tab = mock(Tab.class);
        doReturn(true).when(tab).isInitialized();
        doReturn(TabLaunchType.FROM_LINK).when(tab).getLaunchType();
        doReturn(pinned).when(tab).getIsPinned();
        doAnswer(i -> mObservers.add(i.getArgument(0))).when(tab).addObserver(any());
        doAnswer(i -> mObservers.remove(i.getArgument(0))).when(tab).removeObserver(any());
        return tab;
    }

    @Test
    public void backClosesATabFromALinkUnlessItIsPinned() {
        assertTrue(mWindow.backShouldCloseTab(fromLink(/* pinned= */ false)));
        assertFalse(mWindow.backShouldCloseTab(fromLink(/* pinned= */ true)));
    }

    // Whether Back is the browser's to handle, as it closes the tab, follows the shown tab's pin.
    @Test
    public void pinningTheShownTabLeavesBackToAndroid() {
        Tab tab = fromLink(/* pinned= */ false);
        SettableNullableObservableSupplier<Tab> shown = ObservableSuppliers.createNullable(tab);
        MinimizeAppAndCloseTabBackPressHandler back =
                new MinimizeAppAndCloseTabBackPressHandler(
                        shown, mWindow::backShouldCloseTab, t -> false, t -> {}, t -> {});
        RobolectricUtil.runAllBackgroundAndUi();
        assertTrue(back.getHandleBackPressChangedSupplier().get());
        for (boolean pinned : new boolean[] {true, false}) {
            doReturn(pinned).when(tab).getIsPinned();
            for (TabObserver o : new ArrayList<>(mObservers)) o.onTabPinnedStateChanged(tab, pinned);
            assertEquals(!pinned, back.getHandleBackPressChangedSupplier().get());
        }
        back.destroy();
        assertEquals(List.of(), mObservers);
    }
}
