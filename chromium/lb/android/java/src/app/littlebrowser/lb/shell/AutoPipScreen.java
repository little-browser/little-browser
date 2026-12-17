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
import org.chromium.chrome.browser.profiles.Profile;

import app.littlebrowser.lb.media.AutoPip;

import java.util.Map;
import java.util.WeakHashMap;

/**
 * First run's auto-PiP question on Android (docs/ux.md §12; auto-PiP is docs/design.md §7.10): a
 * full screen over the window, "Pop out playing videos when you switch away?", On or Off with the
 * profile's setting chosen (On, Chromium's default, whose Ask counts as Allow). It can't
 * be skipped: Use this, its only button, sets the choice, and so does Back. Asked once per profile
 * (lb.auto_pip_asked, as the desktop's, by lb-core's setting_question rule: on a new profile, or on
 * the first window after the update that brought it), between the auto-archive and password
 * manager questions, and recorded as asked only once answered: a window that goes first
 * (recreated, or the app ended) leaves it to be asked again. One window asks a profile at a time. {@code
 * done} runs once it is answered, or at once when it isn't asked.
 */
@NullMarked
final class AutoPipScreen {
    /** The choices' labels: on, then off. */
    static final int[] CHOICES = {R.string.lb_auto_pip_on, R.string.lb_auto_pip_off};

    private final Activity mActivity;
    private final Profile mProfile;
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

    // The screen asking each profile now, in any window: the question is the profile's.
    private static final Map<Profile, AutoPipScreen> sAsking = new WeakHashMap<>();

    /**
     * Asks over {@code activity} unless {@code profile} was asked before, or another window is
     * asking it; returns the screen shown, or null.
     */
    static @Nullable AutoPipScreen maybeShow(Activity activity, Profile profile, Runnable done) {
        if (!AutoPip.shouldAsk(profile) || sAsking.containsKey(profile)) {
            done.run();
            return null;
        }
        AutoPipScreen screen = new AutoPipScreen(activity, profile, done);
        screen.show();
        return screen;
    }

    AutoPipScreen(Activity activity, Profile profile, Runnable done) {
        mActivity = activity;
        mProfile = profile;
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

        TextView title = AllTabsView.text(context, context.getString(R.string.lb_auto_pip_title), 24);
        title.setTypeface(null, Typeface.BOLD);
        column.addView(title);
        TextView intro =
                AllTabsView.text(context, context.getString(R.string.lb_auto_pip_intro), 15);
        intro.setAlpha(0.8f);
        intro.setPadding(0, dp(8), 0, dp(16));
        column.addView(intro);

        mChoices = new RadioGroup(context);
        // Choice 0 is on, 1 off.
        int setting = AutoPip.isOn(profile) ? 0 : 1;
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
        sAsking.put(mProfile, this);
    }

    /** Use this: the chosen value becomes the setting, and the question is answered. */
    void use() {
        View checked = mChoices.findViewById(mChoices.getCheckedRadioButtonId());
        if (checked != null && checked.getTag() instanceof Integer value) {
            AutoPip.setOn(mProfile, value == 0);
        }
        AutoPip.markAsked(mProfile);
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
        if (sAsking.get(mProfile) == this) sAsking.remove(mProfile);
        mBack.remove();
        ViewGroup parent = (ViewGroup) mRoot.getParent();
        if (parent != null) parent.removeView(mRoot);
        mDone.run();
    }

    /** The window is going before it was answered: it closes without asking the next. */
    void abandon() {
        if (!mShown) return;
        mShown = false;
        if (sAsking.get(mProfile) == this) sAsking.remove(mProfile);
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
