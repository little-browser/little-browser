// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.content.res.TypedArray;
import android.graphics.Color;
import android.graphics.Typeface;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.RadioButton;
import android.widget.RadioGroup;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.activity.ComponentActivity;
import androidx.activity.OnBackPressedCallback;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.spaces.ArchiveStore;

/**
 * First run's auto-archive question on Android (docs/ux.md §12; auto-archive is §6): a full
 * screen over the window, "Tidy up unused tabs?", with the four choices and the setting's value
 * chosen. It can't be skipped: Use this, its only button, sets the choice, and so does Back.
 * Asked once per browser (lb.auto_archive_asked, as the desktop's, by lb-core's
 * setting_question rule: on the first run, or on the first window after the update that brought
 * it), between the search engine and password manager questions, and recorded as asked only once
 * answered: a window that goes first (recreated, or the app ended) leaves it to be asked again.
 * One window asks at a time. {@code done} runs once it is answered, or at once when it isn't
 * asked.
 */
@NullMarked
final class AutoArchiveScreen {
    /** The choices' labels, in the setting's order (ArchiveStore.DAY to NEVER). */
    static final int[] CHOICES = {
        R.string.lb_archive_day,
        R.string.lb_archive_week,
        R.string.lb_archive_month,
        R.string.lb_archive_never
    };

    private final Activity mActivity;
    private final Runnable mDone;
    private final FrameLayout mRoot;
    private final RadioGroup mChoices;
    private final OnBackPressedCallback mBack =
            new OnBackPressedCallback(true) {
                @Override
                public void handleOnBackPressed() {
                    use();
                }
            };
    private boolean mShown;

    // The screen asking now, in any window.
    private static @Nullable AutoArchiveScreen sAsking;

    /**
     * Asks over {@code activity} unless it was asked before, or another window is asking it;
     * returns the screen shown, or null.
     */
    static @Nullable AutoArchiveScreen maybeShow(Activity activity, Runnable done) {
        if (!ArchiveStore.shouldAsk() || sAsking != null) {
            done.run();
            return null;
        }
        AutoArchiveScreen screen = new AutoArchiveScreen(activity, done);
        screen.show();
        return screen;
    }

    AutoArchiveScreen(Activity activity, Runnable done) {
        mActivity = activity;
        mDone = done;
        Context context = activity;
        mRoot = new FrameLayout(context);
        mRoot.setBackgroundColor(themeColor(context, android.R.attr.colorBackground));
        mRoot.setClickable(true);
        ScrollView scroll = new ScrollView(context);
        LinearLayout column = new LinearLayout(context);
        column.setOrientation(LinearLayout.VERTICAL);
        int pad = dp(24);
        column.setPadding(pad, dp(48), pad, pad);
        scroll.addView(column);
        mRoot.addView(scroll, match());

        TextView title = AllTabsView.text(context, context.getString(R.string.lb_auto_archive_title), 24);
        title.setTypeface(null, Typeface.BOLD);
        column.addView(title);
        TextView intro =
                AllTabsView.text(context, context.getString(R.string.lb_auto_archive_intro), 15);
        intro.setAlpha(0.8f);
        intro.setPadding(0, dp(8), 0, dp(16));
        column.addView(intro);

        mChoices = new RadioGroup(context);
        int setting = ArchiveStore.setting();
        for (int i = 0; i < CHOICES.length; i++) {
            RadioButton choice = new RadioButton(context);
            choice.setId(View.generateViewId());
            choice.setText(CHOICES[i]);
            choice.setTag(i);
            choice.setTextSize(17);
            choice.setPadding(dp(8), dp(10), 0, dp(10));
            mChoices.addView(choice);
            if (i == setting) mChoices.check(choice.getId());
        }
        column.addView(mChoices);

        LinearLayout buttons = new LinearLayout(context);
        buttons.setOrientation(LinearLayout.HORIZONTAL);
        buttons.setGravity(Gravity.END);
        Button use = new Button(context);
        use.setText(R.string.lb_use_this);
        use.setOnClickListener(v -> use());
        buttons.addView(use);
        LinearLayout.LayoutParams buttonsParams =
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        buttonsParams.topMargin = dp(16);
        column.addView(buttons, buttonsParams);
    }

    void show() {
        if (mShown) return;
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        content.addView(mRoot, match());
        if (mActivity instanceof ComponentActivity) {
            ((ComponentActivity) mActivity).getOnBackPressedDispatcher().addCallback(mBack);
        }
        mShown = true;
        sAsking = this;
    }

    /** Use this: the chosen value becomes the setting, and the question is answered. */
    void use() {
        View checked = mChoices.findViewById(mChoices.getCheckedRadioButtonId());
        if (checked != null && checked.getTag() instanceof Integer value) {
            ArchiveStore.setSetting(value);
        }
        ArchiveStore.markAsked();
        dismiss();
    }

    /** Picks choice {@code index}, as a tap does. */
    void chooseForTesting(int index) {
        mChoices.check(mChoices.getChildAt(index).getId());
    }

    /** Answered: the screen closes and the next question comes. */
    void dismiss() {
        if (!mShown) return;
        mShown = false;
        if (sAsking == this) sAsking = null;
        mBack.remove();
        ViewGroup parent = (ViewGroup) mRoot.getParent();
        if (parent != null) parent.removeView(mRoot);
        mDone.run();
    }

    /** The window is going before it was answered: it closes without asking the next. */
    void abandon() {
        if (!mShown) return;
        mShown = false;
        if (sAsking == this) sAsking = null;
        mBack.remove();
        ViewGroup parent = (ViewGroup) mRoot.getParent();
        if (parent != null) parent.removeView(mRoot);
    }

    boolean isShown() {
        return mShown;
    }

    FrameLayout viewForTesting() {
        return mRoot;
    }

    private int dp(int value) {
        return Math.round(value * mActivity.getResources().getDisplayMetrics().density);
    }

    private static FrameLayout.LayoutParams match() {
        return new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
    }

    private static int themeColor(Context context, int attr) {
        TypedArray array = context.obtainStyledAttributes(new int[] {attr});
        int color = array.getColor(0, Color.WHITE);
        array.recycle();
        return color;
    }
}
