// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.app.Application;
import android.app.KeyguardManager;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.View;
import android.view.inspector.WindowInspector;

import androidx.fragment.app.FragmentActivity;

import org.chromium.base.ContextUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.content_public.browser.BrowserStartupController;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.SecureWindow;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * The browser's lock over the app (docs/ux.md "Device unlock", docs/design.md §7.14): from one
 * listener for all the app's activities, while it is locked, a cover over each ({@link
 * LockCoverView}), the app's other windows hidden, what was opened from outside held back; the
 * system's prompt once as the app comes to the front; and no picture of the app in Recents while
 * the lock is on. It also tells the shared lock when nothing of the app is on screen.
 *
 * <p>An activity can show before the browser's native side runs, which has the setting: until then
 * the setting as last seen, kept in the app's own preferences, says whether to cover it, since the
 * browser is always locked when it starts.
 */
@NullMarked
public final class LockCover implements Application.ActivityLifecycleCallbacks {
    /** The setting as last seen, for before the native side runs. */
    static final String SETTING_PREF = "lb.browser_lock";

    /**
     * How often to look, while the lock screen shows, for windows that opened over it: Android
     * tells of none.
     */
    static final long LOOK_MS = 100;

    /** How long an activity may take to be made again. */
    static final long BACK_WITHIN_MS = 5000;

    /** Unlock pressed twice within this is one press; later, the prompt that was up is gone. */
    static final long ONE_PRESS_MS = 1000;

    private static @Nullable LockCover sInstance;

    private final Runnable mStartBrowser;
    private final Handler mHandler = new Handler(Looper.getMainLooper());
    private final Runnable mGone = this::gone;
    private final Runnable mAskOnce = this::askOnce;
    private final Runnable mLook = this::look;
    private final Runnable mTimeUp = this::timeUp;

    /** Every activity that exists, with its cover while it has one. */
    private final Map<Activity, @Nullable LockCoverView> mActivities = new LinkedHashMap<>();

    private final Set<Activity> mStarted = new HashSet<>();
    private final List<WeakReference<View>> mHiddenWindows = new ArrayList<>();
    private final List<Waiting> mWaiting = new ArrayList<>();

    /** What waited in an activity that is being made again, for the new one. */
    private final List<Carried> mCarried = new ArrayList<>();

    /** Activities made again that are to wait with their start as the ones before them did. */
    private final Set<Activity> mHeldAgain = new HashSet<>();

    /** Run as the app leaves the screen and comes back ({@link #addObserver}). */
    private final List<Runnable> mObservers = new ArrayList<>();

    private @Nullable Activity mResumed;
    private boolean mNativeReady;
    private boolean mStartingBrowser;
    private boolean mWasLocked;

    /** The prompt opened by itself since the app came to the front, or since it locked. */
    private boolean mAsked;

    /** When Unlock was last pressed (elapsedRealtime). */
    private long mPressed = -ONE_PRESS_MS;

    /** Nothing is on screen since then (elapsedRealtime), and the lock hasn't been told yet. */
    private long mOffScreenSince = -1;

    /**
     * An activity with one page, which another app opened (Chromium's Custom Tab). Made again, it
     * opens its intent's link by itself if it hadn't.
     */
    public interface LittleWindow {
        /** Whether it is a small card over other apps, which names its page. */
        boolean isMinimized();
    }

    /** What opens once the browser is unlocked; one for an activity goes with it. */
    private static final class Waiting {
        final @Nullable Activity activity;
        final @Nullable Intent intent;

        /** It is the activity's own start ({@link #delaysStart}). */
        final boolean isStart;

        final Runnable task;

        Waiting(
                @Nullable Activity activity,
                @Nullable Intent intent,
                boolean isStart,
                Runnable task) {
            this.activity = activity;
            this.intent = intent;
            this.isStart = isStart;
            this.task = task;
        }
    }

    /** An intent that waited in an activity of {@code kind} in task {@code taskId}. */
    private static final class Carried {
        final Class<?> kind;
        final int taskId;
        final Intent intent;
        final boolean isStart;

        Carried(Activity activity, Intent intent, boolean isStart) {
            this.kind = activity.getClass();
            this.taskId = activity.getTaskId();
            this.intent = intent;
            this.isStart = isStart;
        }
    }

