// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.content_public.browser.Visibility;
import org.chromium.content_public.browser.WebContents;

/** A Peek's page shows only while its sheet does. */
@RunWith(BaseRobolectricTestRunner.class)
public class PeekPageTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private WebContents mPage;

    @Test
    public void aSheetOutOfSightHidesItsPage() {
        doReturn(Visibility.VISIBLE).when(mPage).getVisibility();
        PeekPage.showWithSheet(mPage, /* sheetShows= */ false);
        verify(mPage).updateWebContentsVisibility(Visibility.HIDDEN);
    }

    @Test
    public void aSheetBackInSightShowsItsPage() {
        doReturn(Visibility.HIDDEN).when(mPage).getVisibility();
        PeekPage.showWithSheet(mPage, /* sheetShows= */ true);
        verify(mPage).updateWebContentsVisibility(Visibility.VISIBLE);
    }

    @Test
    public void nothingChangesForAPageAlreadySoOrGone() {
        doReturn(Visibility.VISIBLE).when(mPage).getVisibility();
        PeekPage.showWithSheet(mPage, /* sheetShows= */ true);
        doReturn(true).when(mPage).isDestroyed();
        PeekPage.showWithSheet(mPage, /* sheetShows= */ false);
        verify(mPage, never()).updateWebContentsVisibility(anyInt());
    }
}
