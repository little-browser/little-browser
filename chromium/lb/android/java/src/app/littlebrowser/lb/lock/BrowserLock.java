// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.lock;

import android.app.Activity;
import android.os.Build;

import org.jni_zero.CalledByNative;
import org.jni_zero.JNINamespace;
import org.jni_zero.JniType;
import org.jni_zero.NativeMethods;

import org.chromium.base.Callback;
import org.chromium.base.ObserverList;
import org.chromium.build.annotations.NullMarked;

/**
 * The browser's lock (docs/ux.md "Device unlock") from Java: the shared BrowserLock and DeviceUnlock
 * (lb/browser/unlock/), browser-wide as on the desktop. lb-core decides when it is locked, and the
 * proof of an unlock stays native: Java asks for things to be done, and hears whether they were.
 * UI thread only, and only once the native side runs, but for {@link #supported}.
 */
@NullMarked
@JNINamespace("lb")
public final class BrowserLock {
    /** The setting that never locks, lb::BrowserLock::kNever. */
    public static final int NEVER = 0;

    private static final ObserverList<Runnable> sObservers = new ObserverList<>();
    private static final ObserverList<Runnable> sUnlockObservers = new ObserverList<>();
    private static boolean sObserving;
    private static boolean sWasLocked;
    private static boolean sUnlockedThisVisit;

    private BrowserLock() {}

    /**
     * Whether this Android has the lock: from 11, as Chromium's own incognito lock, for a fault in
     * Android 10's prompt.
     */
    public static boolean supported() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.R;
    }

    /** Whether the device has a screen lock to unlock with. */
    public static boolean canAsk() {
        return BrowserLockJni.get().canAsk();
    }

    /** Whether the unlock's question is up over {@code activity}, for whatever reason. */
    public static boolean askingOver(Activity activity) {
        return BrowserLockJni.get().askingOver(activity);
    }

    /** Ends the question that is up, if any, as when the user closes it. */
    public static void cancelQuestion() {
        BrowserLockJni.get().cancelQuestion();
    }

    public static int setting() {
        return BrowserLockJni.get().setting();
    }

    /** The settings a phone or tablet offers, in order; {@link #label} names one. */
    public static int[] choices() {
        return BrowserLockJni.get().choices();
    }

    /** The lock the first-run question offers. */
    public static int offered() {
        return BrowserLockJni.get().offered();
    }

    public static String label(int setting) {
        return BrowserLockJni.get().label(setting);
    }

    /**
     * Asks for the device's unlock over {@code activity}, then changes the setting; {@code done}
     * gets whether it did.
     */
    public static void set(Activity activity, int setting, Callback<Boolean> done) {
        BrowserLockJni.get().set(activity, setting, done);
    }

    /** Whether to ask the first-run question now (docs/ux.md §12): once per browser. */
    public static boolean shouldAsk() {
        return BrowserLockJni.get().shouldAsk();
    }

    public static void markAsked() {
        BrowserLockJni.get().markAsked();
    }

    public static boolean locked() {
        return BrowserLockJni.get().locked();
    }

    /**
     * Asks for the unlock over {@code activity}, which opens the browser; {@code ended} gets
     * whether it did once the question is gone.
     */
    public static void unlock(Activity activity, Callback<Boolean> ended) {
        BrowserLockJni.get().unlock(activity, ended);
    }

    /** Looks at the time again: {@link #locked} is as of the last look. */
    public static void lookAgain() {
        BrowserLockJni.get().lookAgain();
    }

    /** Nothing of the app is on screen since {@code since} (SystemClock.elapsedRealtime). */
    public static void wentAway(long since) {
        sUnlockedThisVisit = false;
        BrowserLockJni.get().wentAway(since);
    }

    /**
     * In how many milliseconds the time away is up; negative while the app is there, and when that
     * locks nothing.
     */
    public static long dueIn() {
        return BrowserLockJni.get().dueIn();
    }

    /** Something of it is on screen again: it locks if that took long enough. */
    public static void cameBack() {
        BrowserLockJni.get().cameBack();
    }

    /** Calls {@code changed} when it locks, is unlocked, or the setting changes. */
    public static void addObserver(Runnable changed) {
        observe();
        sObservers.addObserver(changed);
    }

    /**
     * Calls {@code unlocked} each time the user unlocks it: Chromium's own lock of incognito tabs
     * then opens with it (android/patches/browser-lock-incognito.patch). Never on an Android
     * without the lock.
     */
    public static void addUnlockObserver(Runnable unlocked) {
        if (!supported()) return;
        observe();
        sUnlockObservers.addObserver(unlocked);
    }

    public static void removeUnlockObserver(Runnable unlocked) {
        sUnlockObservers.removeObserver(unlocked);
    }

    /**
     * Whether the user unlocked it since the app was last off the screen: incognito tabs restored
     * after that ask for no second unlock.
     */
    public static boolean unlockedThisVisit() {
        return sUnlockedThisVisit;
    }

    private static void observe() {
        if (sObserving) return;
        sObserving = true;
        sWasLocked = locked();
        BrowserLockJni.get().observe();
    }

    public static void removeObserver(Runnable changed) {
        sObservers.removeObserver(changed);
    }

    @CalledByNative
    static void onChanged() {
        boolean unlocked = sWasLocked && !locked();
        sWasLocked = locked();
        // First: what is under the cover opens before the cover goes.
        if (unlocked) {
            sUnlockedThisVisit = true;
            for (Runnable observer : sUnlockObservers) observer.run();
        }
        for (Runnable changed : sObservers) changed.run();
    }

    /** What the native side does when the lock or its setting changes. */
    public static void notifyForTesting() {
        onChanged();
    }

    public static void resetObserversForTesting() {
        sObservers.clear();
        sUnlockObservers.clear();
        sObserving = false;
        sWasLocked = false;
        sUnlockedThisVisit = false;
    }

    @NativeMethods
    public interface Natives {
        void observe();

        boolean canAsk();

        boolean askingOver(Activity activity);

        void cancelQuestion();

        int setting();

        int[] choices();

        int offered();

        @JniType("std::u16string")
        String label(int setting);

        void set(Activity activity, int setting, Callback<Boolean> done);

        boolean shouldAsk();

        void markAsked();

        boolean locked();

        void unlock(Activity activity, Callback<Boolean> ended);

        void lookAgain();

        void wentAway(long since);

        long dueIn();

        void cameBack();
    }

    public static void setNativesForTesting(Natives natives) {
        BrowserLockJni.setInstanceForTesting(natives);
    }
}