    /**
     * Covers {@code application}'s activities from now on: called once, before there are any.
     * {@code startBrowser} starts the browser's native side, for a locked activity that waits for
     * the unlock with its own start.
     */
    public static void install(Application application, Runnable startBrowser) {
        if (!BrowserLock.supported() || sInstance != null) return;
        sInstance = new LockCover(startBrowser);
        application.registerActivityLifecycleCallbacks(sInstance);
        BrowserStartupController.getInstance()
                .addStartupCompletedObserver(
                        new BrowserStartupController.StartupCallback() {
                            @Override
                            public void onSuccess(
                                    BrowserStartupController.@Nullable StartupMetrics metrics) {
                                if (sInstance != null) sInstance.onNativeReady();
                            }

                            @Override
                            public void onFailure() {}
                        });
    }

    /**
     * Runs {@code open}, which opens what {@code intent} brings the activity of {@code context} (a
     * link, a file, a shared page): at once, or, while the browser is locked, once it is unlocked.
     * What waits goes with the app, or with its activity unless that is made again.
     */
    public static void openWhenUnlocked(
            Context context, @Nullable Intent intent, Runnable open) {
        if (sInstance == null || !opensSomething(intent) || !sInstance.isLockedNow()) {
            open.run();
            return;
        }
        sInstance.mWaiting.add(
                new Waiting(ContextUtils.activityFromContext(context), intent, false, open));
    }

    /** Runs {@code task}, which shows something over {@code activity}, once it isn't locked. */
    static void waitForUnlock(Activity activity, Runnable task) {
        if (sInstance == null || !sInstance.isLockedNow()) {
            task.run();
        } else {
            sInstance.mWaiting.add(new Waiting(activity, null, false, task));
        }
    }

    /**
     * Whether {@code activity}, new for its intent's link, file or page, has to wait with its start
     * for the unlock; {@code start} then runs. One made again from {@code state} opened that long
     * ago, unless the one before it was waiting still.
     */
    public static boolean delaysStart(
            Activity activity, @Nullable Bundle state, Runnable start) {
        if (sInstance == null) return false;
        Intent intent = activity.getIntent();
        boolean isNew = sInstance.mHeldAgain.remove(activity) || state == null;
        if (!isNew || !opensSomething(intent) || !sInstance.isLockedNow()) return false;
        sInstance.mWaiting.add(new Waiting(activity, intent, true, start));
        return true;
    }

    /** Whether {@code activity} waits with its start: nothing is to be loaded for it before. */
    public static boolean holdsStart(Activity activity) {
        if (sInstance == null) return false;
        for (Waiting one : sInstance.mWaiting) {
            if (one.isStart && one.activity == activity) return true;
        }
        return false;
    }

    /**
     * Runs {@code task}, what a tap on one of the app's notifications does: at once, or, while the
     * browser is locked, once it is unlocked, which its window then asks for.
     */
    public static void runWhenUnlocked(Runnable task) {
        if (sInstance == null || !sInstance.isLockedNow()) {
            task.run();
            return;
        }
        sInstance.mWaiting.add(new Waiting(null, null, false, task));
        openBrowser(ContextUtils.getApplicationContext());
    }

    /** Whether {@code intent} brings something from outside, and isn't only the app being opened. */
    static boolean opensSomething(@Nullable Intent intent) {
        if (intent == null) return false;
        if (intent.getData() != null) return true;
        String action = intent.getAction();
        if (Intent.ACTION_MAIN.equals(action)) {
            return !intent.hasCategory(Intent.CATEGORY_LAUNCHER) && intent.getExtras() != null;
        }
        return action != null || intent.getExtras() != null;
    }

    /** Whether the browser is locked now; never on an Android without the lock. */
    public static boolean locked() {
        return sInstance != null && sInstance.isLockedNow();
    }

    /**
     * Calls {@code changed} when {@link #locked}, {@link #isOn} or {@link #hidesWhatPlays} may say
     * something else, once the native side runs; never on an Android without the lock.
     */
    public static void addObserver(Runnable changed) {
        if (sInstance == null) return;
        BrowserLock.addObserver(changed);
        sInstance.mObservers.add(changed);
    }

