// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.settings.SettingsNavigationFactory;
import org.chromium.ui.modaldialog.DialogDismissalCause;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.modaldialog.ModalDialogManager.ModalDialogType;
import org.chromium.ui.modaldialog.ModalDialogProperties;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.sync.Sync;

/**
 * Sync's notices of a new recovery phrase and of a device added elsewhere (docs/ux.md "Device
 * unlock"), as dialogs over a window: once its first-run questions are answered, while it is in
 * front with regular tabs, and never while the browser is locked. One shows at a time in all of the
 * windows. Which one is due, and its words, are the shared service's (lb/browser/sync/sync_news.h).
 */
@NullMarked
final class SyncNotices {
    /** What the window that shows the notices is like now. */
    interface Window {
        /** In front, with a regular tab or home showing, and nothing over it. */
        boolean canShowNotice();
    }

    /** {@link Window#canShowNotice}, for a window that is in front or not, and so on. */
    static boolean canShowIn(
            boolean going, boolean inFront, boolean incognito, boolean sheetOpen) {
        return !going && inFront && !incognito && !sheetOpen;
    }

    // Asking for a notice, or showing one, in any window.
    private static boolean sBusy;

    private final Activity mActivity;
    private final ModalDialogManager mDialogs;
    private final Window mWindow;
    private final Runnable mLook = this::look;
    private boolean mStarted;
    private @Nullable PropertyModel mShown;

    SyncNotices(Activity activity, ModalDialogManager dialogs, Window window) {
        mActivity = activity;
        mDialogs = dialogs;
        mWindow = window;
    }

    /** From here on this window shows them. */
    void start() {
        if (mStarted) return;
        mStarted = true;
        Sync.addObserver(mLook);
        if (BrowserLock.supported()) BrowserLock.addObserver(mLook);
        look();
    }

    void stop() {
        if (!mStarted) return;
        mStarted = false;
        Sync.removeObserver(mLook);
        BrowserLock.removeObserver(mLook);
        // The window's dialogs go after this: closing the window is no answer, as Back isn't.
        if (mShown != null) {
            closed();
            putOff();
        }
    }

    /**
     * Asks whether a notice is due, after each check and as the window comes to the front; or,
     * while one shows, whether that still is.
     */
    void look() {
        if (mShown != null) {
            closeIfOutdated(mShown);
            return;
        }
        if (!canShow() || sBusy) return;
        sBusy = true;
        Sync.nextNotice(
                notice -> {
                    // Not shown now, it is still due at the next look.
                    if (notice == null || !canShow()) {
                        sBusy = false;
                        return;
                    }
                    show(notice);
                });
    }

    /** The phrase was replaced, or the device left: its notice goes too, unanswered. */
    private void closeIfOutdated(PropertyModel shown) {
        Sync.isNoticeDue(
                due -> {
                    if (due || mShown != shown) return;
                    closed();
                    mDialogs.dismissDialog(shown, DialogDismissalCause.DISMISSED_BY_NATIVE);
                    look(); // some of what it was about may still be due
                });
    }

    /**
     * Closed without an answer: it comes again the next time the browser starts. A window made
     * again (turned, or in the dark) shows it again at once.
     */
    private void putOff() {
        if (!mActivity.isChangingConfigurations()) Sync.noticePutOff();
    }

    private boolean canShow() {
        return mStarted
                && Sync.state() == Sync.ON
                && mWindow.canShowNotice()
                && !(BrowserLock.supported() && BrowserLock.locked());
    }

