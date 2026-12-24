// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.RadioButton;

import androidx.activity.ComponentActivity;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;

import app.littlebrowser.lb.lock.BrowserLock;
import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;

import java.util.ArrayList;
import java.util.List;

/**
 * First run's question for the lock: asked once per browser with Don't lock chosen, on a device
 * with a screen lock; the lock takes the unlock, without which the question stays.
 */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class BrowserLockScreenTest {
    private ComponentActivity mActivity;
    private final FakeLock mLock = new FakeLock();
    private int mDone;
    private final List<BrowserLockScreen> mScreens = new ArrayList<>();

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(ComponentActivity.class).setup().get();
        BrowserLock.setNativesForTesting(mLock);
    }

    // A screen left up would count as another window asking, in later tests.
    @After
    public void tearDown() {
        for (BrowserLockScreen screen : mScreens) screen.abandon();
    }

    private BrowserLockScreen ask() {
        BrowserLockScreen screen = BrowserLockScreen.maybeShow(mActivity, () -> mDone++);
        if (screen != null) mScreens.add(screen);
        return screen;
    }

    private static <T extends View> List<T> views(View view, Class<T> type) {
        List<T> found = new ArrayList<>();
        collect(view, type, found);
        return found;
    }

    private static <T extends View> void collect(View view, Class<T> type, List<T> found) {
        if (type.isInstance(view)) found.add(type.cast(view));
        if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) collect(group.getChildAt(i), type, found);
        }
    }

    private static Button button(View root, String label) {
        for (Button button : views(root, Button.class)) {
            if (!(button instanceof RadioButton) && button.getText().toString().equals(label)) {
                return button;
            }
        }
        throw new AssertionError("no button " + label);
    }

    @Test
    public void askedOnceWithDontLockChosen() {
        BrowserLockScreen screen = ask();
        assertNotNull(screen);
        List<RadioButton> choices = views(screen.viewForTesting(), RadioButton.class);
        assertEquals(2, choices.size());
        assertEquals("Don't lock", choices.get(0).getText().toString());
        assertEquals("Lock after 5 minutes away", choices.get(1).getText().toString());
        assertTrue(choices.get(0).isChecked());
        // Another window doesn't ask it too: it goes straight on.
        assertNull(ask());
        assertEquals(1, mDone);
        assertFalse(mLock.asked);
        button(screen.viewForTesting(), "Use this").performClick();
        assertTrue(mLock.asked);
        assertFalse(mLock.asking());
        assertEquals(BrowserLock.NEVER, mLock.setting);
        assertEquals(2, mDone);
        assertNull(ask());
        assertEquals(3, mDone);
    }

    @Test
    public void theLockTakesTheUnlockAndTheQuestionStaysWithout() {
        BrowserLockScreen screen = ask();
        screen.chooseForTesting(1);
        Button use = button(screen.viewForTesting(), "Use this");
        use.performClick();
        assertTrue(mLock.asking());
        assertTrue(screen.isShown());
        mLock.answer(false);
        assertTrue(screen.isShown());
        assertFalse(mLock.asked);
        assertEquals(0, mDone);
        use.performClick();
        mLock.answer(true);
        assertFalse(screen.isShown());
        assertTrue(mLock.asked);
        assertEquals(mLock.offered(), mLock.setting);
        assertEquals(1, mDone);
    }

    @Test
    public void backUsesTheChoice() {
        BrowserLockScreen screen = ask();
        mActivity.getOnBackPressedDispatcher().onBackPressed();
        assertFalse(screen.isShown());
        assertTrue(mLock.asked);
        assertEquals(1, mDone);
    }

    @Test
    public void notAskedBeforeTheDeviceHasAScreenLock() {
        mLock.canAsk = false;
        assertNull(ask());
        assertEquals(1, mDone);
        assertFalse(mLock.asked);
        mLock.canAsk = true;
        assertNotNull(ask());
    }

    @Test
    @Config(sdk = 29)
    public void neverAskedOnAndroid10() {
        assertNull(ask());
        assertEquals(1, mDone);
    }

    // The window going before an answer: no next question, and the next window asks it again.
    @Test
    public void abandoningLeavesItToAskAgain() {
        BrowserLockScreen screen = ask();
        screen.abandon();
        assertFalse(screen.isShown());
        assertEquals(0, mDone);
        assertFalse(mLock.asked);
        assertNotNull(ask());
    }
}
