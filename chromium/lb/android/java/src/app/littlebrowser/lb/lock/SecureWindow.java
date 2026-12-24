// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.lock;

import android.app.Activity;
import android.os.Build;
import android.view.Window;
import android.view.WindowManager;

import org.chromium.build.annotations.NullMarked;

import java.util.Map;
import java.util.WeakHashMap;

/**
 * What an activity's window keeps from screenshots and from Recents' picture. Two want a say, the
 * browser's lock and Chromium, for incognito tabs and protected pages
 * (android/patches/secure-window.patch): each says here what it wants, so neither undoes the
 * other's, nor what an activity set itself (a page with a password, say).
 */
@NullMarked
public final class SecureWindow {
    /** The browser's lock (LockCover). */
    public static final int LOCK = 1;

    /** Chromium's own: what the page shown asks for. */
    public static final int PAGE = 2;

    private static final class Wants {
        // Of LOCK and PAGE, who wants each.
        int mSecure;
        int mNoPicture;

        /** The flag is ours, not one the activity set itself. */
        boolean mAddedFlag;
    }

    private static final Map<Activity, Wants> sWants = new WeakHashMap<>();

    private SecureWindow() {}

    /** {@code owner} wants the window of {@code activity} secure (FLAG_SECURE), or no longer. */
    public static void setSecure(Activity activity, int owner, boolean secure) {
        Wants wants = wantsOf(activity);
        wants.mSecure = with(wants.mSecure, owner, secure);
        Window window = activity.getWindow();
        boolean isSecure =
                (window.getAttributes().flags & WindowManager.LayoutParams.FLAG_SECURE) != 0;
        if (wants.mSecure != 0) {
            if (isSecure) return;
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            wants.mAddedFlag = true;
        } else if (isSecure && (wants.mAddedFlag || owner == PAGE)) {
            window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
            wants.mAddedFlag = false;
        }
    }

    /** {@code owner} wants no picture of {@code activity} in Recents, or no longer (Android 13). */
    public static void setNoPicture(Activity activity, int owner, boolean noPicture) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return;
        Wants wants = wantsOf(activity);
        int before = wants.mNoPicture;
        wants.mNoPicture = with(before, owner, noPicture);
        if ((before != 0) != (wants.mNoPicture != 0)) {
            activity.setRecentsScreenshotEnabled(wants.mNoPicture == 0);
        }
    }

    private static Wants wantsOf(Activity activity) {
        return sWants.computeIfAbsent(activity, a -> new Wants());
    }

    private static int with(int owners, int owner, boolean wants) {
        return wants ? owners | owner : owners & ~owner;
    }
}