    public static void removeObserver(Runnable changed) {
        if (sInstance == null) return;
        BrowserLock.removeObserver(changed);
        sInstance.mObservers.remove(changed);
    }

    /**
     * Whether media controls don't say what plays, or is {@code paused}: while the browser is
     * locked. Paused, also for as long as nothing of the app is on screen and the lock is on:
     * Android freezes an app in the background that plays nothing, and what the controls say would
     * stay past the time to lock.
     */
    public static boolean hidesWhatPlays(boolean paused) {
        return locked() || (paused && isOn() && sInstance != null && sInstance.mStarted.isEmpty());
    }

    /**
     * Whether the lock is on, locked now or not: then nothing outside the app (Recents, a widget)
     * tells what is in it.
     */
    public static boolean isOn() {
        return sInstance != null && sInstance.setting() != BrowserLock.NEVER;
    }

    LockCover(Runnable startBrowser) {
        mStartBrowser = startBrowser;
        mWasLocked = isLocked();
    }

    /** The native side runs: from here on the shared lock says everything. */
    void onNativeReady() {
        if (mNativeReady) return;
        mNativeReady = true;
        BrowserLock.addObserver(this::update);
        // Off the screen since before: the lock starts locked, so it needn't be told.
        update();
    }

    private int setting() {
        return mNativeReady
                ? BrowserLock.setting()
                : ContextUtils.getAppSharedPreferences()
                        .getInt(SETTING_PREF, BrowserLock.NEVER);
    }

    private boolean isLocked() {
        if (mNativeReady) return BrowserLock.locked();
        if (setting() == BrowserLock.NEVER) return false;
        KeyguardManager keyguard =
                (KeyguardManager)
                        ContextUtils.getApplicationContext()
                                .getSystemService(Context.KEYGUARD_SERVICE);
        return keyguard != null && keyguard.isDeviceSecure();
    }

    /**
     * As {@link #isLocked}, looking at the time first: what comes from outside can come before the
     * activity it brings to the front has started, which is when the lock is told of the return.
     */
    private boolean isLockedNow() {
        if (mNativeReady) BrowserLock.lookAgain();
        return isLocked();
    }

    /** The lock, its setting or the activities changed: covers or uncovers everything. */
    private void update() {
        if (mNativeReady) {
            ContextUtils.getAppSharedPreferences()
                    .edit()
                    .putInt(SETTING_PREF, setting())
                    .apply();
        }
        boolean locked = isLocked();
        if (locked && !mWasLocked) mAsked = false;
        mWasLocked = locked;
        for (Activity activity : new ArrayList<>(mActivities.keySet())) {
            cover(activity, locked);
            keepFromView(activity);
        }
        mHandler.removeCallbacks(mLook);
        mHandler.removeCallbacks(mAskOnce);
        if (locked) {
            hideOtherWindows();
            if (!mStarted.isEmpty()) mHandler.postDelayed(mLook, LOOK_MS);
            // Not from within the activity's resuming: a prompt that ended while it was off the
            // screen only says so then, and its answer mustn't reach the new one.
            mHandler.post(mAskOnce);
            return;
        }
        showOtherWindows();
        mCarried.clear();
        List<Waiting> waiting = new ArrayList<>(mWaiting);
        mWaiting.clear();
        for (Waiting one : waiting) {
            Activity activity = one.activity;
            if (activity == null || (!activity.isFinishing() && !activity.isDestroyed())) {
                one.task.run();
            }
        }
    }

    /** While the lock screen shows: windows that opened since are hidden too. */
    private void look() {
        if (!isLocked() || mStarted.isEmpty()) return;
        for (Activity activity : new ArrayList<>(mActivities.keySet())) cover(activity, true);
        hideOtherWindows();
        mHandler.postDelayed(mLook, LOOK_MS);
    }

    private void cover(Activity activity, boolean locked) {
        LockCoverView cover = mActivities.get(activity);
        if (locked && cover == null && canBeCovered(activity)) {
            mActivities.put(
                    activity,
                    LockCoverView.show(activity, this::ask, () -> mHandler.post(this::update)));
            keepFromView(activity);
        } else if (locked && cover != null) {
            cover.keepOnTop();
        } else if (!locked && cover != null) {
            mActivities.put(activity, null);
            cover.hide();
        }
    }

