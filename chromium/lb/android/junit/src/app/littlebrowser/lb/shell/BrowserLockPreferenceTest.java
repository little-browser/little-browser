// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.Mockito.verify;

import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.robolectric.Robolectric;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;

/** Settings' Lock Little Browser row: what it says, and that a change takes the unlock. */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class BrowserLockPreferenceTest {
    private final FakeLock mLock = new FakeLock();
    private SyncSettingsTest.DialogActivity mActivity;

    @Before
    public void setUp() {
        BrowserLock.setNativesForTesting(mLock);
        BrowserLock.resetObserversForTesting();
        mActivity = Robolectric.buildActivity(SyncSettingsTest.DialogActivity.class).setup().get();
    }

    @After
    public void tearDown() {
        BrowserLock.resetObserversForTesting();
    }

    private BrowserLockPreference row() {
        BrowserLockPreference row = new BrowserLockPreference(mActivity, null);
        row.onAttached();
        return row;
    }

    @Test
    public void itSaysTheSettingAndWhatItAsksFor() {
        mLock.setting = 3;
        BrowserLockPreference row = row();
        assertTrue(row.isVisible());
        assertTrue(row.isEnabled());
        assertEquals("Lock Little Browser", row.getTitle());
        assertEquals(
                "choice 3\nAsks for your fingerprint, face or phone lock", row.getSummary());
        // Changed elsewhere, such as by the first-run question.
        mLock.setting = 1;
        BrowserLock.notifyForTesting();
        assertTrue(row.getSummary().toString().startsWith("choice 1\n"));
        row.onDetached();
    }

    @Test
    public void withoutAScreenLockItIsFadedAndSaysWhy() {
        mLock.canAsk = false;
        BrowserLockPreference row = row();
        assertFalse(row.isEnabled());
        assertEquals("Set a screen lock on this phone first", row.getSummary());
        row.onDetached();
    }

    @Test
    @Config(sdk = 29)
    public void notThereOnAndroid10() {
        assertFalse(row().isVisible());
    }

    @Test
    public void pickingAChoiceTakesTheUnlock() {
        BrowserLockPreference row = row();
        pick(row, 2);
        assertTrue(mLock.asking());
        mLock.answer(false);
        assertEquals(BrowserLock.NEVER, mLock.setting);
        assertTrue(row.getSummary().toString().startsWith("choice 0\n"));
    }

    @Test
    public void unlockedTheChoiceIsSet() {
        BrowserLockPreference row = row();
        pick(row, 2);
        mLock.answer(true);
        assertEquals(3, mLock.setting);
        assertTrue(row.getSummary().toString().startsWith("choice 3\n"));
    }

    @Test
    public void pickingTheSettingItHasAsksForNothing() {
        pick(row(), 0);
        assertFalse(mLock.asking());
    }

    private void pick(BrowserLockPreference row, int index) {
        row.onClick();
        ArgumentCaptor<PropertyModel> shown = ArgumentCaptor.forClass(PropertyModel.class);
        verify(mActivity.mDialogs).showDialog(shown.capture(), anyInt());
        ViewGroup list = (ViewGroup) shown.getValue().get(ModalDialogProperties.CUSTOM_VIEW);
        View choice = list.getChildAt(index);
        assertEquals("choice " + mLock.choices()[index], ((TextView) choice).getText().toString());
        choice.performClick();
    }
}
