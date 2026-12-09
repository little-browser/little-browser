// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;

import android.content.ClipboardManager;
import android.content.Context;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.shadows.ShadowToast;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** A copy button's text goes on the clipboard, and it says so; empty text copies nothing. */
@RunWith(BaseRobolectricTestRunner.class)
public class CopyTextTest {
    private final Context mContext = ApplicationProvider.getApplicationContext();

    private ClipboardManager clipboard() {
        return (ClipboardManager) mContext.getSystemService(Context.CLIPBOARD_SERVICE);
    }

    @Test
    public void theTextGoesOnTheClipboardAsItShows() {
        CopyText.copy(mContext, "1234 5678", R.string.lb_sync_copied);
        assertEquals("1234 5678", clipboard().getPrimaryClip().getItemAt(0).getText().toString());
        assertEquals(mContext.getString(R.string.lb_sync_copied), ShadowToast.getTextOfLatestToast());
    }

    @Test
    public void emptyTextCopiesNothing() {
        CopyText.copy(mContext, "", R.string.lb_sync_copied);
        assertFalse(clipboard().hasPrimaryClip());
    }
}
