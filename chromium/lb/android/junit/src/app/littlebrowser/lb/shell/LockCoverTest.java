// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.app.Dialog;
import android.app.KeyguardManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.net.Uri;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.View;
import android.view.WindowManager;

import androidx.fragment.app.FragmentActivity;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowLooper;
import org.robolectric.shadows.ShadowPackageManager;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.TimeUnit;

/**
 * The lock over the app: covers on every activity while it is locked, before the native side runs
 * too; what counts as going away; the prompt once per coming to the front; links that wait; no
 * picture in Recents.
 */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class LockCoverTest {
    private static final Intent LINK =
            new Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com/"));
    private static final Intent ICON =
            new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER);

    private final FakeLock mLock = new FakeLock();
    private int mStarts;
    private LockCover mCover;

    @Before
    public void setUp() {
        BrowserLock.setNativesForTesting(mLock);
        BrowserLock.resetObserversForTesting();
        deviceSecure(true);
    }

    @After
    public void tearDown() {
        if (mCover != null) {
            RuntimeEnvironment.getApplication().unregisterActivityLifecycleCallbacks(mCover);
        }
        LockCover.setInstanceForTesting(null);
        BrowserLock.resetObserversForTesting();
    }

    private static void deviceSecure(boolean secure) {
        KeyguardManager keyguard =
                (KeyguardManager)
                        ContextUtils.getApplicationContext()
                                .getSystemService(Context.KEYGUARD_SERVICE);
        shadowOf(keyguard).setIsDeviceSecure(secure);
    }

    private static void cached(int setting) {
        ContextUtils.getAppSharedPreferences()
                .edit()
                .putInt(LockCover.SETTING_PREF, setting)
                .apply();
    }

    /** The cover, as the app's start installs it; with the browser running already, or not yet. */
    private void install(boolean running) {
        mCover = new LockCover(() -> mStarts++);
        LockCover.setInstanceForTesting(mCover);
        RuntimeEnvironment.getApplication().registerActivityLifecycleCallbacks(mCover);
        if (running) mCover.onNativeReady();
    }

    private static ActivityController<FragmentActivity> open() {
        return Robolectric.buildActivity(FragmentActivity.class).setup();
    }

    private boolean covered(ActivityController<? extends Activity> window) {
        LockCoverView cover = mCover.coverForTesting(window.get());
        return cover != null && cover.viewForTesting().getParent() != null;
    }

    private static void leave(ActivityController<?> window) {
        window.pause().stop();
    }

    private static void comeBack(ActivityController<?> window) {
        window.restart().start().resume();
    }

    /** The app's icon, which these tests' manifest hasn't. */
    private static ComponentName launchable() {
        String app = ContextUtils.getApplicationContext().getPackageName();
        ComponentName name = new ComponentName(app, "app.littlebrowser.Launch");
        ShadowPackageManager packages =
                shadowOf(ContextUtils.getApplicationContext().getPackageManager());
        IntentFilter filter = new IntentFilter(Intent.ACTION_MAIN);
        filter.addCategory(Intent.CATEGORY_LAUNCHER);
        packages.addActivityIfNotPresent(name);
        packages.addIntentFilterForActivity(name, filter);
        return name;
    }

    /** What Android's message queue does a moment later: the prompt opens. */
    private void settle() {
        ShadowLooper.idleMainLooper(LockCover.LOOK_MS, TimeUnit.MILLISECONDS);
    }

    /** Locks as {@link FakeLock#lock} does, and lets the prompt open. */
    private void lock(int setting) {
        mLock.lock(setting);
        settle();
    }

    @Test
    public void everyActivityIsCoveredWhileLockedAndOneUnlockOpensAll() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> first = open();
        ActivityController<FragmentActivity> second = open();
        assertFalse(covered(first));
        mLock.lock(1);
        assertTrue(covered(first));
        assertTrue(covered(second));
        // One that opens while it is locked is locked.
        ActivityController<FragmentActivity> third = open();
        assertTrue(covered(third));
        mLock.answer(true);
        assertFalse(covered(first));
        assertFalse(covered(second));
        assertFalse(covered(third));
    }

    // The browser starts locked: an activity that shows before its native side runs is covered by
    // the setting as last seen, and the browser is started to ask.
    @Test
    public void coveredBeforeTheBrowserRuns() {
        cached(3);
        install(/* running= */ false);
        ActivityController<FragmentActivity> window = open();
        settle();
        assertTrue(covered(window));
        assertEquals(1, mStarts);
        assertTrue(mLock.unlocks.isEmpty());
        mLock.lock(3);
        mCover.onNativeReady();
        settle();
        assertTrue(covered(window));
        assertEquals(List.of(window.get()), mLock.unlocks);
        mLock.answer(true);
        assertFalse(covered(window));
    }

    @Test
    public void beforeTheBrowserRunsNothingIsCoveredWithoutTheSettingOrAScreenLock() {
        install(/* running= */ false);
        assertFalse(covered(open()));
        cached(3);
        deviceSecure(false);
        assertFalse(covered(open()));
        settle();
        assertEquals(0, mStarts);
    }

    // The setting is kept for the next start as it changes.
    @Test
    public void theSettingIsKeptForTheNextStart() {
        install(/* running= */ true);
        mLock.lock(4);
        assertEquals(
                4, ContextUtils.getAppSharedPreferences().getInt(LockCover.SETTING_PREF, 0));
        mLock.lock(BrowserLock.NEVER);
        assertEquals(
                0, ContextUtils.getAppSharedPreferences().getInt(LockCover.SETTING_PREF, 0));
    }

    @Test
    public void awayIsFromWhenNoActivityIsOnTheScreen() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> first = open();
        ActivityController<FragmentActivity> second = open();
        int back = mLock.cameBack;
        leave(first);
        assertTrue(mLock.wentAway.isEmpty());
        long now = SystemClock.elapsedRealtime();
        leave(second);
        assertEquals(List.of(now), mLock.wentAway);
        comeBack(second);
        assertEquals(back + 1, mLock.cameBack);
        comeBack(first);
        assertEquals(back + 1, mLock.cameBack);
    }

    // Closed, the prompt doesn't come again by itself until the app comes to the front again.
    @Test
    public void thePromptOpensOnceEachTimeTheAppComesToTheFront() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        lock(1);
        assertEquals(1, mLock.unlocks.size());
        mLock.answer(false);
        window.pause().resume();
        settle();
        assertEquals(1, mLock.unlocks.size());
        assertTrue(covered(window));
        // Unlock asks again, once at a time.
        mCover.coverForTesting(window.get()).unlockForTesting().performClick();
        mCover.coverForTesting(window.get()).unlockForTesting().performClick();
        assertEquals(2, mLock.unlocks.size());
        mLock.answer(false);
        leave(window);
        comeBack(window);
        settle();
        assertEquals(3, mLock.unlocks.size());
    }

    // Closed with the app off the screen, the prompt that was up is gone without a word: Unlock
    // opens a new one, rather than wait for it.
    @Test
    public void unlockAsksAgainThoughTheLastPromptNeverAnswered() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        lock(1);
        assertTrue(mLock.asking());
        SystemClock.setCurrentTimeMillis(
                SystemClock.elapsedRealtime() + LockCover.ONE_PRESS_MS);
        mCover.coverForTesting(window.get()).unlockForTesting().performClick();
        assertEquals(2, mLock.unlocks.size());
        mLock.answer(true);
        assertFalse(covered(window));
    }

    // The prompt was over an activity that closes, or that another of the app's covers: its answer
    // would never come, so the one in front asks.
    @Test
    public void aPromptOverAnActivityThatGoesIsAskedOverTheNext() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        ActivityController<FragmentActivity> settings = open();
        lock(1);
        assertEquals(List.of(settings.get()), mLock.unlocks);
        settings.pause();
        window.pause().resume();
        settings.stop().destroy();
        assertEquals(1, mLock.cancelled);
        settle();
        assertEquals(List.of(settings.get(), window.get()), mLock.unlocks);
    }

    // Whatever took it there, the phone's own PIN screen too: the time counts from then, and the
    // shared lock knows that an unlock came after.
    @Test
    public void offTheScreenIsAwayAtOnceAlsoUnderThePrompt() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        lock(1);
        long since = SystemClock.elapsedRealtime();
        leave(window);
        assertEquals(List.of(since), mLock.wentAway);
        mLock.answer(true);
        comeBack(window);
        settle();
        assertFalse(covered(window));
        assertEquals(1, mLock.unlocks.size());
    }

    // Turned, the window is made again: not away, unless it doesn't come back.
    @Test
    public void anActivityMadeAgainIsNotAway() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        window.recreate();
        ShadowLooper.idleMainLooper(LockCover.BACK_WITHIN_MS, TimeUnit.MILLISECONDS);
        assertTrue(mLock.wentAway.isEmpty());
    }

    // The time ran out while the app was in the background, where its timers don't run: it locks as
    // it comes back, with the cover there before anything is drawn.
    @Test
    public void itLocksAsItComesBack() {
        install(/* running= */ true);
        mLock.setting = 3;
        ActivityController<FragmentActivity> window = open();
        leave(window);
        mLock.due = true;
        window.restart().start();
        assertTrue(covered(window));
        window.resume();
        settle();
        assertEquals(1, mLock.unlocks.size());
    }

    // A link comes before the activity it brings to the front has started.
    @Test
    public void aLinkThatBringsItBackWaitsToo() {
        install(/* running= */ true);
        mLock.setting = 3;
        ActivityController<FragmentActivity> window = open();
        leave(window);
        mLock.due = true;
        List<String> opened = new ArrayList<>();
        LockCover.openWhenUnlocked(window.get(), LINK, () -> opened.add("link"));
        assertTrue(opened.isEmpty());
        comeBack(window);
        settle();
        mLock.answer(true);
        assertEquals(List.of("link"), opened);
    }

    @Test
    public void linksWaitForTheUnlockAndGoWithTheirActivity() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        ActivityController<FragmentActivity> closed = open();
        List<String> opened = new ArrayList<>();
        LockCover.openWhenUnlocked(window.get(), LINK, () -> opened.add("at once"));
        assertEquals(List.of("at once"), opened);
        opened.clear();
        mLock.lock(1);
        LockCover.openWhenUnlocked(window.get(), LINK, () -> opened.add("link"));
        LockCover.openWhenUnlocked(closed.get(), LINK, () -> opened.add("gone"));
        // The app's icon opens nothing: nothing to hold back.
        LockCover.openWhenUnlocked(window.get(), ICON, () -> opened.add("icon"));
        assertEquals(List.of("icon"), opened);
        closed.pause();
        window.pause().resume(); // in front again
        closed.stop().destroy();
        settle();
        mLock.answer(true);
        assertEquals(List.of("icon", "link"), opened);
    }

    @Test
    public void anActivityOpenedForALinkStartsOnceUnlocked() {
        cached(1);
        install(/* running= */ false);
        List<String> started = new ArrayList<>();
        Activity plain = Robolectric.buildActivity(FragmentActivity.class).create().get();
        assertFalse(LockCover.delaysStart(plain, null, () -> started.add("plain")));
        ActivityController<FragmentActivity> window =
                Robolectric.buildActivity(FragmentActivity.class, LINK);
        window.setup();
        // Made again, it opened what it was for long ago.
        assertFalse(LockCover.delaysStart(window.get(), new Bundle(), () -> {}));
        assertTrue(LockCover.delaysStart(window.get(), null, () -> started.add("link")));
        mLock.lock(1);
        mCover.onNativeReady();
        settle();
        assertTrue(started.isEmpty());
        mLock.answer(true);
        assertEquals(List.of("link"), started);
        assertFalse(LockCover.delaysStart(window.get(), null, () -> {}));
    }

    @Test
    public void sharesAndFilesWaitTooAndPlainStartsDont() {
        assertTrue(LockCover.opensSomething(LINK));
        assertTrue(LockCover.opensSomething(new Intent(Intent.ACTION_SEND)));
        assertTrue(LockCover.opensSomething(new Intent(Intent.ACTION_WEB_SEARCH)));
        // What it opens can be in its extras alone.
        assertTrue(LockCover.opensSomething(new Intent().putExtra("page", 1)));
        assertTrue(
                LockCover.opensSomething(new Intent(Intent.ACTION_MAIN).putExtra("page", 1)));
        assertFalse(LockCover.opensSomething(ICON));
        // Launchers add extras of their own.
        assertFalse(LockCover.opensSomething(new Intent(ICON).putExtra("profile", 1)));
        assertFalse(LockCover.opensSomething(new Intent()));
        assertFalse(LockCover.opensSomething(null));
    }

    // Made again while locked, the activity comes without what it was given: the new one gets
    // the link once unlocked.
    @Test
    public void aLinkOutlivesTheActivityBeingMadeAgain() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        lock(1);
        List<String> opened = new ArrayList<>();
        LockCover.openWhenUnlocked(window.get(), LINK, () -> opened.add("old"));
        window.recreate();
        settle();
        assertTrue(covered(window));
        mLock.answer(true);
        assertTrue(opened.isEmpty());
        Intent again = shadowOf(window.get()).getNextStartedActivity();
        assertEquals(LINK.getData(), again.getData());
        assertEquals(window.get().getClass().getName(), again.getComponent().getClassName());
        assertTrue((again.getFlags() & Intent.FLAG_ACTIVITY_SINGLE_TOP) != 0);
    }

    // A tap on a notification or a download, with no window of ours there: the browser comes, to
    // ask, and what was tapped opens after.
    @Test
    public void aNotificationsTapWaitsAndBringsTheBrowser() {
        ComponentName name = launchable();
        install(/* running= */ true);
        List<String> done = new ArrayList<>();
        LockCover.runWhenUnlocked(() -> done.add("at once"));
        assertEquals(List.of("at once"), done);
        mLock.lock(1);
        LockCover.runWhenUnlocked(() -> done.add("after"));
        assertEquals(List.of("at once"), done);
        assertEquals(
                name,
                shadowOf(RuntimeEnvironment.getApplication())
                        .getNextStartedActivity()
                        .getComponent());
        ActivityController<FragmentActivity> window = open();
        settle();
        mLock.answer(true);
        assertEquals(List.of("at once", "after"), done);
        assertFalse(covered(window));
    }

    // What shows the lock outside the app follows the setting, and hears of changes.
    @Test
    public void whetherItIsOnIsTheSetting() {
        assertFalse(LockCover.isOn());
        cached(3);
        install(/* running= */ false);
        assertTrue(LockCover.isOn());
        mLock.setting = BrowserLock.NEVER;
        mCover.onNativeReady();
        assertFalse(LockCover.isOn());
        int[] heard = {0};
        Runnable changed = () -> heard[0]++;
        LockCover.addObserver(changed);
        mLock.lock(1);
        assertTrue(LockCover.isOn());
        assertEquals(1, heard[0]);
        LockCover.removeObserver(changed);
        mLock.lock(BrowserLock.NEVER);
        assertEquals(1, heard[0]);
    }

    // A dialog is a window of its own, over the cover: it hides meanwhile, and is back after.
    @Test
    public void dialogsHideWhileLocked() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        Dialog dialog = new Dialog(window.get());
        dialog.setContentView(new View(window.get()));
        dialog.show();
        View shown = dialog.getWindow().getDecorView();
        assertEquals(View.VISIBLE, shown.getVisibility());
        lock(1);
        assertEquals(View.INVISIBLE, shown.getVisibility());
        assertEquals(View.VISIBLE, window.get().getWindow().getDecorView().getVisibility());
        mLock.answer(true);
        assertEquals(View.VISIBLE, shown.getVisibility());
    }

    // One can open while it is locked, under the prompt too: Android tells of none.
    @Test
    public void aDialogThatOpensWhileLockedIsHidden() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        lock(1);
        Dialog late = new Dialog(window.get());
        late.setContentView(new View(window.get()));
        late.show();
        View shown = late.getWindow().getDecorView();
        settle();
        assertEquals(View.INVISIBLE, shown.getVisibility());
        Dialog underPrompt = new Dialog(window.get());
        underPrompt.setContentView(new View(window.get()));
        underPrompt.show();
        mLock.answer(false);
        assertEquals(
                View.INVISIBLE, underPrompt.getWindow().getDecorView().getVisibility());
        mCover.coverForTesting(window.get()).unlockForTesting().performClick();
        mLock.answer(true);
        assertEquals(View.VISIBLE, shown.getVisibility());
        assertEquals(View.VISIBLE, underPrompt.getWindow().getDecorView().getVisibility());
    }

    /** A video's own little window. */
    /** As Chromium's Custom Tab, which waits with its start. */
    public static class LittleActivity extends FragmentActivity implements LockCover.LittleWindow {
        static final List<String> sStarted = new ArrayList<>();
        boolean mMinimized;
        boolean mHeld;

        @Override
        protected void onCreate(Bundle state) {
            super.onCreate(state);
            mHeld = LockCover.delaysStart(this, state, () -> sStarted.add("later"));
            if (!mHeld) sStarted.add("at once");
        }

        @Override
        public boolean isMinimized() {
            return mMinimized;
        }

        @Override
        public boolean isInPictureInPictureMode() {
            return mMinimized;
        }
    }

    // Made again while it waits, as when dark mode comes on, a little window waits again and opens
    // its link by itself: not sent once more, it would open twice.
    @Test
    public void aLittleWindowMadeAgainOpensItsLinkOnce() {
        install(/* running= */ true);
        LittleActivity.sStarted.clear();
        lock(1);
        ActivityController<LittleActivity> window =
                Robolectric.buildActivity(LittleActivity.class, LINK).setup();
        assertTrue(LockCover.holdsStart(window.get()));
        window.recreate();
        settle();
        assertTrue(window.get().mHeld);
        assertTrue(LockCover.holdsStart(window.get()));
        assertTrue(LittleActivity.sStarted.isEmpty());
        mLock.answer(true);
        assertEquals(List.of("later"), LittleActivity.sStarted);
        assertFalse(LockCover.holdsStart(window.get()));
        assertEquals(null, shadowOf(window.get()).getNextStartedActivity());
        // Opened by now, one made again while locked doesn't wait: it shows what it had.
        lock(1);
        window.recreate();
        assertFalse(window.get().mHeld);
    }

    // Small, over other apps, it shows its page's title and address.
    @Test
    public void aLittleWindowMadeSmallIsCovered() {
        install(/* running= */ true);
        ActivityController<LittleActivity> window =
                Robolectric.buildActivity(LittleActivity.class).setup();
        window.get().mMinimized = true;
        lock(1);
        assertTrue(covered(window));
    }

    // Paused, the media controls may stay up while Android freezes the app: they say nothing from
    // the moment it is off the screen. Playing, they do until it locks.
    @Test
    public void mediaControlsHideWhatPlaysInTime() {
        install(/* running= */ true);
        List<Boolean> told = new ArrayList<>();
        LockCover.addObserver(() -> told.add(LockCover.hidesWhatPlays(/* paused= */ true)));
        ActivityController<FragmentActivity> window = open();
        leave(window);
        assertFalse(LockCover.hidesWhatPlays(/* paused= */ true));
        assertTrue("the lock is off", told.isEmpty());
        comeBack(window);
        mLock.setting = 3;
        assertFalse(LockCover.hidesWhatPlays(/* paused= */ true));
        mLock.dueIn = 60_000;
        leave(window);
        assertEquals(List.of(true), told);
        assertFalse(LockCover.hidesWhatPlays(/* paused= */ false));
        comeBack(window);
        assertEquals(List.of(true, false), told);
        ShadowLooper.idleMainLooper(2, TimeUnit.MINUTES);
        assertFalse("back in time", LockCover.locked());
        leave(window);
        mLock.due = true;
        mLock.dueIn = -1;
        ShadowLooper.idleMainLooper(59, TimeUnit.SECONDS);
        assertFalse(mLock.locked);
        ShadowLooper.idleMainLooper(2, TimeUnit.SECONDS);
        assertTrue(mLock.locked);
        assertTrue(LockCover.hidesWhatPlays(/* paused= */ false));
    }

    public static class PopActivity extends FragmentActivity {
        boolean mPopped = true;

        @Override
        public boolean isInPictureInPictureMode() {
            return mPopped;
        }
    }

    @Test
    public void aPoppedOutVideoPlaysOnUntilItIsAWindowAgain() {
        install(/* running= */ true);
        ActivityController<PopActivity> video =
                Robolectric.buildActivity(PopActivity.class).setup();
        lock(1);
        assertFalse(covered(video));
        assertTrue(mLock.unlocks.isEmpty());
        video.get().mPopped = false;
        settle();
        assertTrue(covered(video));
    }

    private static boolean secure(ActivityController<FragmentActivity> window) {
        return (window.get().getWindow().getAttributes().flags
                        & WindowManager.LayoutParams.FLAG_SECURE)
                != 0;
    }

    // Android 11 and 12 leave a window out of Recents only by its secure flag, and take the
    // picture as it goes: it is on for as long as the lock is.
    @Test
    @Config(sdk = 31)
    public void recentsShowsNoPictureOnAndroid12() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        assertFalse(secure(window));
        mLock.setting = 3;
        BrowserLock.notifyForTesting();
        assertFalse(covered(window));
        assertTrue(secure(window));
        assertTrue(secure(open()));
        mLock.setting = BrowserLock.NEVER;
        BrowserLock.notifyForTesting();
        assertFalse(secure(window));
    }

    /** Notes what Recents is told. */
    public static class NotingActivity extends FragmentActivity {
        final List<Boolean> mPictures = new ArrayList<>();

        @Override
        public void setRecentsScreenshotEnabled(boolean enabled) {
            mPictures.add(enabled);
        }
    }

    // Android 13 can leave out the picture alone: screenshots work until it locks.
    @Test
    public void recentsShowsNoPictureWhileTheLockIsOn() {
        install(/* running= */ true);
        NotingActivity activity =
                Robolectric.buildActivity(NotingActivity.class).setup().get();
        assertEquals(List.of(), activity.mPictures);
        mLock.setting = 3;
        BrowserLock.notifyForTesting();
        assertEquals(List.of(false), activity.mPictures);
        assertEquals(
                0,
                activity.getWindow().getAttributes().flags
                        & WindowManager.LayoutParams.FLAG_SECURE);
        mLock.setting = BrowserLock.NEVER;
        BrowserLock.notifyForTesting();
        assertEquals(List.of(false, true), activity.mPictures);
    }

    @Test
    public void aLockedWindowIsSecureAndAnotherOwnersFlagStays() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> plain = open();
        ActivityController<FragmentActivity> incognito = open();
        incognito.get().getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        lock(1);
        assertTrue(secure(plain));
        assertTrue(secure(incognito));
        mLock.answer(true);
        assertFalse(secure(plain));
        assertTrue(secure(incognito));
    }

    @Test
    public void withoutTheCoverNothingIsLockedAndLinksOpen() {
        LockCover.setInstanceForTesting(null);
        assertFalse(LockCover.locked());
        List<String> opened = new ArrayList<>();
        Activity activity = open().get();
        LockCover.openWhenUnlocked(activity, LINK, () -> opened.add("link"));
        assertEquals(List.of("link"), opened);
        assertFalse(LockCover.delaysStart(activity, null, () -> {}));
    }

    @Test
    public void aClosedActivityIsForgotten() {
        install(/* running= */ true);
        ActivityController<FragmentActivity> window = open();
        mLock.lock(1);
        assertNotNull(mCover.coverForTesting(window.get()));
        window.pause().stop().saveInstanceState(new Bundle()).destroy();
        assertNull(mCover.coverForTesting(window.get()));
    }

    // Android's prompt needs a FragmentActivity: over any other, Unlock opens the browser's window.
    @Test
    public void unlockOverAnotherKindOfActivityOpensTheBrowser() {
        ComponentName name = launchable();
        install(/* running= */ true);
        ActivityController<Activity> window =
                Robolectric.buildActivity(Activity.class).setup();
        lock(1);
        assertTrue(covered(window));
        assertTrue(mLock.unlocks.isEmpty());
        mCover.coverForTesting(window.get()).unlockForTesting().performClick();
        assertTrue(mLock.unlocks.isEmpty());
        assertEquals(name, shadowOf(window.get()).getNextStartedActivity().getComponent());
    }
}