    private void show(Sync.Notice notice) {
        int other =
                notice.kind == Sync.NOTICE_PHRASE
                        ? R.string.lb_sync_phrase_remove
                        : notice.kind == Sync.NOTICE_DEVICE
                                ? R.string.lb_sync_notice_remove
                                : R.string.lb_sync_see_devices;
        ModalDialogProperties.Controller controller =
                new ModalDialogProperties.Controller() {
                    @Override
                    public void onClick(PropertyModel model, int buttonType) {
                        boolean mine = buttonType == ModalDialogProperties.ButtonType.POSITIVE;
                        closed();
                        mDialogs.dismissDialog(
                                model,
                                mine
                                        ? DialogDismissalCause.POSITIVE_BUTTON_CLICKED
                                        : DialogDismissalCause.NEGATIVE_BUTTON_CLICKED);
                        if (mine) {
                            Sync.noticeAnswered();
                            look(); // the devices' comes after the phrase's
                        } else {
                            act(notice);
                        }
                    }

                    @Override
                    public void onDismiss(PropertyModel model, int dismissalCause) {
                        if (mShown != model) return;
                        closed();
                        putOff();
                    }
                };
        PropertyModel.Builder model =
                new PropertyModel.Builder(ModalDialogProperties.ALL_KEYS)
                        .with(ModalDialogProperties.CONTROLLER, controller)
                        .with(ModalDialogProperties.TITLE, notice.title)
                        .with(ModalDialogProperties.MESSAGE_PARAGRAPH_1, notice.text)
                        .with(
                                ModalDialogProperties.POSITIVE_BUTTON_TEXT,
                                mActivity.getString(R.string.lb_sync_it_was_me))
                        .with(
                                ModalDialogProperties.NEGATIVE_BUTTON_TEXT,
                                mActivity.getString(other))
                        .with(
                                ModalDialogProperties.BUTTON_STYLES,
                                ModalDialogProperties.ButtonStyles.PRIMARY_FILLED_NEGATIVE_OUTLINE);
        if (notice.rows.length > 0) {
            model.with(ModalDialogProperties.CUSTOM_VIEW, rows(notice.rows))
                    .with(ModalDialogProperties.WRAP_CUSTOM_VIEW_IN_SCROLLABLE, true);
        }
        mShown = model.build();
        mDialogs.showDialog(mShown, ModalDialogType.APP);
    }

    private void closed() {
        mShown = null;
        sBusy = false;
    }

    /** The notice's other button: remove what it is about, or see the devices. */
    private void act(Sync.Notice notice) {
        if (notice.kind == Sync.NOTICE_PHRASE) {
            remove(notice);
        } else if (notice.kind == Sync.NOTICE_DEVICE) {
            // Removing a device ends the recovery phrase too, so it asks as Settings does; Cancel
            // goes back to the notice.
            sBusy = true;
            ConfirmPrompt.show(
                    mActivity,
                    mDialogs,
                    mActivity.getString(R.string.lb_sync_remove_title, notice.name),
                    mActivity.getString(R.string.lb_sync_remove_confirm),
                    mActivity.getString(R.string.lb_sync_remove),
                    () -> {
                        sBusy = false;
                        remove(notice);
                    },
                    () -> {
                        sBusy = false;
                        look();
                    });
        } else {
            Sync.noticePutOff(); // looking at them is no answer
            openDevices("");
        }
    }

    /** The devices then say what was removed, if it was still there. */
    private void remove(Sync.Notice notice) {
        Sync.noticeRemove(removed -> openDevices(removed ? notice.removed : ""));
    }

    private void openDevices(String note) {
        SettingsNavigationFactory.createSettingsNavigation()
                .startSettings(mActivity, SyncSettings.class, SyncSettings.argsForDevices(note));
    }

    /** Each device's name, and under it where and when it was added, if that is known. */
    private LinearLayout rows(String[] rows) {
        LinearLayout list = new LinearLayout(mActivity);
        list.setOrientation(LinearLayout.VERTICAL);
        int pad = Math.round(8 * mActivity.getResources().getDisplayMetrics().density);
        for (int i = 0; i + 1 < rows.length; i += 2) {
            TextView name = AllTabsView.text(mActivity, rows[i], 16);
            name.setPadding(3 * pad, pad, 3 * pad, 0);
            list.addView(name);
            if (rows[i + 1].isEmpty()) continue;
            TextView added = AllTabsView.text(mActivity, rows[i + 1], 14);
            added.setAlpha(0.7f);
            added.setPadding(3 * pad, 0, 3 * pad, 0);
            list.addView(added);
        }
        return list;
    }

    static void resetForTesting() {
        sBusy = false;
    }
}
