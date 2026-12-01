// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.res.ColorStateList;
import android.content.res.TypedArray;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

/**
 * The tablet sidebar's toolbar (docs/ux.md §2 and §10, Tablets): the title row, the sidebar toggle
 * (Chromium's collapse button, moved in), back, forward, reload (stop while loading) and the menu
 * at its end; and the address row under it: the site's info icon, a warning ("Not secure" or
 * "Dangerous") for a page the address bar would warn about, and the address as Chromium's bar
 * shows it, the domain alone for a web page. Chromium's own toolbar is folded away above the page
 * (android/patches/sidebar-toolbar.patch) and shows only while the address is typed in, which a
 * tap on the address starts, or while Find is open.
 */
@NullMarked
final class SidebarRows {
    // The shown page's security (LbPhoneShell.SidebarToolbar's).
    static final int SECURITY_OK = LbPhoneShell.SidebarToolbar.SECURITY_OK;
    static final int NOT_SECURE = LbPhoneShell.SidebarToolbar.NOT_SECURE;
    static final int DANGEROUS = LbPhoneShell.SidebarToolbar.DANGEROUS;

    /** The colour of a "Dangerous" warning: Chromium's. */
    private static final int DANGEROUS_COLOR = 0xFFD93025;

    /** On Chromium's dark incognito rail: light icons and text, and a light pill. */
    static final int INCOGNITO_FOREGROUND = 0xDEFFFFFF;

    private static final int INCOGNITO_HINT = 0x99FFFFFF;
    private static final int PILL = 0x14000000;
    private static final int INCOGNITO_PILL = 0x26FFFFFF;

    private final Activity mActivity;
    private final LinearLayout mTitleRow;
    private final LinearLayout mAddressRow;
    private final ImageButton mBack;
    private final ImageButton mForward;
    private final ImageButton mReload;
    private final ImageButton mInfo;
    private final TextView mWarning;
    private final TextView mAddress;
    private final GradientDrawable mPill;
    private final ImageButton[] mButtons;
    private final ColorStateList mIconColor;
    private final ColorStateList mTextColor;
    private final @Nullable ColorStateList mHintColor;
    private boolean mLoading;
    private int mSecurity = SECURITY_OK;
    private boolean mIncognito;

