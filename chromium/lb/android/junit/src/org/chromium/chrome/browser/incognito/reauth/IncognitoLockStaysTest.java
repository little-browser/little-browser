// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.incognito.reauth;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.supplier.ObservableSuppliers;
import org.chromium.base.supplier.OneshotSupplierImpl;
import org.chromium.base.supplier.SettableMonotonicObservableSupplier;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.base.test.RobolectricUtil;
import org.chromium.chrome.browser.layouts.LayoutStateProvider;
import org.chromium.chrome.browser.lifecycle.ActivityLifecycleDispatcher;
import org.chromium.chrome.browser.preferences.Pref;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.chrome.browser.tabmodel.TabModel;
import org.chromium.chrome.browser.tabmodel.TabModelSelector;
import org.chromium.components.prefs.PrefService;
import org.chromium.components.user_prefs.UserPrefs;
import org.chromium.components.user_prefs.UserPrefsJni;

import app.littlebrowser.lb.lock.BrowserLock;

/**
 * The lock over the incognito tabs stays as a regular tab under them goes
 * (android/patches/incognito-lock-stays.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class IncognitoLockStaysTest {
    private static final int TASK = 1;

    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private TabModelSelector mSelector;
    @Mock private TabModel mIncognito;
    @Mock private IncognitoReauthCoordinatorFactory mScreens;
    @Mock private IncognitoReauthCoordinator mLockScreen;
    @Mock private Profile mProfile;
    @Mock private PrefService mPrefs;
    @Mock private UserPrefs.Natives mUserPrefs;
    @Mock private BrowserLock.Natives mBrowserLock;

    private IncognitoReauthControllerImpl mLock;

    /** A window that shows its one incognito tab, locked as the user has left and come back. */
    @Before
    public void setUp() {
        BrowserLock.setNativesForTesting(mBrowserLock);
        BrowserLock.resetObserversForTesting();
        UserPrefsJni.setInstanceForTesting(mUserPrefs);
        doReturn(mPrefs).when(mUserPrefs).get(mProfile);
        doReturn(true).when(mPrefs).getBoolean(Pref.INCOGNITO_REAUTHENTICATION_FOR_ANDROID);
        IncognitoReauthManager.setIsIncognitoReauthFeatureAvailableForTesting(true);
        IncognitoReauthSettingUtils.setIsDeviceScreenLockEnabledForTesting(true);
        doReturn(mIncognito).when(mSelector).getModel(/* incognito= */ true);
        doReturn(1).when(mIncognito).getCount();
        doReturn(true).when(mScreens).getIsTabbedActivity();
        doReturn(true).when(mScreens).areDependenciesReadyFor(anyBoolean());
        doReturn(new OneshotSupplierImpl<>())
                .when(mScreens)
                .getTabSwitcherCustomViewManagerSupplier();
        doReturn(mLockScreen)
                .when(mScreens)
                .createIncognitoReauthCoordinator(any(), anyBoolean(), any());
        OneshotSupplierImpl<LayoutStateProvider> layouts = new OneshotSupplierImpl<>();
        layouts.set(mock(LayoutStateProvider.class));
        SettableMonotonicObservableSupplier<Profile> profile =
                ObservableSuppliers.createMonotonic();
        mLock =
                new IncognitoReauthControllerImpl(
                        mSelector,
                        mock(ActivityLifecycleDispatcher.class),
                        layouts,
                        profile,
                        mScreens,
                        () -> false,
                        TASK);
        profile.set(mProfile);
        RobolectricUtil.runAllBackgroundAndUi();
        doReturn(true).when(mSelector).isIncognitoBrandedModelSelected();
        mLock.onTaskVisibilityChanged(TASK, /* isVisible= */ false);
        mLock.onStartWithNative();
        assertTrue(mLock.isReauthPageShowing());
    }

    // The regular tabs were selected and the incognito ones again in one task: Chromium tells of
    // the first in the next.
    @Test
    public void theLockStaysWithTheIncognitoTabsBack() {
        mLock.onBeforeIncognitoTabModelSelected();
        mLock.onAfterRegularTabModelChanged();
        assertTrue(mLock.isReauthPageShowing());
        verify(mLockScreen, never()).hide(anyInt());
    }

    // It goes with the incognito tabs, which are locked again once they are back.
    @Test
    public void theLockGoesWithTheIncognitoTabs() {
        doReturn(false).when(mSelector).isIncognitoBrandedModelSelected();
        mLock.onAfterRegularTabModelChanged();
        assertFalse(mLock.isReauthPageShowing());
        doReturn(true).when(mSelector).isIncognitoBrandedModelSelected();
        mLock.onBeforeIncognitoTabModelSelected();
        assertTrue(mLock.isReauthPageShowing());
    }
}
