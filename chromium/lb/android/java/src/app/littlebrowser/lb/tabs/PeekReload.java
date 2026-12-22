// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import android.content.Context;
import android.view.View;

import org.chromium.build.annotations.NullMarked;
import org.chromium.content_public.browser.WebContents;
import org.chromium.ui.base.WindowAndroid;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogManager.ModalDialogPriority;
import org.chromium.ui.modaldialog.ModalDialogManager.ModalDialogType;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modaldialog.SimpleModalDialogController;
import org.chromium.ui.modelutil.PropertyModel;

/**
 * The Peek's Reload (docs/ux.md §7), a button in the header of Chromium's link-preview sheet
 * (android/patches/peek-reload.patch). A page a form's answer made asks before the form is sent
 * again, as a tab does.
 */
@NullMarked
public final class PeekReload {
    private PeekReload() {}

    /** Shows the header's Reload, which loads the Peek's {@code page} again. */
    public static void show(View button, WebContents page) {
        button.setOnClickListener(
                v -> {
                    if (page.isDestroyed()) return;
                    page.getNavigationController().reload(/* checkForRepost= */ true);
                });
        button.setVisibility(View.VISIBLE);
    }

    /**
     * Asks whether to send {@code page}'s form again, for a reload that would, in the activity's
     * {@code window}: the page's own window is the sheet's, which shows no dialogs. The reload waits
     * for the answer, and is dropped when nobody can be asked.
     */
    public static void askToResend(WebContents page, WindowAndroid window) {
        Context context = window.getContext().get();
        ModalDialogManager dialogs = window.getModalDialogManager();
        if (context == null || dialogs == null) {
            page.getNavigationController().cancelPendingReload();
            return;
        }
        PropertyModel question =
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(
                                ModalDialogProperties.CONTROLLER,
                                new SimpleModalDialogController(
                                        dialogs, cause -> onAnswer(page, cause)))
                        .with(
                                ModalDialogProperties.TITLE,
                                context.getString(R.string.http_post_warning_title))
                        .with(
                                ModalDialogProperties.MESSAGE_PARAGRAPH_1,
                                context.getString(R.string.http_post_warning))
                        .with(
                                ModalDialogProperties.POSITIVE_BUTTON_TEXT,
                                context.getString(R.string.http_post_warning_resend))
                        .with(
                                ModalDialogProperties.NEGATIVE_BUTTON_TEXT,
                                context.getString(R.string.cancel))
                        .with(ModalDialogProperties.CANCEL_ON_TOUCH_OUTSIDE, true)
                        .build();
        // An open sheet holds back every dialog of a lower priority until it closes.
        dialogs.showDialog(question, ModalDialogType.APP, ModalDialogPriority.VERY_HIGH);
    }

    private static void onAnswer(WebContents page, @DialogDismissalCause int cause) {
        if (page.isDestroyed()) return;
        if (cause == DialogDismissalCause.POSITIVE_BUTTON_CLICKED) {
            page.getNavigationController().continuePendingReload();
        } else {
            page.getNavigationController().cancelPendingReload();
        }
    }
}
