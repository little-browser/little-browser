// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.keyboard_accessory;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.mockito.Mockito.when;

import android.util.SparseArray;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.UnownedUserDataHost;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.keyboard_accessory.data.KeyboardAccessoryData.AccessorySheetData;
import org.chromium.chrome.browser.keyboard_accessory.data.Provider;
import org.chromium.content_public.browser.WebContents;
import org.chromium.ui.base.WindowAndroid;

import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

/**
 * The keyboard accessory's bridge takes no items once its native side is gone
 * (android/patches/platform-autofill-live.patch): items come back from a background task, and a
 * tab that makes its contents again keeps the old contents' sheets, whose items would call back
 * into the destroyed native side.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class ManualFillingComponentBridgeRenewTest {
    private static final long NATIVE_VIEW = 42;
    private static final int SHEET = AccessoryTabType.PASSWORDS;

    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private WindowAndroid mWindow;
    @Mock private WebContents mContents;

    private ManualFillingComponentBridge mBridge;
    private final List<AccessorySheetData> mShown = new ArrayList<>();

    @Before
    public void setUp() throws ReflectiveOperationException {
        // No accessory in this window: the bridge's own providers are all there is.
        when(mWindow.getUnownedUserDataHost()).thenReturn(new UnownedUserDataHost());
        Constructor<ManualFillingComponentBridge> constructor =
                ManualFillingComponentBridge.class.getDeclaredConstructor(
                        long.class, WindowAndroid.class, WebContents.class);
        constructor.setAccessible(true);
        mBridge = constructor.newInstance(NATIVE_VIEW, mWindow, mContents);

        // The sheet the page's items went to before.
        Provider<AccessorySheetData> sheet = new Provider<>();
        sheet.addObserver((typeId, data) -> mShown.add(data));
        Field providers = ManualFillingComponentBridge.class.getDeclaredField("mProviders");
        providers.setAccessible(true);
        @SuppressWarnings("unchecked")
        SparseArray<Provider<AccessorySheetData>> byType =
                (SparseArray<Provider<AccessorySheetData>>) providers.get(mBridge);
        byType.put(SHEET, sheet);
    }

    @Test
    public void itemsReachTheSheetWhileTheNativeSideIsThere() throws ReflectiveOperationException {
        AccessorySheetData items = new AccessorySheetData(SHEET, "Passwords", "");

        call("onItemsAvailable", items);

        assertEquals(1, mShown.size());
        assertSame(items, mShown.get(0));
    }

    @Test
    public void itemsThatComeBackAfterTheNativeSideWentAreDropped()
            throws ReflectiveOperationException {
        call("destroy");
        // The bridge empties its sheets as it goes.
        assertEquals(1, mShown.size());
        assertNull(mShown.get(0));

        call("onItemsAvailable", new AccessorySheetData(SHEET, "Passwords", ""));

        assertEquals(1, mShown.size());
    }

    private void call(String name, Object... args) throws ReflectiveOperationException {
        Class<?>[] types = new Class<?>[args.length];
        for (int i = 0; i < args.length; i++) types[i] = args[i].getClass();
        Method method = ManualFillingComponentBridge.class.getDeclaredMethod(name, types);
        method.setAccessible(true);
        method.invoke(mBridge, args);
    }
}
