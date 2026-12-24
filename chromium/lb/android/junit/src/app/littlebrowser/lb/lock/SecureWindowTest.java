// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.lock;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.view.WindowManager;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

/** One window flag, two owners: neither undoes what the other, or the activity itself, wants. */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class SecureWindowTest {
    /** Notes what Recents is told. */
    public static class NotingActivity extends Activity {
        final List<Boolean> mPictures = new ArrayList<>();

        @Override
        public void setRecentsScreenshotEnabled(boolean enabled) {
            mPictures.add(enabled);
        }
    }

    private NotingActivity mActivity;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(NotingActivity.class).create().get();
    }

    private boolean secure() {
        return (mActivity.getWindow().getAttributes().flags
                        & WindowManager.LayoutParams.FLAG_SECURE)
                != 0;
    }

    @Test
    public void itStaysSecureUntilNeitherWantsIt() {
        SecureWindow.setSecure(mActivity, SecureWindow.PAGE, true);
        SecureWindow.setSecure(mActivity, SecureWindow.LOCK, true);
        SecureWindow.setSecure(mActivity, SecureWindow.LOCK, false);
        assertTrue(secure());
        SecureWindow.setSecure(mActivity, SecureWindow.LOCK, true);
        SecureWindow.setSecure(mActivity, SecureWindow.PAGE, false);
        assertTrue(secure());
        SecureWindow.setSecure(mActivity, SecureWindow.LOCK, false);
        assertFalse(secure());
    }

    @Test
    public void theLockLeavesAFlagTheActivitySetItself() {
        mActivity.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        SecureWindow.setSecure(mActivity, SecureWindow.LOCK, false);
        assertTrue(secure());
        SecureWindow.setSecure(mActivity, SecureWindow.LOCK, true);
        SecureWindow.setSecure(mActivity, SecureWindow.LOCK, false);
        assertTrue(secure());
        // Chromium's own code clears it, as without us.
        SecureWindow.setSecure(mActivity, SecureWindow.PAGE, false);
        assertFalse(secure());
    }

    @Test
    public void recentsIsToldOnlyOfChanges() {
        SecureWindow.setNoPicture(mActivity, SecureWindow.LOCK, false);
        assertEquals(List.of(), mActivity.mPictures);
        SecureWindow.setNoPicture(mActivity, SecureWindow.LOCK, true);
        SecureWindow.setNoPicture(mActivity, SecureWindow.PAGE, true);
        SecureWindow.setNoPicture(mActivity, SecureWindow.LOCK, false);
        assertEquals(List.of(false), mActivity.mPictures);
        SecureWindow.setNoPicture(mActivity, SecureWindow.PAGE, false);
        assertEquals(List.of(false, true), mActivity.mPictures);
    }

    @Test
    @Config(sdk = 31)
    public void android12HasNoSuchCall() {
        SecureWindow.setNoPicture(mActivity, SecureWindow.LOCK, true);
        assertEquals(List.of(), mActivity.mPictures);
    }
}
