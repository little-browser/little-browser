// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.autofill.settings;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.view.WindowManager;

import androidx.appcompat.app.AppCompatActivity;

import org.junit.After;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;
import org.robolectric.android.controller.ActivityController;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.R;
import org.chromium.chrome.browser.autofill.CreditCardScanner;
import org.chromium.chrome.browser.autofill.PersonalDataManager;
import org.chromium.chrome.browser.autofill.PersonalDataManagerFactory;
import org.chromium.chrome.browser.profiles.Profile;

import app.littlebrowser.lb.lock.SecureWindow;

/**
 * A payment card's number stays out of screenshots, screen recordings and Recents while it is
 * edited (android/patches/card-editor-secure.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class CardEditorSecureTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private Profile mProfile;
    @Mock private PersonalDataManager mPersonalData;
    @Mock private CreditCardScanner mScanner;

    private ActivityController<AppCompatActivity> mController;
    private AppCompatActivity mSettings;

    @Before
    public void setUp() {
        PersonalDataManagerFactory.setInstanceForTesting(mPersonalData);
        CreditCardScanner.setFactory(delegate -> mScanner);
        mController = Robolectric.buildActivity(AppCompatActivity.class);
        mController.get().setTheme(R.style.Theme_Chromium_Settings);
        mSettings = mController.setup().get();
    }

    @After
    public void tearDown() {
        CreditCardScanner.setFactory(null);
        mController.destroy();
    }

    private void openEditor() {
        AutofillLocalCardEditor editor = new AutofillLocalCardEditor();
        editor.setProfile(mProfile);
        mSettings
                .getSupportFragmentManager()
                .beginTransaction()
                .add(android.R.id.content, editor)
                .commitNow();
    }

    private boolean isSecure() {
        return (mSettings.getWindow().getAttributes().flags
                        & WindowManager.LayoutParams.FLAG_SECURE)
                != 0;
    }

    @Test
    public void theCardEditorIsSecure() {
        assertFalse(isSecure());
        openEditor();
        assertTrue(isSecure());
    }

    // Android may bring the editor back while the browser is locked: the lock has the window secure
    // first then, and gives it up on the unlock.
    @Test
    public void unlockingTheBrowserKeepsItSecure() {
        SecureWindow.setSecure(mSettings, SecureWindow.LOCK, true);
        openEditor();
        SecureWindow.setSecure(mSettings, SecureWindow.LOCK, false);
        assertTrue(isSecure());
    }
}
