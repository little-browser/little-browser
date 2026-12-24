// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.chromium.build.NullUtil.assumeNonNull;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Build;
import android.view.ActionMode;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.KeyboardShortcutGroup;
import android.view.Menu;
import android.view.MenuItem;
import android.view.MotionEvent;
import android.view.SearchEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import org.chromium.base.Callback;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The lock screen over one activity (docs/ux.md "Device unlock"): the logo, "Little Browser is
 * locked" and Unlock, over everything in its window. What is under it takes no touch, key or focus,
 * and a screen reader doesn't reach it; Back leaves the app. Hidden again, the activity is as it was
 * left, a half-filled form's field with the keyboard's focus too.
 */
@NullMarked
final class LockCoverView {
    private final Activity mActivity;
    private final Runnable mWindowOpened;
    private final FrameLayout mRoot;
    private final Button mUnlock;
    private final Map<View, Integer> mAccessibility = new HashMap<>();
    private final Map<ViewGroup, Integer> mFocusability = new HashMap<>();
    private final @Nullable View mFocused;
    private final Window.Callback mCallback;
    private final Window.Callback mInput;
    private @Nullable Object mBack;

    /**
     * Covers {@code activity}. {@code unlock} gets it when Unlock is pressed; {@code windowOpened}
     * runs when another window took its focus: a dialog of the app's may have opened over the cover.
     */
    static LockCoverView show(Activity activity, Callback<Activity> unlock, Runnable windowOpened) {
        return new LockCoverView(activity, unlock, windowOpened);
    }

