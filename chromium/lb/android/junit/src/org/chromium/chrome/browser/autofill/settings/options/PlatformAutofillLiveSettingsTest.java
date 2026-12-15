// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.autofill.settings.options;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.inOrder;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import static org.chromium.chrome.browser.autofill.settings.options.AutofillOptionsProperties.THIRD_PARTY_AUTOFILL_ENABLED;
import static org.chromium.chrome.browser.autofill.settings.options.AutofillOptionsProperties.THIRD_PARTY_TOGGLE_IS_READ_ONLY;

import android.content.ComponentName;
import android.view.autofill.AutofillManager;

import androidx.fragment.app.Fragment;
import androidx.fragment.app.FragmentFactory;
import androidx.fragment.app.testing.FragmentScenario;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.InOrder;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.shadow.api.Shadow;
import org.robolectric.shadows.ShadowAutofillManager;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.base.test.util.Features.DisableFeatures;
import org.chromium.base.test.util.Features.EnableFeatures;
import org.chromium.chrome.R;
import org.chromium.chrome.browser.autofill.PersonalDataManager;
import org.chromium.chrome.browser.autofill.PersonalDataManagerFactory;
import org.chromium.chrome.browser.autofill.autofill_ai.EntityDataManager;
import org.chromium.chrome.browser.autofill.autofill_ai.EntityDataManagerFactory;
import org.chromium.chrome.browser.device_reauth.ReauthenticatorBridge;
import org.chromium.chrome.browser.feedback.FeedbackPolicyManager;
import org.chromium.chrome.browser.feedback.HelpAndFeedbackLauncher;
import org.chromium.chrome.browser.feedback.HelpAndFeedbackLauncherFactory;
import org.chromium.chrome.browser.flags.ChromeFeatureList;
import org.chromium.chrome.browser.preferences.Pref;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.chrome.browser.profiles.ProfileManagerUtils;
import org.chromium.chrome.browser.profiles.ProfileManagerUtilsJni;
import org.chromium.components.prefs.PrefService;
import org.chromium.components.user_prefs.UserPrefsJni;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modelutil.PropertyModel;

/**
 * Settings' "Autofill using another service" applies at once, without Chromium's restart dialog
 * (android/patches/platform-autofill-live.patch): open tabs make their contents again instead
 * (PlatformAutofillLiveTest).
 */
