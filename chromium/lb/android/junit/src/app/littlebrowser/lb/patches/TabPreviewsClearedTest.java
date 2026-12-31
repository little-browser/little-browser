// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.clearInvocations;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.times;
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
import org.chromium.base.test.RobolectricUtil;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.browsing_data.BrowsingDataBridge;
import org.chromium.chrome.browser.browsing_data.BrowsingDataBridgeJni;
import org.chromium.chrome.browser.browsing_data.BrowsingDataType;
import org.chromium.chrome.browser.browsing_data.TimePeriod;
import org.chromium.chrome.browser.profiles.Profile;
import org.chromium.components.browser_ui.site_settings.SiteSettingsDelegate;
import org.chromium.components.browser_ui.site_settings.Website;
import org.chromium.components.browser_ui.site_settings.WebsiteAddress;

import app.littlebrowser.lb.tabs.TabPreviews;

/**
 * Deleting browsing data tells home's pictures of tabs' pages (TabPreviews, which decides which
 * go), on the screens for it and for a site's data (android/patches/tab-previews-cleared.patch),
 * and deletes Chromium's data as before. HistoryDeletionPreviewsTest has history's.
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
        TabPreviews.get().setOnDeleted(() -> mCleared++);
        TabPreviews.get()
                .put("t1", "a.example", Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888));
    }

    /** As a screen does, which waits to hear that it is done. */
    private void delete(int... types) {
        delete(() -> {}, types);
    }

    private void delete(BrowsingDataBridge.@Nullable OnClearBrowsingDataListener done, int... types) {
        BrowsingDataBridge.getForProfile(mProfile)
                .clearBrowsingData(done, types, TimePeriod.LAST_HOUR);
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

    // Chromium clears its cache itself as the phone's language changes: no screen waits for that.
    @Test
    public void chromiumsOwnClearingLeavesThem() {
        delete(/* done= */ null, BrowsingDataType.CACHE);
        assertEquals(0, mCleared);
        assertEquals(true, hasPreview());
        clearInvocations(mNatives);
        delete(BrowsingDataType.CACHE);
        assertEquals(1, mCleared);
    }

    // Site settings, a page's own and Android's all delete a site's data here.
    @Test
    public void aSitesDataTakesItsOwnAlong() {
        SiteSettingsDelegate settings = mock(SiteSettingsDelegate.class);
        doReturn(true).when(settings).isBrowsingDataModelFeatureEnabled();
        new Website(WebsiteAddress.create("https://b.example"), null)
                .clearAllStoredData(settings, () -> {});
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(true, hasPreview());
        new Website(WebsiteAddress.create("https://www.a.example"), null)
                .clearAllStoredData(settings, () -> {});
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(false, hasPreview());
        verify(settings, times(2)).getBrowsingDataModel(any());
    }

    @Test
    public void nothingElseDoes() {
        delete(BrowsingDataType.FORM_DATA, BrowsingDataType.SITE_SETTINGS);
        assertEquals(0, mCleared);
        assertEquals(true, hasPreview());
    }
}