    private LockCoverView(Activity activity, Callback<Activity> unlock, Runnable windowOpened) {
        mActivity = activity;
        mWindowOpened = windowOpened;
        Window window = activity.getWindow();
        ViewGroup decor = (ViewGroup) window.getDecorView();
        mFocused = decor.findFocus();
        if (mFocused != null) {
            InputMethodManager keyboard =
                    (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
            if (keyboard != null) keyboard.hideSoftInputFromWindow(decor.getWindowToken(), 0);
        }

        mRoot = new FrameLayout(activity);
        // The theme's background, opaque: some of our activities have none.
        mRoot.setBackgroundColor(
                SyncCards.themeColor(activity, android.R.attr.colorBackground) | Color.BLACK);
        mRoot.setFocusableInTouchMode(true);
        // Its text and button are what a screen reader has to say, not the screen as a whole.
        mRoot.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        // A drag from another app goes past the window's callback, to the topmost view that takes
        // it; taken here, it is dropped nowhere.
        mRoot.setOnDragListener((view, event) -> true);
        LinearLayout column = new LinearLayout(activity);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setGravity(Gravity.CENTER_HORIZONTAL);
        ImageView logo = new ImageView(activity);
        logo.setImageDrawable(
                activity.getApplicationInfo().loadIcon(activity.getPackageManager()));
        column.addView(logo, new LinearLayout.LayoutParams(dp(96), dp(96)));
        TextView title =
                AllTabsView.text(activity, activity.getString(R.string.lb_lock_title), 20);
        title.setTypeface(null, Typeface.BOLD);
        title.setGravity(Gravity.CENTER);
        title.setPadding(dp(24), dp(16), dp(24), dp(16));
        column.addView(title);
        mUnlock = new Button(activity);
        mUnlock.setText(R.string.lb_unlock);
        mUnlock.setOnClickListener(v -> unlock.onResult(activity));
        column.addView(
                mUnlock,
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        mRoot.setOnKeyListener(
                (view, code, event) -> {
                    if (!presses(code)) return false;
                    if (event.getAction() == KeyEvent.ACTION_UP) mUnlock.performClick();
                    return true;
                });
        // In a small window, or with large text, it scrolls; the system's bars cover none of it.
        ScrollView scroll = new ScrollView(activity);
        scroll.setFillViewport(true);
        FrameLayout middle = new FrameLayout(activity);
        middle.addView(
                column,
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        Gravity.CENTER));
        scroll.addView(middle);
        mRoot.addView(
                scroll,
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        ViewCompat.setOnApplyWindowInsetsListener(
                mRoot,
                (view, insets) -> {
                    Insets bars =
                            insets.getInsets(
                                    WindowInsetsCompat.Type.systemBars()
                                            | WindowInsetsCompat.Type.displayCutout());
                    view.setPadding(bars.left, bars.top, bars.right, bars.bottom);
                    return insets;
                });
        decor.addView(
                mRoot,
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        mRoot.requestApplyInsets();

        mCallback = assumeNonNull(window.getCallback());
        mInput = new Input(mCallback);
        window.setCallback(mInput);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            OnBackInvokedCallback back = this::leave;
            activity.getOnBackInvokedDispatcher()
                    .registerOnBackInvokedCallback(
                            OnBackInvokedDispatcher.PRIORITY_OVERLAY, back);
            mBack = back;
        }
        keepOnTop();
    }

    /** Whether {@code key} presses the button that has the focus. */
    private static boolean presses(int key) {
        return key == KeyEvent.KEYCODE_ENTER
                || key == KeyEvent.KEYCODE_NUMPAD_ENTER
                || key == KeyEvent.KEYCODE_SPACE
                || key == KeyEvent.KEYCODE_DPAD_CENTER;
    }

    /** Over what the activity added since, which is out of reach too. */
    void keepOnTop() {
        ViewGroup decor = (ViewGroup) mActivity.getWindow().getDecorView();
        if (decor.getChildAt(decor.getChildCount() - 1) != mRoot) mRoot.bringToFront();
        for (int i = 0; i < decor.getChildCount(); i++) {
            View view = decor.getChildAt(i);
            if (view == mRoot || mAccessibility.containsKey(view)) continue;
            mAccessibility.put(view, view.getImportantForAccessibility());
            view.setImportantForAccessibility(
                    View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
            if (view instanceof ViewGroup group) {
                mFocusability.put(group, group.getDescendantFocusability());
                group.setDescendantFocusability(ViewGroup.FOCUS_BLOCK_DESCENDANTS);
            }
        }
        if (!mRoot.hasFocus()) {
            View focused = decor.findFocus();
            if (focused != null) focused.clearFocus();
            // With a keyboard in use, Unlock; a finger on the screen leaves buttons without focus.
            if (!mUnlock.requestFocus()) mRoot.requestFocus();
        }
    }

    void hide() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && mBack instanceof OnBackInvokedCallback back) {
            mActivity.getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(back);
            mBack = null;
        }
        Window window = mActivity.getWindow();
        // Unless another took its place meanwhile, which calls ours and then goes on to theirs.
        if (window.getCallback() == mInput) window.setCallback(mCallback);
        for (Map.Entry<View, Integer> view : mAccessibility.entrySet()) {
            view.getKey().setImportantForAccessibility(view.getValue());
        }
        for (Map.Entry<ViewGroup, Integer> group : mFocusability.entrySet()) {
            group.getKey().setDescendantFocusability(group.getValue());
        }
        ((ViewGroup) window.getDecorView()).removeView(mRoot);
        if (mFocused != null && mFocused.isAttachedToWindow()) mFocused.requestFocus();
    }

    /**
     * Back on the lock screen leaves the app, as Home does. One opened in another app's task (a
     * Custom Tab) goes back to that app instead, which would otherwise leave with it.
     */
    private void leave() {
        if (inOwnTask()) {
            mActivity.moveTaskToBack(/* nonRoot= */ true);
        } else {
            mActivity.finish();
        }
    }

    private boolean inOwnTask() {
        if (mActivity.isTaskRoot()) return true;
        ActivityManager manager =
                (ActivityManager) mActivity.getSystemService(Context.ACTIVITY_SERVICE);
        // The app's own tasks: those one of its activities began.
        for (ActivityManager.AppTask task : manager.getAppTasks()) {
            if (task.getTaskInfo().taskId == mActivity.getTaskId()) return true;
        }
        return false;
    }

    /**
     * The window's callback while covered: input goes to the cover alone, the rest to the one it
     * had. A class with that one in a field, since Chromium's ApplicationStatus looks for its own
     * callback there.
     */
    private final class Input implements Window.Callback {
        private final Window.Callback mUnder;

        Input(Window.Callback under) {
            mUnder = under;
        }

        /** Not once it is gone, though another callback that took its place may still call it. */
        private boolean covered() {
            return mRoot.getParent() != null;
        }

        @Override
        public boolean dispatchKeyEvent(KeyEvent event) {
            if (!covered()) return mUnder.dispatchKeyEvent(event);
            if (event.getKeyCode() == KeyEvent.KEYCODE_BACK) {
                if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) leave();
                return true;
            }
            // Not taken, Tab and the arrows move the focus, which stays on the cover.
            return mRoot.dispatchKeyEvent(event);
        }

        @Override
        public boolean dispatchKeyShortcutEvent(KeyEvent event) {
            return covered() || mUnder.dispatchKeyShortcutEvent(event);
        }

        @Override
        public boolean dispatchTouchEvent(MotionEvent event) {
            if (!covered()) return mUnder.dispatchTouchEvent(event);
            mRoot.dispatchTouchEvent(event);
            return true;
        }

        @Override
        public boolean dispatchTrackballEvent(MotionEvent event) {
            if (!covered()) return mUnder.dispatchTrackballEvent(event);
            mRoot.dispatchTrackballEvent(event);
            return true;
        }

        // The mouse's clicks and wheel too.
        @Override
        public boolean dispatchGenericMotionEvent(MotionEvent event) {
            if (!covered()) return mUnder.dispatchGenericMotionEvent(event);
            mRoot.dispatchGenericMotionEvent(event);
            return true;
        }

        @Override
        public boolean dispatchPopulateAccessibilityEvent(AccessibilityEvent event) {
            return mUnder.dispatchPopulateAccessibilityEvent(event);
        }

        @Override
        public @Nullable View onCreatePanelView(int featureId) {
            return mUnder.onCreatePanelView(featureId);
        }

        @Override
        public boolean onCreatePanelMenu(int featureId, Menu menu) {
            return mUnder.onCreatePanelMenu(featureId, menu);
        }

        @Override
        public boolean onPreparePanel(int featureId, @Nullable View view, Menu menu) {
            return mUnder.onPreparePanel(featureId, view, menu);
        }

        @Override
        public boolean onMenuOpened(int featureId, Menu menu) {
            return !covered() && mUnder.onMenuOpened(featureId, menu);
        }

        @Override
        public boolean onMenuItemSelected(int featureId, MenuItem item) {
            return !covered() && mUnder.onMenuItemSelected(featureId, item);
        }

        @Override
        public void onWindowAttributesChanged(WindowManager.LayoutParams attributes) {
            mUnder.onWindowAttributesChanged(attributes);
        }

        @Override
        public void onContentChanged() {
            mUnder.onContentChanged();
        }

        @Override
        public void onWindowFocusChanged(boolean hasFocus) {
            if (covered() && !hasFocus) mWindowOpened.run();
            mUnder.onWindowFocusChanged(hasFocus);
        }

        @Override
        public void onAttachedToWindow() {
            mUnder.onAttachedToWindow();
        }

        @Override
        public void onDetachedFromWindow() {
            mUnder.onDetachedFromWindow();
        }

        @Override
        public void onPanelClosed(int featureId, Menu menu) {
            mUnder.onPanelClosed(featureId, menu);
        }

        @Override
        public boolean onSearchRequested() {
            return !covered() && mUnder.onSearchRequested();
        }

        @Override
        public boolean onSearchRequested(SearchEvent event) {
            return !covered() && mUnder.onSearchRequested(event);
        }

        @Override
        public @Nullable ActionMode onWindowStartingActionMode(ActionMode.Callback callback) {
            return mUnder.onWindowStartingActionMode(callback);
        }

        @Override
        public @Nullable ActionMode onWindowStartingActionMode(
                ActionMode.Callback callback, int type) {
            return mUnder.onWindowStartingActionMode(callback, type);
        }

        @Override
        public void onActionModeStarted(ActionMode mode) {
            mUnder.onActionModeStarted(mode);
        }

        @Override
        public void onActionModeFinished(ActionMode mode) {
            mUnder.onActionModeFinished(mode);
        }

        // They would name what the activity has open.
        @Override
        public void onProvideKeyboardShortcuts(
                List<KeyboardShortcutGroup> data, @Nullable Menu menu, int deviceId) {
            if (!covered()) mUnder.onProvideKeyboardShortcuts(data, menu, deviceId);
        }

        @Override
        public void onPointerCaptureChanged(boolean hasCapture) {
            mUnder.onPointerCaptureChanged(hasCapture);
        }
    }

    private int dp(int value) {
        return Math.round(value * mActivity.getResources().getDisplayMetrics().density);
    }

    FrameLayout viewForTesting() {
        return mRoot;
    }

    Button unlockForTesting() {
        return mUnlock;
    }
}
