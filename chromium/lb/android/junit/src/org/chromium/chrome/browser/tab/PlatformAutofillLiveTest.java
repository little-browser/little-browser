// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.tab;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.anyLong;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.times;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.when;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.shadows.ShadowLooper;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.components.prefs.PrefChangeRegistrar;
import org.chromium.components.prefs.PrefChangeRegistrarJni;
import org.chromium.components.prefs.PrefService;
import org.chromium.components.user_prefs.UserPrefs;
import org.chromium.components.user_prefs.UserPrefsJni;
import org.chromium.content_public.browser.WebContents;

import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;

/**
 * A change to "Autofill using another service", or to Android's autofill service, applies to open
 * tabs without a restart (android/patches/platform-autofill-live.patch): the shown tab, if its
 * autofill client is no longer the kind its profile uses, makes its contents again from its own
 * history, after the pref change or Tab.show() that found it; a hidden tab when it is shown.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PlatformAutofillLiveTest {
    private static final int TAB_ID = 7;
    private static final long NATIVE_TAB = 1;

    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();
    @Mock private Profile mProfile;
    @Mock private WebContents mWebContents;
    @Mock private TabImpl.Natives mTabNatives;
    @Mock private UserPrefs.Natives mUserPrefsNatives;
    @Mock private PrefService mPrefs;
    @Mock private PrefChangeRegistrar.Natives mRegistrarNatives;

    private final List<WebContentsState> mRenewedFrom = new ArrayList<>();
    private boolean mHidden;
    private boolean mPdf;
    private WebContentsState mState;
    private TabImpl mTab;

    @Before
    public void setUp() {
        TabImplJni.setInstanceForTesting(mTabNatives);
        UserPrefsJni.setInstanceForTesting(mUserPrefsNatives);
        PrefChangeRegistrarJni.setInstanceForTesting(mRegistrarNatives);
        when(mUserPrefsNatives.get(mProfile)).thenReturn(mPrefs);
        when(mProfile.isNativeInitialized()).thenReturn(true);

        mTab =
                new TabImpl(TAB_ID, mProfile, TabLaunchType.FROM_CHROME_UI) {
                    @Override
                    public boolean isInitialized() {
                        return true;
                    }

                    @Override
                    public boolean isHidden() {
                        return mHidden;
                    }

                    @Override
                    public boolean isPdf() {
                        return mPdf;
                    }

                    @Override
                    void renewContents(WebContentsState state) {
                        mRenewedFrom.add(state);
                    }
                };
        mTab.setNativePtrForTesting(NATIVE_TAB);
        mTab.setWebContentsForTesting(mWebContents);

        mState = new WebContentsState(ByteBuffer.allocateDirect(1), 2);
        TabState tabState = new TabState();
        tabState.contentsState = mState;
        TabStateExtractor.setTabStateForTesting(TAB_ID, tabState);
    }

    @After
    public void tearDown() {
        TabStateExtractor.resetTabStatesForTesting();
    }

    @Test
    public void contentsWhoseClientIsCurrentStay() {
        when(mTabNatives.autofillClientIsCurrent(NATIVE_TAB)).thenReturn(true);

        assertFalse(mTab.renewContentsIfAutofillChanged());
        assertTrue(mRenewedFrom.isEmpty());
    }

    @Test
    public void contentsWithTheOtherClientAreMadeAgainFromTheirHistory() {
        when(mTabNatives.autofillClientIsCurrent(NATIVE_TAB)).thenReturn(false);

        assertTrue(mTab.renewContentsIfAutofillChanged());
        assertEquals(List.of(mState), mRenewedFrom);
    }

    @Test
    public void aTabWithoutContentsHasNothingToRenew() {
        mTab.setWebContentsForTesting(null);

        assertFalse(mTab.renewContentsIfAutofillChanged());
        verify(mTabNatives, never()).autofillClientIsCurrent(anyLong());
        assertTrue(mRenewedFrom.isEmpty());
    }

    @Test
    public void aClosingTabIsLeftAlone() {
        mTab.setClosing(true);

        assertFalse(mTab.renewContentsIfAutofillChanged());
        verify(mTabNatives, never()).autofillClientIsCurrent(anyLong());
        assertTrue(mRenewedFrom.isEmpty());
    }

    @Test
    public void aHiddenTabWaitsUntilItIsShown() {
        mHidden = true;
        when(mTabNatives.autofillClientIsCurrent(NATIVE_TAB)).thenReturn(false);

        assertFalse(mTab.renewContentsIfAutofillChanged());
        verify(mTabNatives, never()).autofillClientIsCurrent(anyLong());
        assertTrue(mRenewedFrom.isEmpty());
    }

    @Test
    public void aPdfKeepsItsContentsAndItsAnnotations() {
        mPdf = true;
        when(mTabNatives.autofillClientIsCurrent(NATIVE_TAB)).thenReturn(false);

        assertFalse(mTab.renewContentsIfAutofillChanged());
        assertTrue(mRenewedFrom.isEmpty());
    }

    @Test
    public void showingTheTabChecksItOnceItIsShown() {
        when(mTabNatives.autofillClientIsCurrent(NATIVE_TAB)).thenReturn(false);

        mTab.show(TabSelectionType.FROM_USER);
        mTab.show(TabSelectionType.FROM_USER);
        // Not inside show(), which a native call on these very contents can be under.
        assertTrue(mRenewedFrom.isEmpty());

        ShadowLooper.idleMainLooper();
        assertEquals(List.of(mState), mRenewedFrom);
        verify(mTabNatives, times(1)).autofillClientIsCurrent(NATIVE_TAB);
    }

    @Test
    public void aTabWhoseHistoryCantBeSavedKeepsItsContents() {
        when(mTabNatives.autofillClientIsCurrent(NATIVE_TAB)).thenReturn(false);
        TabStateExtractor.setTabStateForTesting(TAB_ID, null);

        assertFalse(mTab.renewContentsIfAutofillChanged());
        assertTrue(mRenewedFrom.isEmpty());
    }

    @Test
    public void changingThePrefRenewsTheContentsWithoutChromiumsFeature() throws Exception {
        // Chromium's AndroidAutofillPrefObserver feature is off by default; the pref is observed
        // regardless.
        mTab.initAutofillPrefObserver();
        PrefChangeRegistrar registrar = mTab.getPrefChangeRegistrarForTesting();
        assertNotNull(registrar);
        when(mTabNatives.autofillClientIsCurrent(NATIVE_TAB)).thenReturn(false);

        Method onChange =
                PrefChangeRegistrar.class.getDeclaredMethod("onPreferenceChange", String.class);
        onChange.setAccessible(true);
        onChange.invoke(registrar, TabImpl.AUTOFILL_PREF_USES_VIRTUAL_STRUCTURE);
        // Not inside the pref change, which runs inside whatever set the pref.
        assertTrue(mRenewedFrom.isEmpty());

        ShadowLooper.idleMainLooper();
        assertEquals(List.of(mState), mRenewedFrom);
    }
}
