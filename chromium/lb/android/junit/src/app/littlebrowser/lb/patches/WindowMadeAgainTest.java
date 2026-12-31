// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.CALLS_REAL_METHODS;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.withSettings;

import android.app.Activity;

import org.junit.After;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.util.ReflectionHelpers;

import org.chromium.base.ObserverList;
import org.chromium.base.TriState;
import org.chromium.base.UserDataHost;
import org.chromium.base.supplier.OneshotSupplierImpl;
import org.chromium.base.supplier.SupplierUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.app.tabmodel.AsyncTabParamsManagerSingleton;
import org.chromium.chrome.browser.tab.Tab;
import org.chromium.chrome.browser.tab.TabDelegateFactory;
import org.chromium.chrome.browser.tab.TabLaunchType;
import org.chromium.chrome.browser.tabmodel.AsyncTabParamsManager;
import org.chromium.chrome.browser.tabmodel.ChromeTabCreator;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabPersistentStoreImpl;
import org.chromium.chrome.browser.tabmodel.TabReparentingParams;
import org.chromium.chrome.browser.tabpersistence.TabMetadataFileManager;
import org.chromium.ui.base.WindowAndroid;
import org.chromium.url.GURL;

import app.littlebrowser.lb.shell.SleepingTabs;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;

/**
 * Chromium's browser window made again (light or dark mode changed): a tab that slept isn't loaded
 * as it is given back (android/patches/asleep-tabs-stay.patch), and the regular tabs' shown one is
 * restored as such behind incognito (shown-tab-stays.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class WindowMadeAgainTest {
    @After
    public void tearDown() {
        AsyncTabParamsManagerSingleton.getInstance().getAsyncTabParams().clear();
        SleepingTabs.clear();
    }

    @Test
    public void aTabThatSleptIsntLoadedAsItIsGivenBack() {
        SleepingTabs.sleep(456);
        verify(givenBack(456, "https"), never()).reload();
        Tab file = givenBack(456, "file");
        verify(file, never()).reload();
        verify(file, never()).reloadIgnoringCache();
    }

    @Test
    public void anotherThatNeedsLoadingIs() {
        SleepingTabs.sleep(456);
        verify(givenBack(457, "https")).reload();
        verify(givenBack(457, "file")).reloadIgnoringCache();
    }

    // Chromium takes the first regular tab it adds behind the incognito ones on screen as the one
    // the regular tabs show: that is the one they showed (shown-tab-stays.patch).
    @Test
    public void theRegularTabsKeepTheirShownOneBehindIncognito() {
        assertEquals(List.of(11, 21), restoredFirst(/* incognitoShown= */ true, 10, 11));
        // No incognito tab came back.
        assertEquals(21, (int) restoredFirst(/* incognitoShown= */ true).get(0));
        assertEquals(21, (int) restoredFirst(/* incognitoShown= */ false, 10, 11).get(0));
    }

    /**
     * The first two tabs restored of the incognito ones, whose last was shown, and the regular
     * ones 20, 21 and 22, of which 21 was.
     */
    private static List<Integer> restoredFirst(boolean incognitoShown, int... incognito) {
        TabPersistentStoreImpl store =
                mock(TabPersistentStoreImpl.class, withSettings().defaultAnswer(CALLS_REAL_METHODS));
        ArrayDeque<TabPersistentStoreImpl.TabRestoreDetails> list = new ArrayDeque<>();
        ReflectionHelpers.setField(store, "mTabsToRestore", list);
        ReflectionHelpers.setField(store, "mObservers", new ObserverList<>());
        TabMetadataFileManager.OnTabStateReadCallback read =
                ReflectionHelpers.callInstanceMethod(
                        store,
                        "createOnTabStateReadCallback",
                        ReflectionHelpers.ClassParameter.from(boolean.class, incognitoShown),
                        ReflectionHelpers.ClassParameter.from(boolean.class, false));
        int index = 0;
        for (int id : incognito) {
            boolean shown = id == incognito[incognito.length - 1];
            read.onDetailsRead(index++, id, "https://i/", TriState.TRUE, false, shown);
        }
        for (int id = 20; id <= 22; id++) {
            read.onDetailsRead(index++, id, "https://r/", TriState.FALSE, id == 21, false);
        }
        List<Integer> ids = new ArrayList<>();
        for (TabPersistentStoreImpl.TabRestoreDetails tab : list) ids.add(tab.id);
        assertEquals(incognito.length + 3, ids.size());
        return ids.subList(0, 2);
    }

    /** A discarded tab {@code id}, on a page of {@code scheme}, given to a new window. */
    private static Tab givenBack(int id, String scheme) {
        Tab tab = mock(Tab.class);
        doReturn(id).when(tab).getId();
        GURL url = mock(GURL.class);
        doReturn(scheme).when(url).getScheme();
        doReturn(url).when(tab).getUrl();
        doReturn(new UserDataHost()).when(tab).getUserDataHost();
        doReturn(true).when(tab).needsReload();
        AsyncTabParamsManager params = AsyncTabParamsManagerSingleton.getInstance();
        params.add(id, new TabReparentingParams(tab, null));
        ChromeTabCreator creator =
                new ChromeTabCreator(
                        Robolectric.buildActivity(Activity.class).setup().get(),
                        mock(WindowAndroid.class),
                        () -> mock(TabDelegateFactory.class),
                        new OneshotSupplierImpl<>(),
                        /* incognito= */ false,
                        params,
                        SupplierUtils.ofNull(),
                        SupplierUtils.ofNull());
        TabModel model = mock(TabModel.class);
        creator.setTabModel(model);
        // The class isn't public.
        Class<?> order =
                ReflectionHelpers.loadClass(
                        WindowMadeAgainTest.class.getClassLoader(),
                        "org.chromium.chrome.browser.tabmodel.TabModelOrderController");
        ReflectionHelpers.setField(creator, "mOrderController", mock(order));
        creator.createFrozenTab(/* state= */ null, id, /* index= */ 0);
        verify(model).addTab(eq(tab), eq(0), eq(TabLaunchType.FROM_RESTORE), anyInt());
        return tab;
    }
}
