// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.components.thinwebview.internal;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.any;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyInt;
import static org.mockito.Mockito.doAnswer;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.inOrder;
import static org.mockito.Mockito.mock;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import android.app.Activity;

import app.littlebrowser.lb.tabs.PeekReload;

import org.jni_zero.JniUniquePtr;
import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.InOrder;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;
import org.robolectric.android.controller.ActivityController;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.R;
import org.chromium.chrome.browser.ephemeraltab.EphemeralTabSheetContent;
import org.chromium.components.embedder_support.contextmenu.ContextMenuPopulatorFactory;
import org.chromium.components.embedder_support.delegate.WebContentsDelegateAndroid;
import org.chromium.components.embedder_support.view.ContentView;
import org.chromium.components.thinwebview.ThinWebViewConstraints;
import org.chromium.content_public.browser.NavigationController;
import org.chromium.content_public.browser.WebContents;
import org.chromium.ui.base.IntentRequestTracker;
import org.chromium.ui.base.TestActivity;
import org.chromium.ui.base.WindowAndroid;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;

/**
 * The dialogs of a page in a Peek (android/patches/peek-dialogs.patch): a link's Peek shows them in
 * a queue of its own, and the other sheets with a page show none.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PeekDialogsTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private ThinWebViewImpl.Natives mView;
    @Mock private CompositorViewImpl.Natives mCompositor;
    @Mock private ContextMenuPopulatorFactory mLinkMenu;
    @Mock private WebContents mPage;
    @Mock private NavigationController mNavigation;
    @Mock private WebContentsDelegateAndroid mDelegate;

    private Activity mActivity;

    @Before
    public void setUp() {
        ActivityController<TestActivity> activity = Robolectric.buildActivity(TestActivity.class);
        activity.get().setTheme(R.style.Theme_Chromium_Activity);
        mActivity = activity.setup().get();
        ThinWebViewImplJni.setInstanceForTesting(mView);
        CompositorViewImplJni.setInstanceForTesting(mCompositor);
        doAnswer(call -> JniUniquePtr.createForTesting(1)).when(mView).init(any(), any(), any());
        doAnswer(call -> JniUniquePtr.createForTesting(2))
                .when(mCompositor)
                .init(any(), any(), anyInt());
        // The page's own helpers (its selection, ...).
        doAnswer(call -> mock((Class<?>) call.getArgument(0)))
                .when(mPage)
                .getOrSetUserData(any(), any());
        doReturn(mNavigation).when(mPage).getNavigationController();
    }

    private EphemeralTabSheetContent openSheet(ContextMenuPopulatorFactory linkMenu) {
        return new EphemeralTabSheetContent(
                mActivity,
                () -> {},
                () -> {},
                () -> {},
                1000,
                IntentRequestTracker.createFromActivity(mActivity),
                header -> {},
                linkMenu);
    }

    private WindowAndroid sheetWindow() {
        ArgumentCaptor<WindowAndroid> window = ArgumentCaptor.forClass(WindowAndroid.class);
        verify(mView).init(any(), any(), window.capture());
        doReturn(window.getValue()).when(mPage).getTopLevelNativeWindow();
        return window.getValue();
    }

    private void showPage(EphemeralTabSheetContent sheet) {
        sheet.attachWebContents(mPage, ContentView.createContentView(mActivity, mPage), mDelegate);
    }

    @Test
    public void aLinksPeekShowsItsPagesDialogs() {
        EphemeralTabSheetContent sheet = openSheet(mLinkMenu);
        assertNotNull(sheetWindow().getModalDialogManager());
        showPage(sheet);
        // Asked first: the page gets its delegate, which shows them, as it is set.
        InOrder order = inOrder(mView);
        order.verify(mView).showPageDialogs(any());
        order.verify(mView)
                .setWebContents(any(), any(), any(), anyBoolean(), anyBoolean(), anyBoolean());
    }

    @Test
    public void theOtherSheetsShowNone() {
        EphemeralTabSheetContent sheet = openSheet(null);
        assertNull(sheetWindow().getModalDialogManager());
        showPage(sheet);
        verify(mView, never()).showPageDialogs(any());
    }

    @Test
    public void theQuestionToSendAFormAgainShowsInThePeek() {
        openSheet(mLinkMenu);
        ModalDialogManager dialogs = sheetWindow().getModalDialogManager();
        PeekReload.askToResend(mPage);
        assertTrue(dialogs.isShowing());
        verify(mNavigation, never()).cancelPendingReload();
    }

    @Test
    public void aSecondQuickTapOnReloadAsksOnce() {
        openSheet(mLinkMenu);
        ModalDialogManager dialogs = sheetWindow().getModalDialogManager();
        PeekReload.askToResend(mPage);
        PeekReload.askToResend(mPage);
        dialogs.dismissDialog(
                dialogs.getCurrentDialogForTest(), DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        assertFalse(dialogs.isShowing());
        verify(mNavigation).continuePendingReload();
        verify(mNavigation, never()).cancelPendingReload();
    }

    @Test
    public void closingThePeekClosesItsDialogs() {
        EphemeralTabSheetContent sheet = openSheet(mLinkMenu);
        WindowAndroid window = sheetWindow();
        ModalDialogManager dialogs = window.getModalDialogManager();
        PeekReload.askToResend(mPage);
        sheet.destroy();
        assertFalse(dialogs.isShowing());
        assertNull(window.getModalDialogManager());
        verify(mNavigation).cancelPendingReload();
    }

    @Test
    public void aCopyOfTheViewsOptionsKeepsTheChoice() {
        ThinWebViewConstraints options = new ThinWebViewConstraints();
        assertFalse(options.clone().showsPageDialogs);
        options.showsPageDialogs = true;
        assertEquals(true, options.clone().showsPageDialogs);
    }
}
