// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.lock;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import android.app.Activity;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.Config;

import org.chromium.base.Callback;
import org.chromium.base.test.BaseRobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

/** The lock's Java side: which Androids have it, its observers, and what goes to the native side. */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class BrowserLockTest {
    /**
     * The shared lock, as Java sees it: locked, what it was told and asked for; {@link #answer}
     * ends the unlock that is up, and a new one ends the last, as the device's does.
     */
    public static final class FakeLock implements BrowserLock.Natives {
        public int setting;
        public boolean canAsk = true;
        public boolean asked;
        public boolean locked;
        public int observed;
        public int cameBack;
        /** The time away is up: the next look, or coming back, locks it. */
        public boolean due;
        /** What {@link #dueIn} answers. */
        public long dueIn = -1;
        public int cancelled;
        public final List<Long> wentAway = new ArrayList<>();
        public final List<Activity> unlocks = new ArrayList<>();
        private Callback<Boolean> mUp;
        private Activity mOver;

        public boolean asking() {
            return mUp != null;
        }

        private void ask(Activity activity, Callback<Boolean> done) {
            Callback<Boolean> last = mUp;
            mUp = done;
            mOver = activity;
            if (last != null) last.onResult(false);
        }

        /** The user unlocks the device, or closes the question. */
        public void answer(boolean unlocked) {
            Callback<Boolean> up = mUp;
            mUp = null;
            if (unlocked && locked) {
                locked = false;
                if (observed > 0) BrowserLock.onChanged();
            }
            up.onResult(unlocked);
        }

        /** It locks, or its setting changes, and says so. */
        public void lock(int newSetting) {
            setting = newSetting;
            locked = newSetting != BrowserLock.NEVER;
            if (observed > 0) BrowserLock.onChanged();
        }

        @Override
        public void observe() {
            observed++;
        }

        @Override
        public boolean canAsk() {
            return canAsk;
        }

        @Override
        public boolean askingOver(Activity activity) {
            return mUp != null && mOver == activity;
        }

        @Override
        public void cancelQuestion() {
            cancelled++;
            if (mUp != null) answer(false);
        }

        @Override
        public int setting() {
            return setting;
        }

        @Override
        public int[] choices() {
            return new int[] {0, 1, 3};
        }

        @Override
        public int offered() {
            return 3;
        }

        @Override
        public String label(int setting) {
            return "choice " + setting;
        }

        @Override
        public void set(Activity activity, int newSetting, Callback<Boolean> done) {
            ask(
                    activity,
                    unlocked -> {
                        if (unlocked) {
                            setting = newSetting;
                            if (observed > 0) BrowserLock.onChanged();
                        }
                        done.onResult(unlocked);
                    });
        }

        @Override
        public boolean shouldAsk() {
            return !asked && canAsk;
        }

        @Override
        public void markAsked() {
            asked = true;
        }

        @Override
        public long dueIn() {
            return dueIn;
        }

        @Override
        public boolean locked() {
            return locked;
        }

        @Override
        public void unlock(Activity activity, Callback<Boolean> ended) {
            unlocks.add(activity);
            ask(activity, ended);
        }

        @Override
        public void lookAgain() {
            if (!due) return;
            due = false;
            lock(setting);
        }

        @Override
        public void wentAway(long since) {
            wentAway.add(since);
        }

        @Override
        public void cameBack() {
            cameBack++;
            lookAgain();
        }
    }

    private final FakeLock mLock = new FakeLock();

    @Before
    public void setUp() {
        BrowserLock.setNativesForTesting(mLock);
        BrowserLock.resetObserversForTesting();
    }

    @After
    public void tearDown() {
        BrowserLock.resetObserversForTesting();
    }

    @Test
    @Config(sdk = 29)
    public void android10HasNoLock() {
        assertFalse(BrowserLock.supported());
    }

    @Test
    @Config(sdk = 30)
    public void android11HasIt() {
        assertTrue(BrowserLock.supported());
    }

    @Test
    public void observersHearOfEveryChangeUntilTheyLeave() {
        int[] heard = {0, 0};
        Runnable first = () -> heard[0]++;
        BrowserLock.addObserver(first);
        BrowserLock.addObserver(() -> heard[1]++);
        assertEquals(1, mLock.observed);
        mLock.lock(1);
        BrowserLock.removeObserver(first);
        mLock.lock(BrowserLock.NEVER);
        assertEquals(1, heard[0]);
        assertEquals(2, heard[1]);
    }

    // Not as it locks, nor for a change of its setting.
    @Test
    public void unlockObserversHearOnlyOfUnlocks() {
        int[] heard = {0};
        Runnable observer = () -> heard[0]++;
        BrowserLock.addUnlockObserver(observer);
        mLock.lock(1);
        BrowserLock.notifyForTesting();
        assertEquals(0, heard[0]);
        mLock.unlock(null, unlocked -> {});
        mLock.answer(true);
        assertEquals(1, heard[0]);
        BrowserLock.notifyForTesting();
        assertEquals(1, heard[0]);
        BrowserLock.removeUnlockObserver(observer);
        mLock.lock(1);
        mLock.unlock(null, unlocked -> {});
        mLock.answer(true);
        assertEquals(1, heard[0]);
    }

    // Added while it is locked, as at the browser's start.
    @Test
    public void anObserverAddedWhileLockedHearsOfTheUnlock() {
        int[] heard = {0};
        mLock.lock(1);
        BrowserLock.addUnlockObserver(() -> heard[0]++);
        mLock.unlock(null, unlocked -> {});
        mLock.answer(true);
        assertEquals(1, heard[0]);
    }

    // Incognito tabs restored after the unlock ask for no second one, until the user has left.
    @Test
    public void anUnlockCountsForTheVisit() {
        BrowserLock.addObserver(() -> {});
        assertFalse(BrowserLock.unlockedThisVisit());
        mLock.lock(1);
        assertFalse(BrowserLock.unlockedThisVisit());
        mLock.unlock(null, unlocked -> {});
        mLock.answer(true);
        assertTrue(BrowserLock.unlockedThisVisit());
        BrowserLock.wentAway(5);
        assertEquals(List.of(5L), mLock.wentAway);
        assertFalse(BrowserLock.unlockedThisVisit());
    }

    @Test
    @Config(sdk = 29)
    public void android10AsksNothingOfTheNativeSide() {
        BrowserLock.addUnlockObserver(() -> {});
        assertEquals(0, mLock.observed);
    }
}