    /**
     * A video popped out plays on, but a little window made small is no video; an activity that is
     * already going shows nothing.
     */
    private static boolean canBeCovered(Activity activity) {
        boolean minimized = activity instanceof LittleWindow window && window.isMinimized();
        return !activity.isFinishing()
                && (minimized || !activity.isInPictureInPictureMode())
                && !activity.getClass().getName().endsWith(".PictureInPictureActivity");
    }

    /**
     * While the lock is on, Recents has no picture of the app, before it locks too. Android 11 and
     * 12 leave out only the picture of a secure window, which can't be captured either: there the
     * window is secure for as long as the lock is on, since one made secure as it goes can still
     * be in the picture. While locked, every window is, on any Android.
     */
    private void keepFromView(Activity activity) {
        boolean on = setting() != BrowserLock.NEVER;
        SecureWindow.setNoPicture(activity, SecureWindow.LOCK, on);
        SecureWindow.setSecure(
                activity,
                SecureWindow.LOCK,
                (on && Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU)
                        || (isLocked() && canBeCovered(activity)));
    }

    /** Dialogs, menus and popups are windows of their own, over their activity's cover. */
    private void hideOtherWindows() {
        Set<View> activities = new HashSet<>();
        for (Activity activity : mActivities.keySet()) {
            activities.add(activity.getWindow().getDecorView());
        }
        for (View window : WindowInspector.getGlobalWindowViews()) {
            if (window.getVisibility() == View.VISIBLE && !activities.contains(window)) {
                window.setVisibility(View.INVISIBLE);
                mHiddenWindows.add(new WeakReference<>(window));
            }
        }
    }

    private void showOtherWindows() {
        for (WeakReference<View> hidden : mHiddenWindows) {
            View window = hidden.get();
            // One the app itself hid since stays as it is.
            if (window != null && window.getVisibility() == View.INVISIBLE) {
                window.setVisibility(View.VISIBLE);
            }
        }
        mHiddenWindows.clear();
    }

    /** The system's prompt opens by itself once as the locked app comes to the front. */
    private void askOnce() {
        if (mAsked
                || !isLocked()
                || !(mResumed instanceof FragmentActivity)
                || !canBeCovered(mResumed)) {
            return;
        }
        if (!mNativeReady) {
            startBrowser();
            return;
        }
        unlock(mResumed);
    }

    /** Unlock was pressed on {@code activity}'s cover. */
    private void ask(Activity activity) {
        if (!(activity instanceof FragmentActivity)) {
            // Android's prompt can't be over this one: over the browser's own window, then.
            openBrowser(activity);
            return;
        }
        if (!mNativeReady) {
            startBrowser(); // which asks
            return;
        }
        long now = SystemClock.elapsedRealtime();
        if (now - mPressed < ONE_PRESS_MS && BrowserLock.askingOver(activity)) return;
        mPressed = now;
        // Whatever question was up before isn't on the screen any more: this ends it.
        unlock(activity);
    }

    private void unlock(Activity activity) {
        mAsked = true;
        // A dialog that opened under the prompt is over the cover once the prompt is closed.
        BrowserLock.unlock(
                activity,
                unlocked -> {
                    if (!unlocked) update();
                });
    }

    /**
     * {@code activity} goes with the question that was asked over it, whose answer would never
     * come: it ends, and the lock's own is asked again over the activity in front.
     */
    private void endQuestionOver(Activity activity) {
        if (!mNativeReady || !BrowserLock.askingOver(activity)) return;
        mAsked = false;
        BrowserLock.cancelQuestion();
    }

    private static void openBrowser(Context context) {
        Intent browser =
                context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
        if (browser != null) context.startActivity(browser);
    }

    private void startBrowser() {
        if (mStartingBrowser) return;
        mStartingBrowser = true;
        mStartBrowser.run();
    }

    @Override
    public void onActivityCreated(Activity activity, @Nullable Bundle state) {
        mActivities.put(activity, null);
        for (Carried one : new ArrayList<>(mCarried)) {
            if (one.kind != activity.getClass() || one.taskId != activity.getTaskId()) continue;
            mCarried.remove(one);
            if (one.isStart && activity instanceof LittleWindow) {
                mHeldAgain.add(activity);
                continue;
            }
            mWaiting.add(
                    new Waiting(
                            activity,
                            one.intent,
                            false,
                            () -> sendAgain(activity, one.intent)));
        }
    }

