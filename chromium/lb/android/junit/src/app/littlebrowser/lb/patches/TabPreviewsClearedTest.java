// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;

import android.graphics.Bitmap;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.browsing_data.BrowsingDataBridge;
import org.chromium.chrome.browser.browsing_data.BrowsingDataBridgeJni;
import org.chromium.chrome.browser.browsing_data.BrowsingDataType;
import org.chromium.chrome.browser.browsing_data.TimePeriod;
import org.chromium.chrome.browser.profiles.Profile;

import app.littlebrowser.lb.tabs.TabPreviews;

/**
 * Deleting browsing data deletes home's pictures of tabs' pages with the data that shows what was
 * visited (android/patches/tab-previews-cleared.patch), and Chromium's data as before.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class TabPreviewsClearedTest {
    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private BrowsingDataBridge.Natives mNatives;
    @Mock private Profile mProfile;

    private int mCleared;

    @Before
    public void setUp() {
        BrowsingDataBridgeJni.setInstanceForTesting(mNatives);
        doReturn(mProfile).when(mProfile).getOriginalProfile();
        TabPreviews.restartForTesting();
        TabPreviews.get().setOnCleared(() -> mCleared++);
        TabPreviews.get()
                .put("t1", "a.example", Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888));
    }

    private void delete(int... types) {
        BrowsingDataBridge.getForProfile(mProfile)
                .clearBrowsingData(/* listener= */ null, types, TimePeriod.LAST_HOUR);
        verify(mNatives)
                .clearBrowsingData(
                        eq(mProfile), any(), eq(types), eq(TimePeriod.LAST_HOUR), any(), any());
    }

    private boolean hasPreview() {
        boolean[] has = {false};
        // In memory, or, deleted, not until a file has been looked for.
        TabPreviews.get().load("t1", "a.example", bitmap -> has[0] = bitmap != null);
        return has[0];
    }

    @Test
    public void historyTakesThemAlong() {
        assertEquals(true, hasPreview());
        delete(BrowsingDataType.HISTORY);
        assertEquals(false, hasPreview());
        assertEquals(1, mCleared);
    }

    @Test
    public void soDoCachedImagesAndSiteData() {
        delete(BrowsingDataType.FORM_DATA, BrowsingDataType.CACHE);
        assertEquals(1, mCleared);
        delete(BrowsingDataType.SITE_DATA, BrowsingDataType.HISTORY);
        assertEquals(2, mCleared);
    }

    @Test
    public void nothingElseDoes() {
        delete(BrowsingDataType.FORM_DATA, BrowsingDataType.SITE_SETTINGS);
        assertEquals(0, mCleared);
        assertEquals(true, hasPreview());
    }
}
