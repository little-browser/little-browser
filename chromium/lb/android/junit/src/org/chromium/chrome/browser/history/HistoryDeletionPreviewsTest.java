// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.history;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;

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
import org.chromium.chrome.browser.profiles.Profile;

import app.littlebrowser.lb.tabs.TabPreviews;

import java.util.ArrayList;
import java.util.List;

/**
 * Pages deleted from history, in History, in the address's suggestions or on another synced device,
 * take home's pictures of their sites' tabs along; pages it drops for their age don't
 * (android/patches/tab-previews-cleared.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class HistoryDeletionPreviewsTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();
    @Mock private HistoryDeletionBridge.Natives mNatives;
    @Mock private Profile mProfile;

    private HistoryDeletionBridge mBridge;

    @Before
    public void setUp() {
        HistoryDeletionBridgeJni.setInstanceForTesting(mNatives);
        mBridge = new HistoryDeletionBridge(mProfile);
        TabPreviews.restartForTesting();
        for (String site : List.of("a.example", "b.example")) {
            TabPreviews.get()
                    .put(site, site, Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888));
        }
    }

    private static Bitmap preview(String site) {
        RobolectricUtil.runAllBackgroundAndUi();
        List<Bitmap> got = new ArrayList<>();
        TabPreviews.get().load(site, site, got::add);
        RobolectricUtil.runAllBackgroundAndUi();
        assertEquals(1, got.size());
        return got.get(0);
    }

    private void deleted(boolean allTime, boolean expired, String... urls) {
        // A page removed by its address has no time range.
        mBridge.onURLsDeleted(
                new HistoryDeletionInfo(urls, /* isTimeRangeValid= */ allTime, allTime, expired));
    }

    @Test
    public void aDeletedPageTakesItsSitesPicturesAlong() {
        deleted(/* allTime= */ false, /* expired= */ true, "https://a.example/1");
        assertNotNull(preview("a.example"));
        deleted(/* allTime= */ false, /* expired= */ false, "https://a.example/1");
        assertNull(preview("a.example"));
        assertNotNull(preview("b.example"));
        deleted(/* allTime= */ true, /* expired= */ false);
        assertNull(preview("b.example"));
    }
}
