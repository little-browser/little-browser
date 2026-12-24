// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.mock;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.view.DragEvent;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.EditText;
import android.widget.FrameLayout;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.annotation.Config;
import org.robolectric.util.ReflectionHelpers;

import org.chromium.base.test.BaseRobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

/** One activity's lock screen: over everything, keeping input to itself, and leaving no trace. */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class LockCoverViewTest {
    /** An activity with a field, which notes the keys that reach it. */
    public static class FormActivity extends Activity {
        final List<Integer> mKeys = new ArrayList<>();
        boolean mLeft;
        int mFocusChanges;

        @Override
        public boolean dispatchKeyEvent(KeyEvent event) {
            mKeys.add(event.getKeyCode());
            return super.dispatchKeyEvent(event);
        }

        @Override
        public boolean moveTaskToBack(boolean nonRoot) {
            mLeft = true;
            return true;
        }

        @Override
        public void onWindowFocusChanged(boolean hasFocus) {
            super.onWindowFocusChanged(hasFocus);
            mFocusChanges++;
        }
    }

    private FormActivity mActivity;
    private EditText mField;
    private FrameLayout mContent;
    private int mWindowsOpened;
    private final List<Activity> mUnlocks = new ArrayList<>();

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(FormActivity.class).create().get();
        mField = new EditText(mActivity);
        mField.setText("half a form");
        mContent = new FrameLayout(mActivity);
        mContent.addView(mField);
        mActivity.setContentView(mContent);
        ViewGroup decor = decor();
        decor.setFocusableInTouchMode(true);
        mField.requestFocus();
    }

    private ViewGroup decor() {
        return (ViewGroup) mActivity.getWindow().getDecorView();
    }

    private LockCoverView show() {
        return LockCoverView.show(mActivity, mUnlocks::add, () -> mWindowsOpened++);
    }

    private static KeyEvent key(int action, int code) {
        return new KeyEvent(action, code);
    }

    @Test
    public void itIsOverEverythingAndOpaque() {
        LockCoverView cover = show();
        assertSame(cover.viewForTesting(), decor().getChildAt(decor().getChildCount() - 1));
        ColorDrawable background = (ColorDrawable) cover.viewForTesting().getBackground();
        assertEquals(255, Color.alpha(background.getColor()));
        // Whatever the activity adds later comes under it, and out of reach.
        View late = new FrameLayout(mActivity);
        decor().addView(late);
        cover.keepOnTop();
        assertSame(cover.viewForTesting(), decor().getChildAt(decor().getChildCount() - 1));
        assertEquals(
                View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS,
                late.getImportantForAccessibility());
        cover.hide();
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO, late.getImportantForAccessibility());
    }

    @Test
    public void whatIsUnderItIsOutOfReachUntilItGoes() {
        assertTrue(mField.hasFocus());
        LockCoverView cover = show();
        assertFalse(mField.hasFocus());
        assertFalse(mField.requestFocus());
        assertTrue(cover.viewForTesting().hasFocus());
        cover.hide();
        assertNull(cover.viewForTesting().getParent());
        // As it was left: nobody has to tap the field again.
        assertTrue(mField.hasFocus());
        assertEquals("half a form", mField.getText().toString());
    }

    // The activity's shortcuts don't work under it: a key goes to the cover only.
    @Test
    public void keysReachOnlyTheCover() {
        LockCoverView cover = show();
        mActivity.getWindow()
                .getCallback()
                .dispatchKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_T));
        assertTrue(mActivity.mKeys.isEmpty());
        // The volume keys stay the phone's.
        assertFalse(
                mActivity
                        .getWindow()
                        .getCallback()
                        .dispatchKeyEvent(
                                key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_VOLUME_UP)));
        assertFalse(mActivity.getWindow().getCallback().onSearchRequested());
        cover.hide();
        mActivity.getWindow()
                .getCallback()
                .dispatchKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_T));
        assertEquals(List.of(KeyEvent.KEYCODE_T), mActivity.mKeys);
    }

    private static MotionEvent mouse(int action) {
        MotionEvent event = MotionEvent.obtain(0, 0, action, 5, 5, 0);
        event.setSource(InputDevice.SOURCE_MOUSE);
        return event;
    }

    // A finger, a mouse's click and wheel, and a drop from another app stay on the cover.
    @Test
    public void pointersAndDropsReachOnlyTheCover() {
        List<Integer> under = new ArrayList<>();
        mContent.setOnTouchListener((view, event) -> under.add(event.getAction()));
        mContent.setOnGenericMotionListener((view, event) -> under.add(event.getAction()));
        LockCoverView cover = show();
        Window.Callback window = mActivity.getWindow().getCallback();
        assertTrue(window.dispatchTouchEvent(mouse(MotionEvent.ACTION_DOWN)));
        assertTrue(window.dispatchGenericMotionEvent(mouse(MotionEvent.ACTION_BUTTON_PRESS)));
        assertTrue(window.dispatchGenericMotionEvent(mouse(MotionEvent.ACTION_SCROLL)));
        assertTrue(window.dispatchTrackballEvent(mouse(MotionEvent.ACTION_MOVE)));
        assertTrue(
                window.dispatchKeyShortcutEvent(
                        key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_T)));
        assertTrue(under.isEmpty());
        DragEvent drag = mock(DragEvent.class);
        ReflectionHelpers.setField(DragEvent.class, drag, "mAction", DragEvent.ACTION_DRAG_STARTED);
        assertTrue(cover.viewForTesting().dispatchDragEvent(drag));
    }

    @Test
    public void enterUnlocksAndTabStays() {
        LockCoverView cover = show();
        // Keys go to what has a place on the screen.
        decor().measure(
                View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY));
        decor().layout(0, 0, 400, 800);
        Window.Callback window = mActivity.getWindow().getCallback();
        window.dispatchKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER));
        window.dispatchKeyEvent(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_ENTER));
        assertEquals(List.of(mActivity), mUnlocks);
        // Not taken here, so that Android moves the focus, which has nowhere else to go.
        assertFalse(window.dispatchKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)));
        assertTrue(cover.viewForTesting().hasFocus());
    }

    // Another callback that took the window's meanwhile still calls ours: once the cover is gone,
    // everything goes through.
    @Test
    public void goneItLetsEverythingThrough() {
        LockCoverView cover = show();
        Window.Callback ours = mActivity.getWindow().getCallback();
        cover.hide();
        ours.dispatchKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_T));
        assertEquals(List.of(KeyEvent.KEYCODE_T), mActivity.mKeys);
    }

    // A Custom Tab in another app's task: back to that app, not out of both.
    @Test
    public void backInAnotherAppsTaskClosesOnlyThisActivity() {
        shadowOf(mActivity).setIsTaskRoot(false);
        show();
        mActivity.getWindow()
                .getCallback()
                .dispatchKeyEvent(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK));
        assertFalse(mActivity.mLeft);
        assertTrue(mActivity.isFinishing());
    }

    @Test
    public void backLeavesTheApp() {
        show();
        mActivity.getWindow()
                .getCallback()
                .dispatchKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK));
        assertFalse(mActivity.mLeft);
        mActivity.getWindow()
                .getCallback()
                .dispatchKeyEvent(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK));
        assertTrue(mActivity.mLeft);
        assertFalse(mActivity.isFinishing());
    }

    // The rest of what a window tells its activity goes on; losing the focus may be a dialog.
    @Test
    public void otherWindowEventsGoOn() {
        show();
        mActivity.getWindow().getCallback().onWindowFocusChanged(true);
        assertEquals(1, mActivity.mFocusChanges);
        assertEquals(0, mWindowsOpened);
        mActivity.getWindow().getCallback().onWindowFocusChanged(false);
        assertEquals(2, mActivity.mFocusChanges);
        assertEquals(1, mWindowsOpened);
    }

    @Test
    public void unlockAsksForItsActivity() {
        LockCoverView cover = show();
        cover.unlockForTesting().performClick();
        assertEquals(List.of(mActivity), mUnlocks);
    }
}