    /** Gives {@code activity}, made again since, the {@code intent} the one before it got. */
    private static void sendAgain(Activity activity, Intent intent) {
        int access =
                intent.getFlags()
                        & (Intent.FLAG_GRANT_READ_URI_PERMISSION
                                | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        activity.startActivity(
                new Intent(intent)
                        .setClass(activity, activity.getClass())
                        .setFlags(access | Intent.FLAG_ACTIVITY_SINGLE_TOP));
    }

    // Not as it is created: its window takes its features only while it is still empty.
    @Override
    public void onActivityPostCreated(Activity activity, @Nullable Bundle state) {
        cover(activity, isLockedNow());
        keepFromView(activity);
    }

    @Override
    public void onActivityStarted(Activity activity) {
        boolean cameBack = mStarted.isEmpty();
        mStarted.add(activity);
        if (cameBack) {
            mHandler.removeCallbacks(mGone);
            mHandler.removeCallbacks(mTimeUp);
            // The timer may not have run: a background app can be frozen.
            if (mOffScreenSince >= 0
                    && SystemClock.elapsedRealtime() - mOffScreenSince > BACK_WITHIN_MS) {
                gone();
            }
            mOffScreenSince = -1;
            if (mNativeReady) BrowserLock.cameBack();
            tellObservers();
        }
        update();
    }

    @Override
    public void onActivityResumed(Activity activity) {
        mResumed = activity;
        update();
    }

    @Override
    public void onActivityPaused(Activity activity) {
        if (mResumed == activity) mResumed = null;
    }

    @Override
    public void onActivityStopped(Activity activity) {
        if (!mStarted.remove(activity)) return;
        if (!mStarted.isEmpty()) {
            // Another of the app's is over it. (Off the screen with the app, it hears the answer
            // as it comes back.)
            endQuestionOver(activity);
            return;
        }
        mOffScreenSince = SystemClock.elapsedRealtime();
        if (activity.isChangingConfigurations()) {
            mHandler.postDelayed(mGone, BACK_WITHIN_MS);
        } else {
            gone();
        }
    }

    /** Nothing of the app is on screen, since {@link #mOffScreenSince}. */
    private void gone() {
        if (mOffScreenSince < 0) return;
        mAsked = false;
        if (mNativeReady) BrowserLock.wentAway(mOffScreenSince);
        mOffScreenSince = -1;
        if (!mStarted.isEmpty()) return; // back already
        tellObservers();
        lockInTime();
    }

    private void tellObservers() {
        if (!isOn()) return;
        for (Runnable observer : new ArrayList<>(mObservers)) observer.run();
    }

    /**
     * Locks as the time away is up, for what shows outside the app meanwhile, while Android lets it
     * run in the background, as it does one that plays something.
     */
    private void lockInTime() {
        long due = mNativeReady ? BrowserLock.dueIn() : -1;
        if (due >= 0) mHandler.postDelayed(mTimeUp, due + 1);
    }

    private void timeUp() {
        BrowserLock.lookAgain();
        lockInTime(); // if that was early
    }

    @Override
    public void onActivitySaveInstanceState(Activity activity, Bundle state) {}

    @Override
    public void onActivityDestroyed(Activity activity) {
        endQuestionOver(activity);
        LockCoverView cover = mActivities.remove(activity);
        if (cover != null) cover.hide();
        mStarted.remove(activity);
        mHeldAgain.remove(activity);
        if (mResumed == activity) mResumed = null;
        Set<Intent> carried = Collections.newSetFromMap(new IdentityHashMap<>());
        for (Waiting one : new ArrayList<>(mWaiting)) {
            if (one.activity != activity) continue;
            mWaiting.remove(one);
            if (one.intent != null && activity.isChangingConfigurations() && carried.add(one.intent)) {
                mCarried.add(new Carried(activity, one.intent, one.isStart));
            }
        }
    }

    @Nullable LockCoverView coverForTesting(Activity activity) {
        return mActivities.get(activity);
    }

    static void setInstanceForTesting(@Nullable LockCover instance) {
        sInstance = instance;
    }
}
