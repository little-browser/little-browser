// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;

/** The browser's lock for tests of what our patches to Chromium do with it. */
public final class LockForTests {
    private LockForTests() {}

    /** The lock, off, in a browser that runs; {@link #remove} at the test's end. */
    public static FakeLock install() {
        FakeLock lock = new FakeLock();
        BrowserLock.setNativesForTesting(lock);
        BrowserLock.resetObserversForTesting();
        LockCover cover = new LockCover(() -> {});
        LockCover.setInstanceForTesting(cover);
        cover.onNativeReady();
        return lock;
    }

    /** The user unlocks it. */
    public static void unlock(FakeLock lock, Activity activity) {
        lock.unlock(activity, unlocked -> {});
        lock.answer(true);
    }

    public static void remove() {
        LockCover.setInstanceForTesting(null);
        BrowserLock.resetObserversForTesting();
    }
}