@RunWith(BaseRobolectricTestRunner.class)
@EnableFeatures({ChromeFeatureList.AUTOFILL_AI_ONLINE_MODEL_TOGGLE_NEW_TITLE})
@DisableFeatures({
    ChromeFeatureList.AUTOFILL_AI_WITH_DATA_SCHEMA,
    ChromeFeatureList.AUTOFILL_AI_REAUTH_REQUIRED,
    ChromeFeatureList.AUTOFILL_AI_USE_PRIVATE_AI
})
public class PlatformAutofillLiveSettingsTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();
    @Mock private UserPrefsJni mUserPrefsJni;
    @Mock private ProfileManagerUtils.Natives mProfileManagerUtilsJni;
    @Mock private PrefService mPrefs;
    @Mock private Profile mProfile;
    @Mock private HelpAndFeedbackLauncher mHelpAndFeedbackLauncher;
    @Mock private FeedbackPolicyManager mFeedbackPolicyManager;
    @Mock private Runnable mRestart;
    @Mock private ModalDialogManager mDialogManager;
    @Mock private EntityDataManager mEntityDataManager;
    @Mock private PersonalDataManager mPersonalDataManager;
    @Mock private ReauthenticatorBridge mReauthenticatorBridge;

    private ShadowAutofillManager mAutofillManager;
    private AutofillOptionsFragment mFragment;
    private FragmentScenario<AutofillOptionsFragment> mScenario;

    @Before
    public void setUp() {
        ReauthenticatorBridge.setInstanceForTesting(mReauthenticatorBridge);
        EntityDataManagerFactory.setInstanceForTesting(mEntityDataManager);
        PersonalDataManagerFactory.setInstanceForTesting(mPersonalDataManager);
        ProfileManagerUtilsJni.setInstanceForTesting(mProfileManagerUtilsJni);
        UserPrefsJni.setInstanceForTesting(mUserPrefsJni);
        doReturn(mPrefs).when(mUserPrefsJni).get(mProfile);
        doReturn(mProfile).when(mProfile).getOriginalProfile();
        HelpAndFeedbackLauncherFactory.setInstanceForTesting(mHelpAndFeedbackLauncher);
        FeedbackPolicyManager.setInstanceForTesting(mFeedbackPolicyManager);
        doReturn(true).when(mPrefs).getBoolean(Pref.AUTOFILL_THIRD_PARTY_PASSWORD_MANAGERS_ALLOWED);
        ShadowAutofillManager autofillManager =
                Shadow.extract(
                        RuntimeEnvironment.getApplication()
                                .getSystemService(AutofillManager.class));
        autofillManager.setEnabled(true);
        autofillManager.setAutofillSupported(true);
        mAutofillManager = autofillManager;
        autofillManager.setAutofillServiceComponentName(
                new ComponentName("com.example.pass", "com.example.pass.AutofillService"));

        mScenario =
                FragmentScenario.launchInContainer(
                        AutofillOptionsFragment.class,
                        AutofillOptionsFragment.createRequiredArgs(
                                AutofillOptionsReferrer.SETTINGS),
                        R.style.Theme_BrowserUI_DayNight,
                        new FragmentFactory() {
                            @Override
                            public Fragment instantiate(ClassLoader classLoader, String className) {
                                Fragment fragment = super.instantiate(classLoader, className);
                                if (fragment instanceof AutofillOptionsFragment options) {
                                    options.setProfile(mProfile);
                                }
                                return fragment;
                            }
                        });
        mScenario.onFragment(fragment -> mFragment = fragment);
    }

    @After
    public void tearDown() {
        mScenario.close();
    }

    /** "Autofill using another service" reads back what was last set, starting at {@code on}. */
    private void settingStartsAs(boolean on) {
        boolean[] setting = {on};
        doAnswer(invocation -> setting[0])
                .when(mPrefs)
                .getBoolean(Pref.AUTOFILL_USING_PLATFORM_AUTOFILL);
        doAnswer(
                        invocation -> {
                            setting[0] = invocation.getArgument(1);
                            return null;
                        })
                .when(mPrefs)
                .setBoolean(eq(Pref.AUTOFILL_USING_PLATFORM_AUTOFILL), anyBoolean());
    }

    @Test
    public void choosingAnotherServiceAppliesWithoutARestart() {
        settingStartsAs(false);
        PropertyModel model =
                new AutofillOptionsCoordinator(mFragment, () -> mDialogManager, mRestart)
                        .initializeNow();

        mFragment.getThirdPartyFillingOption().getOptInButton().performClick();

        verify(mPrefs).setBoolean(eq(Pref.AUTOFILL_USING_PLATFORM_AUTOFILL), eq(true));
        assertTrue(model.get(THIRD_PARTY_AUTOFILL_ENABLED));
        verify(mDialogManager, never()).showDialog(any(), anyInt());
        verify(mRestart, never()).run();
    }

    @Test
    public void theSwitchShowsWhatItAllowsAfterAChange() {
        // On, while Android's autofill service is Google's: first run's pick, then the user
        // backed out of Android's autofill picker.
        mAutofillManager.setAutofillServiceComponentName(
                new ComponentName(
                        "com.google.android.gms",
                        "com.google.android.gms.autofill.service.AutofillService"));
        settingStartsAs(true);
        PropertyModel model =
                new AutofillOptionsCoordinator(mFragment, () -> mDialogManager, mRestart)
                        .initializeNow();
        assertFalse(model.get(THIRD_PARTY_TOGGLE_IS_READ_ONLY));

        mFragment.getThirdPartyFillingOption().getDefaultButton().performClick();

        // Off now, it can't be turned on again with Google's service, as after a restart.
        assertFalse(model.get(THIRD_PARTY_AUTOFILL_ENABLED));
        assertTrue(model.get(THIRD_PARTY_TOGGLE_IS_READ_ONLY));
    }

    @Test
    public void choosingChromiumsOwnAppliesWithoutARestart() {
        settingStartsAs(true);
        PropertyModel model =
                new AutofillOptionsCoordinator(mFragment, () -> mDialogManager, mRestart)
                        .initializeNow();

        mFragment.getThirdPartyFillingOption().getDefaultButton().performClick();

        // The service's package is forgotten before the pref changes: the change applies when the
        // pref does, and a stored package that is the current service still counts as choosing it.
        InOrder inOrder = inOrder(mPrefs);
        inOrder.verify(mPrefs)
                .setString(Pref.AUTOFILL_THIRD_PARTY_PACKAGE_USED_FOR_PLATFORM_AUTOFILL, "");
        inOrder.verify(mPrefs).setBoolean(eq(Pref.AUTOFILL_USING_PLATFORM_AUTOFILL), eq(false));
        assertFalse(model.get(THIRD_PARTY_AUTOFILL_ENABLED));
        verify(mDialogManager, never()).showDialog(any(), anyInt());
        verify(mRestart, never()).run();
    }
}
