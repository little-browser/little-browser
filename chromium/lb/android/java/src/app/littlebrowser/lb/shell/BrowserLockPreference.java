// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.util.AttributeSet;

import org.chromium.base.ActivityState;
import org.chromium.base.ApplicationStatus;
import org.chromium.base.ContextUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.components.browser_ui.settings.ChromeBasePreference;
import org.chromium.ui.modaldialog.ModalDialogManagerHolder;

import app.littlebrowser.lb.lock.BrowserLock;

import java.util.ArrayList;
import java.util.List;

/**
 * Settings → Privacy and security → Lock Little Browser (docs/ux.md "Device unlock"), next to
 * Chromium's own incognito lock (android/patches/browser-lock-setting.patch): what it is set to and
 * what it asks for; a tap offers the choices, and any change takes the device's unlock. Faded
 * without a screen lock on the phone, and not there on an Android without the lock.
 */
@NullMarked
public final class BrowserLockPreference extends ChromeBasePreference {
    private final Runnable mChanged = this::update;
    // Back from the phone's settings, it may have a screen lock now, or none.
    private final ApplicationStatus.ActivityStateListener mActivityState =
            (activity, state) -> {
                if (state == ActivityState.RESUMED) update();
            };

    public BrowserLockPreference(Context context, @Nullable AttributeSet attrs) {
        super(context, attrs);
        setTitle(R.string.lb_lock);
        setPersistent(false);
        setVisible(BrowserLock.supported());
        if (BrowserLock.supported()) update();
    }

    @Override
    public void onAttached() {
        super.onAttached();
        if (!BrowserLock.supported()) return;
        BrowserLock.addObserver(mChanged);
        Activity activity = ContextUtils.activityFromContext(getContext());
        if (activity != null) {
            ApplicationStatus.registerStateListenerForActivity(mActivityState, activity);
        }
        update();
    }

    @Override
    public void onDetached() {
        BrowserLock.removeObserver(mChanged);
        ApplicationStatus.unregisterActivityStateListener(mActivityState);
        super.onDetached();
    }

    private void update() {
        boolean canAsk = BrowserLock.canAsk();
        setEnabled(canAsk);
        setSummary(
                canAsk
                        ? BrowserLock.label(BrowserLock.setting())
                                + "\n"
                                + getContext().getString(R.string.lb_lock_asks)
                        : getContext().getString(R.string.lb_lock_needs_screen_lock));
    }

    @Override
    protected void onClick() {
        Activity activity = ContextUtils.activityFromContext(getContext());
        if (!(activity instanceof ModalDialogManagerHolder holder)) return;
        int[] choices = BrowserLock.choices();
        List<String> labels = new ArrayList<>();
        for (int choice : choices) labels.add(BrowserLock.label(choice));
        ChoicePrompt.show(
                activity,
                holder.getModalDialogManager(),
                activity.getString(R.string.lb_lock),
                labels,
                picked -> {
                    if (choices[picked] == BrowserLock.setting()) return;
                    // Without the unlock the setting stays, and the row with it.
                    BrowserLock.set(activity, choices[picked], unlocked -> update());
                });
    }
}
