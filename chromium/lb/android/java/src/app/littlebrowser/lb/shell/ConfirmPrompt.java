// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.Context;

import org.chromium.build.annotations.NullMarked;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogManager.ModalDialogType;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

/**
 * A question before something that can't be undone (deleting a space or a profile), in Chromium's
 * modal dialog: its title, what happens, then Cancel and the action itself, a button of its own.
 */
@NullMarked
final class ConfirmPrompt {
    private ConfirmPrompt() {}

    static PropertyModel show(
            Context context,
            ModalDialogManager dialogs,
            String title,
            String message,
            String action,
            Runnable confirmed) {
        return show(context, dialogs, title, message, action, confirmed, () -> {});
    }

    /** As above; {@code declined} runs when it closes any other way than the action. */
    static PropertyModel show(
            Context context,
            ModalDialogManager dialogs,
            String title,
            String message,
            String action,
            Runnable confirmed,
            Runnable declined) {
        return show(
                context,
                dialogs,
                title,
                message,
                action,
                context.getString(R.string.lb_cancel),
                confirmed,
                declined);
    }

    /**
     * As above, with {@code decline} for the other button's word in place of Cancel: Back, for a
     * question that returns to the one before it.
     */
    static PropertyModel show(
            Context context,
            ModalDialogManager dialogs,
            String title,
            String message,
            String action,
            String decline,
            Runnable confirmed,
            Runnable declined) {
        ModalDialogProperties.Controller controller =
                new ModalDialogProperties.Controller() {
                    private boolean mConfirmed;

                    @Override
                    public void onClick(PropertyModel m, int buttonType) {
                        boolean yes = buttonType == ModalDialogProperties.ButtonType.POSITIVE;
                        mConfirmed = yes;
                        dialogs.dismissDialog(
                                m,
                                yes
                                        ? DialogDismissalCause.POSITIVE_BUTTON_CLICKED
                                        : DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
                        if (yes) confirmed.run();
                    }

                    @Override
                    public void onDismiss(PropertyModel m, int dismissalCause) {
                        if (!mConfirmed) declined.run();
                    }
                };
        PropertyModel model =
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(ModalDialogProperties.CONTROLLER, controller)
                        .with(ModalDialogProperties.TITLE, title)
                        .with(ModalDialogProperties.MESSAGE_PARAGRAPH_1, message)
                        .with(ModalDialogProperties.POSITIVE_BUTTON_TEXT, action)
                        .with(ModalDialogProperties.NEGATIVE_BUTTON_TEXT, decline)
                        .with(
                                ModalDialogProperties.BUTTON_STYLES,
                                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE)
                        .build();
        dialogs.showDialog(model, ModalDialogType.APP);
        return model;
    }
}
