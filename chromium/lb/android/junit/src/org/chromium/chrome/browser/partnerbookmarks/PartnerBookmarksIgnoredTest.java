// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.partnerbookmarks;

import static org.mockito.ArgumentMatchers.any;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.verifyNoInteractions;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.util.ReflectionHelpers;

import org.chromium.base.test.BaseRobolectricTestRule;
import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.partnercustomizations.PartnerBrowserCustomizations;
import org.chromium.chrome.browser.profiles.Profile;

/**
 * No other app adds bookmarks, though any can offer some, as a phone's maker does
 * (android/patches/no-partner-customizations.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PartnerBookmarksIgnoredTest {
    private static final long NATIVE_READER = 7;

    @Rule public MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private PartnerBookmarksReader.Natives mReader;
    @Mock private PartnerBrowserCustomizations mCustomizations;
    @Mock private Profile mProfile;
    @Mock private PartnerBookmark.BookmarkIterator mOffered;

    @Before
    public void setUp() {
        doReturn(NATIVE_READER).when(mReader).init(any());
        PartnerBookmarksReaderJni.setInstanceForTesting(mReader);
        // Its customizations are read already: only the bookmarks are left to wait for.
        doReturn(true).when(mCustomizations).isInitialized();
        doAnswer(
                        call -> {
                            ((Runnable) call.getArgument(0)).run();
                            return null;
                        })
                .when(mCustomizations)
                .setOnInitializeAsyncFinished(any());
        PartnerBrowserCustomizations.setInstanceForTesting(mCustomizations);
        ReflectionHelpers.setStaticField(PartnerBookmarksShim.class, "sIsReadingAttempted", false);
    }

    @Test
    public void whatOtherAppsOfferIsNotRead() {
        PartnerBookmarksShim.kickOffReading(
                ApplicationProvider.getApplicationContext(), mProfile, mOffered);
        BaseRobolectricTestRule.runAllBackgroundAndUi();

        verifyNoInteractions(mOffered);
        // The bookmarks don't wait for them.
        verify(mReader).partnerBookmarksCreationComplete(NATIVE_READER);
    }
}