    SidebarRows(Activity activity) {
        mActivity = activity;
        mTitleRow = new LinearLayout(activity);
        mTitleRow.setOrientation(LinearLayout.HORIZONTAL);
        mTitleRow.setGravity(Gravity.CENTER_VERTICAL);
        mBack = button(R.drawable.lb_back, R.string.lb_back, v -> act(LbPhoneShell::goBack));
        mForward =
                button(
                        R.drawable.lb_forward,
                        R.string.lb_forward,
                        v -> act(LbPhoneShell::goForward));
        mReload =
                button(
                        R.drawable.lb_reload,
                        R.string.lb_reload,
                        v -> act(LbPhoneShell::reloadOrStop));
        ImageButton menu =
                button(R.drawable.lb_more, R.string.lb_menu, v -> act(s -> s.showMenu(v)));
        mTitleRow.addView(mBack, square());
        mTitleRow.addView(mForward, square());
        mTitleRow.addView(mReload, square());
        mTitleRow.addView(
                new View(activity), new LinearLayout.LayoutParams(0, 1, /* weight= */ 1));
        mTitleRow.addView(menu, square());

        mAddressRow = new LinearLayout(activity);
        mAddressRow.setOrientation(LinearLayout.HORIZONTAL);
        mAddressRow.setGravity(Gravity.CENTER_VERTICAL);
        mPill = new GradientDrawable();
        mPill.setCornerRadius(dp(10));
        mPill.setColor(PILL);
        mAddressRow.setBackground(mPill);
        mInfo =
                button(
                        R.drawable.lb_site_info,
                        R.string.lb_site_info,
                        v -> act(LbPhoneShell::showPageInfo));
        mAddressRow.addView(mInfo, square());
        mWarning = new TextView(activity);
        mWarning.setSingleLine(true);
        mWarning.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        mWarning.setGravity(Gravity.CENTER_VERTICAL);
        mWarning.setPadding(0, 0, dp(8), 0);
        mWarning.setVisibility(View.GONE);
        mWarning.setOnClickListener(v -> act(LbPhoneShell::showPageInfo));
        mAddressRow.addView(
                mWarning,
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.MATCH_PARENT));
        mAddress = new TextView(activity);
        mAddress.setSingleLine(true);
        mAddress.setEllipsize(TextUtils.TruncateAt.END);
        mAddress.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        mAddress.setHint(R.string.lb_address_hint);
        mAddress.setGravity(Gravity.CENTER_VERTICAL);
        mAddress.setPadding(0, 0, dp(8), 0);
        mAddress.setOnClickListener(v -> act(LbPhoneShell::focusAddress));
        mAddressRow.addView(
                mAddress,
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1));
        mAddressRow.setOnClickListener(v -> act(LbPhoneShell::focusAddress));
        mButtons = new ImageButton[] {mBack, mForward, mReload, menu, mInfo};
        mIconColor = themeColor(activity, android.R.attr.colorControlNormal);
        mTextColor = mAddress.getTextColors();
        mHintColor = mAddress.getHintTextColors();
    }

    private static ColorStateList themeColor(Activity activity, int attr) {
        TypedArray values = activity.obtainStyledAttributes(new int[] {attr});
        ColorStateList color = values.getColorStateList(0);
        values.recycle();
        return color != null ? color : ColorStateList.valueOf(0x8A000000);
    }

    /**
     * Whether incognito tabs are shown, on Chromium's dark incognito rail: the rows' icons and
     * text are light there, and the theme's again with regular tabs.
     */
    void setIncognito(boolean incognito) {
        if (mIncognito == incognito) return;
        mIncognito = incognito;
        ColorStateList icon =
                incognito ? ColorStateList.valueOf(INCOGNITO_FOREGROUND) : mIconColor;
        for (ImageButton button : mButtons) button.setImageTintList(icon);
        if (mSecurity == DANGEROUS) mInfo.setColorFilter(DANGEROUS_COLOR);
        mAddress.setTextColor(
                incognito ? ColorStateList.valueOf(INCOGNITO_FOREGROUND) : mTextColor);
        if (incognito) {
            mAddress.setHintTextColor(INCOGNITO_HINT);
        } else if (mHintColor != null) {
            mAddress.setHintTextColor(mHintColor);
        }
        if (mSecurity != DANGEROUS) mWarning.setTextColor(mAddress.getCurrentTextColor());
        mPill.setColor(incognito ? INCOGNITO_PILL : PILL);
    }

    /** The title row, which takes Chromium's collapse button as its first button. */
    LinearLayout titleRow() {
        return mTitleRow;
    }

    LinearLayout addressRow() {
        return mAddressRow;
    }

    /**
     * Shows the shown tab's state: what back and forward can do, whether it loads, its address as
     * Chromium's bar shows it (nothing for a new tab, which shows the hint) and its {@code
     * security} ({@link #SECURITY_OK}, {@link #NOT_SECURE} or {@link #DANGEROUS}).
     */
    void show(
            boolean canGoBack,
            boolean canGoForward,
            boolean loading,
            CharSequence address,
            int security) {
        mBack.setEnabled(canGoBack);
        mBack.setAlpha(canGoBack ? 1f : 0.38f);
        mForward.setEnabled(canGoForward);
        mForward.setAlpha(canGoForward ? 1f : 0.38f);
        if (loading != mLoading) {
            mLoading = loading;
            mReload.setImageResource(loading ? R.drawable.lb_stop : R.drawable.lb_reload);
            String label = mActivity.getString(loading ? R.string.lb_stop : R.string.lb_reload);
            mReload.setContentDescription(label);
            mReload.setTooltipText(label);
        }
        if (security != mSecurity) {
            mSecurity = security;
            boolean warns = security == NOT_SECURE || security == DANGEROUS;
            mInfo.setImageResource(warns ? R.drawable.lb_warning : R.drawable.lb_site_info);
            mWarning.setVisibility(warns ? View.VISIBLE : View.GONE);
            mWarning.setText(
                    security == DANGEROUS ? R.string.lb_dangerous : R.string.lb_not_secure);
            int color = security == DANGEROUS ? DANGEROUS_COLOR : mAddress.getCurrentTextColor();
            mWarning.setTextColor(color);
            if (security == DANGEROUS) {
                mInfo.setColorFilter(DANGEROUS_COLOR);
            } else {
                mInfo.clearColorFilter();
            }
        }
        mAddress.setText(address);
    }

    private interface Action {
        void run(LbPhoneShell shell);
    }

    private void act(Action action) {
        LbPhoneShell shell = LbPhoneShell.forActivity(mActivity);
        if (shell != null) action.run(shell);
    }

    private ImageButton button(int icon, int label, View.OnClickListener click) {
        ImageButton button = new ImageButton(mActivity);
        button.setImageResource(icon);
        TypedValue ripple = new TypedValue();
        mActivity
                .getTheme()
                .resolveAttribute(android.R.attr.selectableItemBackgroundBorderless, ripple, true);
        button.setBackgroundResource(ripple.resourceId);
        button.setContentDescription(mActivity.getString(label));
        button.setTooltipText(mActivity.getString(label));
        button.setOnClickListener(click);
        return button;
    }

    private LinearLayout.LayoutParams square() {
        return new LinearLayout.LayoutParams(dp(40), dp(40));
    }

    private int dp(int value) {
        return Math.round(value * mActivity.getResources().getDisplayMetrics().density);
    }

    @Nullable String addressForTesting() {
        return mAddress.getText().toString();
    }

    /** The warning before the address, or null with none. */
    @Nullable String warningForTesting() {
        return mWarning.getVisibility() == View.VISIBLE ? mWarning.getText().toString() : null;
    }

    int addressColorForTesting() {
        return mAddress.getCurrentTextColor();
    }

    @Nullable CharSequence reloadTooltipForTesting() {
        return mReload.getTooltipText();
    }

    boolean backEnabledForTesting() {
        return mBack.isEnabled();
    }

    boolean forwardEnabledForTesting() {
        return mForward.isEnabled();
    }
}
