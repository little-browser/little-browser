// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.browserservices;

import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.eq;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.content.Intent;
import android.net.Uri;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.components.embedder_support.util.Origin;

/**
 * Only Android says that an installed web app went away, never another app
 * (android/patches/no-test-entry-points.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class InstalledWebappDebugBroadcastTest {
    private static final String PACKAGE = "com.example.webapp";

    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private InstalledWebappBroadcastReceiver.ClearDataStrategy mClearData;

    @Before
    public void setUp() {
        InstalledWebappDataRegister.registerPackageForOrigin(
                "Example", PACKAGE, "example.com", Origin.create("https://www.example.com"));
    }

    private void receive(String action) {
        Intent intent = new Intent(action, Uri.parse("package:" + PACKAGE));
        intent.putExtra(Intent.EXTRA_UID, 23);
        new InstalledWebappBroadcastReceiver(mClearData)
                .onReceive(ApplicationProvider.getApplicationContext(), intent);
    }

    @Test
    public void anotherAppsBroadcastDoesNothing() {
        receive(
                "org.chromium.chrome.browser.browserservices"
                        + ".InstalledWebappBroadcastReceiver.DEBUG");
        verify(mClearData, never()).execute(any(), any(), anyBoolean());
    }

    @Test
    public void androidsStillCounts() {
        receive(Intent.ACTION_PACKAGE_DATA_CLEARED);
        verify(mClearData).execute(any(), eq(PACKAGE), eq(false));
    }
}
