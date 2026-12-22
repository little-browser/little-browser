// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.eq;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;
import static org.mockito.Mockito.verifyNoInteractions;

import android.app.Activity;
import android.view.LayoutInflater;
import android.view.View;
import android.view.View.MeasureSpec;
import android.view.ViewGroup;

import org.junit.Before;
import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.ArgumentCaptor;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.R;
import org.chromium.content_public.browser.NavigationController;
import org.chromium.content_public.browser.WebContents;
import org.chromium.ui.base.TestActivity;
import org.chromium.ui.base.WindowAndroid;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogManager.ModalDialogPriority;
import org.chromium.ui.modaldialog.ModalDialogManager.ModalDialogType;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import java.lang.ref.WeakReference;

/**
 * The Peek's Reload (android/patches/peek-reload.patch): its button in the sheet's real header, and
 * the question before a form is sent again.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class PeekReloadTest {
    @Rule public final MockitoRule mMockitoRule = MockitoJUnit.rule();

    @Mock private WebContents mPage;
    @Mock private NavigationController mNavigation;
    @Mock private WindowAndroid mWindow;
    @Mock private WindowAndroid mSheetWindow;
    @Mock private ModalDialogManager mDialogs;
    @Mock private ModalDialogManager.Presenter mPresenter;

    private Activity mActivity;
    private ViewGroup mHeader;
    private View mReload;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(TestActivity.class).get();
        mActivity.setTheme(R.style.Theme_Chromium_Activity);
        mHeader =
                (ViewGroup)
                        LayoutInflater.from(mActivity)
                                .inflate(R.layout.sheet_tab_toolbar, null, false);
        mReload = mHeader.findViewById(R.id.lb_peek_reload);
        doReturn(mNavigation).when(mPage).getNavigationController();
        // The page is in the sheet's own window, which has no dialogs (ThinWebViewImpl).
        doReturn(mSheetWindow).when(mPage).getTopLevelNativeWindow();
        doReturn(new WeakReference<>(mActivity)).when(mSheetWindow).getContext();
        doReturn(new WeakReference<>(mActivity)).when(mWindow).getContext();
        doReturn(mDialogs).when(mWindow).getModalDialogManager();
    }

    private void layOut() {
        mHeader.measure(
                MeasureSpec.makeMeasureSpec(1000, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
        mHeader.layout(0, 0, mHeader.getMeasuredWidth(), mHeader.getMeasuredHeight());
    }

    private PropertyModel question() {
        PeekReload.askToResend(mPage, mWindow);
        ArgumentCaptor<PropertyModel> model = ArgumentCaptor.forClass(PropertyModel.class);
        verify(mDialogs)
                .showDialog(
                        model.capture(),
                        eq(ModalDialogType.APP),
                        eq(ModalDialogPriority.VERY_HIGH));
        return model.getValue();
    }

    private void answer(int cause) {
        PropertyModel model = question();
        model.get(ModalDialogProperties.CONTROLLER).onDismiss(model, cause);
    }

    @Test
    public void theOtherSheetsHeaderHasNoReload() {
        assertEquals(View.GONE, mReload.getVisibility());
    }

    @Test
    public void reloadStandsBetweenTheSiteAndOpenInNewTab() {
        View open = mHeader.findViewById(R.id.open_in_new_tab);
        View close = mHeader.findViewById(R.id.close);
        View site = mHeader.findViewById(R.id.page_info);
        PeekReload.show(mReload, mPage);
        // Low in the window the sheet hides open in new tab, and Reload stands beside Close.
        layOut();
        assertTrue(mReload.getWidth() > 0);
        assertEquals(close.getLeft(), mReload.getRight());
        assertTrue(site.getRight() <= mReload.getLeft());
        open.setVisibility(View.VISIBLE);
        layOut();
        assertEquals(close.getLeft(), open.getRight());
        assertEquals(open.getLeft(), mReload.getRight());
        assertTrue(site.getRight() <= mReload.getLeft());
    }

    @Test
    public void theButtonReloadsThePageAskingBeforeAFormIsSentAgain() {
        PeekReload.show(mReload, mPage);
        assertEquals(View.VISIBLE, mReload.getVisibility());
        mReload.performClick();
        verify(mNavigation).reload(/* checkForRepost= */ true);
    }

    @Test
    public void aPageThatIsGoneIsNotReloaded() {
        PeekReload.show(mReload, mPage);
        doReturn(true).when(mPage).isDestroyed();
        mReload.performClick();
        verifyNoInteractions(mNavigation);
    }

    @Test
    public void theQuestionHasTheTabsWords() {
        PropertyModel model = question();
        assertEquals(
                mActivity.getString(R.string.http_post_warning_title),
                model.get(ModalDialogProperties.TITLE));
        assertEquals(
                mActivity.getString(R.string.http_post_warning),
                model.get(ModalDialogProperties.MESSAGE_PARAGRAPH_1));
        assertEquals(
                mActivity.getString(R.string.http_post_warning_resend),
                model.get(ModalDialogProperties.POSITIVE_BUTTON_TEXT));
        verifyNoInteractions(mNavigation);
    }

    @Test
    public void theQuestionShowsOverTheOpenSheet() {
        ModalDialogManager dialogs = new ModalDialogManager(mPresenter, ModalDialogType.APP);
        doReturn(dialogs).when(mWindow).getModalDialogManager();
        // What an open sheet does to dialogs (ExpandedSheetHelperImpl).
        dialogs.suspendType(ModalDialogType.APP);
        dialogs.suspendType(ModalDialogType.TAB);
        PeekReload.askToResend(mPage, mWindow);
        assertTrue(dialogs.isShowing());
    }

    @Test
    public void resendReloads() {
        answer(DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        verify(mNavigation).continuePendingReload();
        verify(mNavigation, never()).cancelPendingReload();
    }

    @Test
    public void anyOtherAnswerDropsTheReload() {
        answer(DialogDismissalCause.NAVIGATE_BACK_OR_TOUCH_OUTSIDE);
        verify(mNavigation).cancelPendingReload();
        verify(mNavigation, never()).continuePendingReload();
    }

    @Test
    public void anAnswerForAPageThatIsGoneDoesNothing() {
        PropertyModel model = question();
        doReturn(true).when(mPage).isDestroyed();
        model.get(ModalDialogProperties.CONTROLLER)
                .onDismiss(model, DialogDismissalCause.POSITIVE_BUTTON_CLICKED);
        verifyNoInteractions(mNavigation);
    }

    @Test
    public void theReloadIsDroppedWhenNobodyCanBeAsked() {
        doReturn(null).when(mWindow).getModalDialogManager();
        PeekReload.askToResend(mPage, mWindow);
        verifyNoInteractions(mDialogs);
        verify(mNavigation).cancelPendingReload();
    }
}
