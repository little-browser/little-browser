// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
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

/**
 * A first-run question about a setting (docs/ux.md §12): a full screen over the window with a title,
 * what it is about, and the choices, the setting's value chosen. It can't be skipped: Use this, its
 * only button, takes the choice shown, and so does Back. The next question comes once it is
 * answered; a window that goes before (recreated, or the app ended) leaves it to be asked again.
 */
@NullMarked
abstract class QuestionScreen {
    final Activity mActivity;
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

    /**
     * {@code title}, {@code intro} and {@code choices} are strings, {@code chosen} the index of the
     * one that is the setting now; {@code done} runs once it is answered.
     */
    QuestionScreen(
            Activity activity, int title, int intro, int[] choices, int chosen, Runnable done) {
        mActivity = activity;
        mDone = done;
        mRoot = new FrameLayout(activity);
        mRoot.setBackgroundColor(backgroundColor());
        mRoot.setClickable(true);
        ScrollView scroll = new ScrollView(activity);
        LinearLayout column = new LinearLayout(activity);
        column.setOrientation(LinearLayout.VERTICAL);
        int pad = dp(24);
        column.setPadding(pad, dp(48), pad, pad);
        scroll.addView(column);
        mRoot.addView(scroll, match());

        TextView heading = AllTabsView.text(activity, activity.getString(title), 24);
        heading.setTypeface(null, Typeface.BOLD);
        column.addView(heading);
        TextView about = AllTabsView.text(activity, activity.getString(intro), 15);
        about.setAlpha(0.8f);
        about.setPadding(0, dp(8), 0, dp(16));
        column.addView(about);

        mChoices = new RadioGroup(activity);
        for (int i = 0; i < choices.length; i++) {
            RadioButton choice = new RadioButton(activity);
            choice.setId(View.generateViewId());
            choice.setText(choices[i]);
            choice.setTextSize(17);
            choice.setPadding(dp(8), dp(10), 0, dp(10));
            mChoices.addView(choice);
            if (i == chosen) mChoices.check(choice.getId());
        }
        column.addView(mChoices);

        LinearLayout buttons = new LinearLayout(activity);
        buttons.setOrientation(LinearLayout.HORIZONTAL);
        buttons.setGravity(Gravity.END);
        Button use = new Button(activity);
        use.setText(R.string.lb_use_this);
        use.setOnClickListener(v -> use());
        buttons.addView(use);
        LinearLayout.LayoutParams buttonsParams =
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        buttonsParams.topMargin = dp(16);
        column.addView(buttons, buttonsParams);
    }

    /** Choice {@code index} is taken (-1: none was chosen); {@link #dismiss} once it is set. */
    abstract void onUse(int index);

    /** It shows now, or no longer: one window asks at a time. */
    abstract void onAsking(boolean asking);

    void show() {
        if (mShown) return;
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        content.addView(mRoot, match());
        if (mActivity instanceof ComponentActivity) {
            ((ComponentActivity) mActivity).getOnBackPressedDispatcher().addCallback(mBack);
        }
        mShown = true;
        onAsking(true);
    }

    /** Use this. */
    final void use() {
        onUse(mChoices.indexOfChild(mChoices.findViewById(mChoices.getCheckedRadioButtonId())));
    }

    /** Picks choice {@code index}, as a tap does. */
    void chooseForTesting(int index) {
        mChoices.check(mChoices.getChildAt(index).getId());
    }

    /** Answered: the screen closes and the next question comes. */
    void dismiss() {
        if (!mShown) return;
        abandon();
        mDone.run();
    }

    /** The window is going before it was answered: it closes without asking the next. */
    void abandon() {
        if (!mShown) return;
        mShown = false;
        onAsking(false);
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

    private int backgroundColor() {
        TypedArray array =
                mActivity.obtainStyledAttributes(new int[] {android.R.attr.colorBackground});
        int color = array.getColor(0, Color.WHITE);
        array.recycle();
        return color;
    }
}
