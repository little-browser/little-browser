// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.Menu;
import android.view.View;
import android.view.ViewGroup;
import android.widget.HorizontalScrollView;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.TextView;

import androidx.constraintlayout.widget.ConstraintLayout;
import androidx.core.graphics.ColorUtils;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.recyclerview.widget.RecyclerView;

import org.chromium.base.ContextUtils;
import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.List;

/**
 * The tablet sidebar (docs/ux.md §2 and §10, Tablets), laid out as the desktop's on Chromium's
 * vertical tab rail, top to bottom: the title row and the address row (SidebarRows), the shown
 * space's icon and name, which opens the spaces sheet; "Pinned" and the pinned tabs, then the
 * divider, always there, "Tabs" and today's tabs, which scroll; and the footer at the bottom, every space's icon centred, the shown
 * one on its colour, each switching to its space, and ＋ in the corner, whose menu has New space, then New
 * tab and New tab group. Chromium's rail calls {@link #decorate} when it is made, {@link #fit}
 * after each of its own layouts and {@link #railRepainted} when it paints itself, for the sidebar
 * to tint Chromium's colour with the shown space's, but for incognito tabs
 * (android/patches/vertical-tabs-sidebar.patch); the shell shows the spaces and the shown tab in
 * it.
 */
@NullMarked
public final class SidebarSpaces {
    private final Activity mActivity;
    private final ViewGroup mRail;
    // Chromium's colour for the rail, which the shown space tints, and that tint.
    private int mRailColor;
    private int mTint;
    private boolean mTinted;
    private boolean mIncognito;
    // The colour the rail has: Chromium's, tinted.
    private int mColor;
    private boolean mPainting;
    private final View mCollapseButton;
    private final SidebarRows mRows;
    private final LinearLayout mHeaderRows;
    private final TextView mHeader;
    private final LinearLayout mDots;
    private final HorizontalScrollView mScroller;
    private final TextView mPinnedHeading;
    private final TextView mTabsHeading;
    private final View mPinnedSeparator;
    private final View mHeaderSpacer;
    private final View mSearchButton;
    private final View mNewTabButton;
    private final LinearLayout mFooter;
    private @Nullable WindowInsetsCompat mInsetsForTesting;
    private final ImageButton mAdd;
    private final ColorStateList mHeaderColor;
    private final ColorStateList mHeadingColor;
    private final @Nullable ColorStateList mAddColor;

    /**
     * Lays the desktop's sidebar out in a vertical tab rail: {@code header} and {@code footer} are
     * its rows of buttons, {@code collapseButton} the sidebar toggle the title row starts with;
     * {@code headerSpacer}, {@code searchButton} and {@code newTabButton} are Chromium's, which the
     * sidebar has no use for (＋ takes the new tab button's place); "Pinned" ends the header,
     * above the pinned tabs, and "Tabs" goes between {@code pinnedSeparator}, which always shows,
     * and {@code tabList}, which runs down to the footer.
     */
    public static void decorate(
            ViewGroup rail,
            LinearLayout header,
            LinearLayout footer,
            View collapseButton,
            View headerSpacer,
            View searchButton,
            View newTabButton,
            View pinnedSeparator,
            View tabList) {
        Activity activity = ContextUtils.activityFromContext(rail.getContext());
        if (activity == null) return;
        SidebarSpaces sidebar =
                new SidebarSpaces(
                        activity,
                        rail,
                        header,
                        footer,
                        collapseButton,
                        headerSpacer,
                        searchButton,
                        newTabButton,
                        pinnedSeparator,
                        tabList);
        // Kept on the window itself, so it goes when the window does.
        activity.getWindow().getDecorView().setTag(R.id.lb_sidebar_spaces, sidebar);
        sidebar.fit();
        // After each of the window's layouts, which a change of its insets brings too, and never
        // within one, where the footer's own request for a layout would be lost.
        rail.getViewTreeObserver().addOnGlobalLayoutListener(sidebar::fitAboveSystemBar);
        LbPhoneShell shell = LbPhoneShell.forActivity(activity);
        if (shell != null) {
            shell.updateSpaceButton();
            shell.updateSidebarToolbar();
        }
    }

    /**
     * The sidebar toggle's icon, the desktop's (docs/ux.md §10, Tablets): while the sidebar shows
     * ({@code shown}), lines then ‹, which hides it; slid in, › then lines, which keeps it shown.
     * Chromium's rail sets it on its collapse button, which the title row takes
     * (sidebar-toggle-icon.patch).
     */
    public static int toggleIcon(boolean shown) {
        return shown ? R.drawable.lb_sidebar_hide : R.drawable.lb_sidebar_keep;
    }

    /**
     * Puts the sidebar's layout back after the rail has laid out its own buttons (it does, as it
     * collapses, expands or slides in): the header a column of the sidebar's rows, the footer a
     * row, and Chromium's buttons that the sidebar replaces hidden.
     */
    public static void fit(View rail) {
        Activity activity = ContextUtils.activityFromContext(rail.getContext());
        SidebarSpaces sidebar = activity == null ? null : of(activity);
        if (sidebar != null) sidebar.fit();
    }

    private void fit() {
        // The footer at the bottom, below today's tabs, however few.
        if (mFooter.getLayoutParams() instanceof ConstraintLayout.LayoutParams footer
                && (footer.topToBottom != ConstraintLayout.LayoutParams.UNSET
                        || footer.bottomToBottom != ConstraintLayout.LayoutParams.PARENT_ID)) {
            footer.topToBottom = ConstraintLayout.LayoutParams.UNSET;
            footer.bottomToBottom = ConstraintLayout.LayoutParams.PARENT_ID;
            mFooter.setLayoutParams(footer);
        }
        mHeaderRows.setOrientation(LinearLayout.VERTICAL);
        // Chromium sizes its collapse button for its own header each time; in the title row it is
        // a square like its neighbours.
        if (!(mCollapseButton.getLayoutParams() instanceof LinearLayout.LayoutParams toggle)
                || toggle.width != dp(40)
                || toggle.height != dp(40)
                || toggle.getMarginStart() != 0
                || toggle.getMarginEnd() != 0
                || toggle.topMargin != 0
                || toggle.bottomMargin != 0) {
            mCollapseButton.setLayoutParams(toggleParams());
        }
        mHeaderSpacer.setVisibility(View.GONE);
        mSearchButton.setVisibility(View.GONE);
        mNewTabButton.setVisibility(View.GONE);
        // The divider between the sections always shows, and runs across the sidebar as the
        // desktop's does: Chromium's is a short dash in the middle of its rail.
        mPinnedSeparator.setVisibility(View.VISIBLE);
        if (mPinnedSeparator.getLayoutParams() instanceof ConstraintLayout.LayoutParams divider
                && (divider.width != ConstraintLayout.LayoutParams.MATCH_CONSTRAINT
                        || divider.getMarginStart() != dp(12)
                        || divider.getMarginEnd() != dp(12))) {
            divider.width = ConstraintLayout.LayoutParams.MATCH_CONSTRAINT;
            divider.setMarginStart(dp(12));
            divider.setMarginEnd(dp(12));
            mPinnedSeparator.setLayoutParams(divider);
        }
        mFooter.setOrientation(LinearLayout.HORIZONTAL);
        // With START, as LinearLayout keeps it: it asks for a layout for any other value.
        mFooter.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        fitAboveSystemBar();
    }

    /**
     * Keeps the footer's buttons above the system's navigation bar and the gesture zone there,
     * where a tap is the system's too: by as much as the rail runs down under them.
     */
    private void fitAboveSystemBar() {
        int[] at = new int[2];
        mRail.getLocationInWindow(at);
        int below = mRail.getRootView().getHeight() - (at[1] + mRail.getHeight());
        WindowInsetsCompat insets =
                mInsetsForTesting != null
                        ? mInsetsForTesting
                        : ViewCompat.getRootWindowInsets(mRail);
        int bottom = overlap(bottomInset(insets), below);
        if (mFooter.getPaddingBottom() == bottom) return;
        mFooter.setPadding(
                mFooter.getPaddingLeft(),
                mFooter.getPaddingTop(),
                mFooter.getPaddingRight(),
                bottom);
    }

    /**
     * How much of an inset of {@code inset} at the window's bottom covers a view that ends
     * {@code below} above that bottom: none where Chromium already ends it above the system's bar
     * (3-button navigation, a pinned taskbar) or the keyboard.
     */
    static int overlap(int inset, int below) {
        return Math.max(0, inset - Math.max(0, below));
    }

    /** The window's bottom inset: the deeper of the system's navigation bar and gesture zone. */
    static int bottomInset(@Nullable WindowInsetsCompat insets) {
        if (insets == null) return 0;
        return insets.getInsets(
                        WindowInsetsCompat.Type.navigationBars()
                                | WindowInsetsCompat.Type.mandatorySystemGestures())
                .bottom;
    }

    void setInsetsForTesting(WindowInsetsCompat insets) {
        mInsetsForTesting = insets;
    }

    private LinearLayout.LayoutParams toggleParams() {
        return new LinearLayout.LayoutParams(dp(40), dp(40));
    }

    /**
     * Chromium painted {@code rail} {@code color} (its own colour for regular or incognito tabs):
     * the sidebar tints it again with the shown space's.
     */
    public static void railRepainted(View rail, int color) {
        Activity activity = ContextUtils.activityFromContext(rail.getContext());
        SidebarSpaces sidebar = activity == null ? null : of(activity);
        if (sidebar != null && sidebar.mRail == rail) sidebar.onRailColor(color);
    }

    private void onRailColor(int color) {
        if (mPainting) return;
        mRailColor = color;
        paint();
    }

    /** Whether incognito tabs are shown, which take Chromium's colours with no space tint. */
    void setIncognito(boolean incognito) {
        if (mIncognito == incognito) return;
        mIncognito = incognito;
        paint();
        // On Chromium's dark incognito rail, the sidebar's own text and icons are light.
        mRows.setIncognito(incognito);
        ColorStateList light = ColorStateList.valueOf(SidebarRows.INCOGNITO_FOREGROUND);
        mHeader.setTextColor(incognito ? light : mHeaderColor);
        mPinnedHeading.setTextColor(incognito ? light : mHeadingColor);
        mTabsHeading.setTextColor(incognito ? light : mHeadingColor);
        mAdd.setImageTintList(incognito ? light : mAddColor);
    }

    /** Paints the rail: Chromium's colour, tinted with the shown space's but for incognito tabs. */
    private void paint() {
        int color = mTinted && !mIncognito ? washed(mRailColor, mTint) : mRailColor;
        boolean changed = color != mColor;
        mColor = color;
        mPainting = true;
        mRail.setBackgroundColor(color);
        mPainting = false;
        // The window around the page takes it too.
        if (changed) PageFrame.colorChanged(mActivity);
    }

    /**
     * Whether a new tab's search is up (docs/ux.md §10, Tablets): the tab it makes isn't there
     * yet, so no tab row looks selected meanwhile.
     */
    void setNewTabPending(boolean pending) {
        if (pending == mNewTabPending) return;
        mNewTabPending = pending;
        // Chromium's rows bind again, the shown tab's without its selected look while pending.
        rebindRows(mRail);
    }

    /**
     * Whether the tab rows in {@code row}'s window look unselected, as they do while a new tab's
     * search is up: Chromium's row binder asks (android/patches/sidebar-new-tab-marked.patch).
     */
    public static boolean hidesSelection(View row) {
        Activity activity = ContextUtils.activityFromContext(row.getContext());
        SidebarSpaces sidebar = activity == null ? null : of(activity);
        return sidebar != null && sidebar.mNewTabPending;
    }

    private static void rebindRows(View view) {
        if (view instanceof RecyclerView list) {
            RecyclerView.Adapter<?> adapter = list.getAdapter();
            if (adapter != null) adapter.notifyItemRangeChanged(0, adapter.getItemCount());
        } else if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) rebindRows(group.getChildAt(i));
        }
    }

    private boolean mNewTabPending;

    boolean newTabPendingForTesting() {
        return mNewTabPending;
    }

    /** The sidebar of {@code activity}'s window, if it has vertical tabs. */
    static @Nullable SidebarSpaces of(Activity activity) {
        if (activity.getWindow() == null) return null;
        Object sidebar = activity.getWindow().getDecorView().getTag(R.id.lb_sidebar_spaces);
        return sidebar instanceof SidebarSpaces ? (SidebarSpaces) sidebar : null;
    }

    /** Whether it is on screen, listing the tabs beside the page. */
    boolean isShown() {
        return mRail.isShown();
    }

    private SidebarSpaces(
            Activity activity,
            ViewGroup rail,
            LinearLayout header,
            LinearLayout footer,
            View collapseButton,
            View headerSpacer,
            View searchButton,
            View newTabButton,
            View pinnedSeparator,
            View tabList) {
        mActivity = activity;
        mRail = rail;
        mRailColor =
                rail.getBackground() instanceof ColorDrawable color
                        ? color.getColor()
                        : Color.WHITE;
        mColor = mRailColor;
        mCollapseButton = collapseButton;
        mHeaderRows = header;
        mHeaderSpacer = headerSpacer;
        mSearchButton = searchButton;
        mNewTabButton = newTabButton;
        mPinnedSeparator = pinnedSeparator;
        mFooter = footer;
        Context context = activity;

        // The title row, with Chromium's sidebar toggle first; the address row under it.
        mRows = new SidebarRows(activity);
        if (collapseButton.getParent() instanceof ViewGroup parent) {
            parent.removeView(collapseButton);
        }
        mRows.titleRow().addView(collapseButton, 0, toggleParams());
        header.addView(
                mRows.titleRow(),
                0,
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout.LayoutParams address =
                new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(40));
        address.topMargin = dp(4);
        header.addView(mRows.addressRow(), 1, address);

        // The shown space.
        mHeader = new TextView(context);
        mHeader.setSingleLine(true);
        mHeader.setEllipsize(TextUtils.TruncateAt.END);
        mHeader.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        mHeader.setTypeface(null, Typeface.BOLD);
        mHeader.setGravity(Gravity.CENTER_VERTICAL);
        int pad = dp(8);
        mHeader.setPadding(pad, dp(12), pad, pad);
        mHeader.setOnClickListener(
                v -> {
                    LbPhoneShell shell = LbPhoneShell.forActivity(mActivity);
                    if (shell != null) shell.showSpacesSheet();
                });
        header.addView(
                mHeader,
                2,
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The sections' headings, shown even when a section is empty: "Pinned" ends the header,
        // above the pinned tabs; "Tabs" comes after the divider, which always shows, above
        // today's tabs, which run down to the footer.
        mPinnedHeading = heading(context, R.string.lb_pinned);
        header.addView(
                mPinnedHeading,
                3,
                new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        mTabsHeading = heading(context, R.string.lb_tabs_section);
        mTabsHeading.setId(View.generateViewId());
        pinnedSeparator.setVisibility(View.VISIBLE);
        if (rail instanceof ConstraintLayout) {
            ConstraintLayout.LayoutParams row =
                    new ConstraintLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT);
            row.startToStart = ConstraintLayout.LayoutParams.PARENT_ID;
            row.endToEnd = ConstraintLayout.LayoutParams.PARENT_ID;
            row.topToBottom = pinnedSeparator.getId();
            row.topMargin = dp(4);
            rail.addView(mTabsHeading, row);
            if (tabList.getLayoutParams() instanceof ConstraintLayout.LayoutParams list) {
                list.topToBottom = mTabsHeading.getId();
                // Today's tabs fill the room down to the footer, which stays at the bottom.
                list.height = 0;
                list.constrainedHeight = false;
                list.bottomToTop = footer.getId();
                tabList.setLayoutParams(list);
            }
        }

        // The footer: the spaces, centred in it as on the desktop (a margin as wide as ＋ on the
        // other side), then ＋ in the corner. Too many to fit, they scroll.
        mDots = new LinearLayout(context);
        mDots.setGravity(Gravity.CENTER);
        mScroller = new HorizontalScrollView(context);
        mScroller.setHorizontalScrollBarEnabled(false);
        mScroller.setFillViewport(true);
        mScroller.addView(
                mDots,
                new ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        LinearLayout.LayoutParams scrollerParams =
                new LinearLayout.LayoutParams(
                        0, ViewGroup.LayoutParams.WRAP_CONTENT, /* weight= */ 1);
        scrollerParams.setMarginStart(dp(40));
        footer.addView(mScroller, 0, scrollerParams);
        ImageButton add = new ImageButton(context);
        mAdd = add;
        add.setImageResource(R.drawable.lb_add);
        TypedValue borderless = new TypedValue();
        activity.getTheme()
                .resolveAttribute(
                        android.R.attr.selectableItemBackgroundBorderless, borderless, true);
        add.setBackgroundResource(borderless.resourceId);
        add.setContentDescription(activity.getString(R.string.lb_sidebar_add));
        add.setTooltipText(activity.getString(R.string.lb_sidebar_add));
        add.setOnClickListener(this::showAddMenu);
        footer.addView(add, new LinearLayout.LayoutParams(dp(40), dp(40)));
        mHeaderColor = mHeader.getTextColors();
        mHeadingColor = mTabsHeading.getTextColors();
        mAddColor = add.getImageTintList();
    }

    /** A section's heading, as home's on phones (AllTabsView.styleSectionHeading). */
    private TextView heading(Context context, int text) {
        TextView heading = new TextView(context);
        heading.setText(text);
        AllTabsView.styleSectionHeading(heading);
        heading.setPadding(dp(12), dp(8), dp(12), dp(4));
        return heading;
    }

    /** What ＋'s menu offers, in order: New space, then, set apart, New tab and New tab group. */
    enum AddAction {
        NEW_SPACE,
        NEW_TAB,
        NEW_TAB_GROUP
    }

    private void showAddMenu(View anchor) {
        PopupMenu menu = new PopupMenu(mActivity, anchor);
        fillAddMenu(menu.getMenu());
        menu.setOnMenuItemClickListener(
                item -> {
                    add(AddAction.values()[item.getItemId()]);
                    return true;
                });
        menu.show();
    }

    void fillAddMenu(android.view.Menu menu) {
        menu.add(0, AddAction.NEW_SPACE.ordinal(), 0, R.string.lb_new_space);
        // Among the tabs shown, so an incognito one while those are.
        menu.add(1, AddAction.NEW_TAB.ordinal(), 1, Home.newTabName(mIncognito));
        menu.add(1, AddAction.NEW_TAB_GROUP.ordinal(), 2, R.string.lb_new_tab_group);
        menu.setGroupDividerEnabled(true);
    }

    /** Carries out ＋'s choice {@code action}. */
    void add(AddAction action) {
        LbPhoneShell shell = LbPhoneShell.forActivity(mActivity);
        if (shell == null) return;
        switch (action) {
            case NEW_SPACE -> shell.showNewSpaceDialog();
            case NEW_TAB -> shell.openNewTabToType();
            case NEW_TAB_GROUP -> shell.openNewTabGroup();
        }
    }

    /** The sidebar's colour as painted, which the window around the page takes (PageFrame). */
    int color() {
        return mColor;
    }

    /** Shows the shown tab in the title and address rows (SidebarRows#show). */
    void showToolbar(
            boolean canGoBack,
            boolean canGoForward,
            boolean loading,
            CharSequence address,
            int security) {
        mRows.show(canGoBack, canGoForward, loading, address, security);
    }

    /** Shows {@code spaces}, {@code currentId} the shown one. */
    void show(List<Space> spaces, String currentId) {
        mDots.removeAllViews();
        for (Space space : spaces) {
            boolean current = space.id.equals(currentId);
            if (current) {
                mTint = SpaceStore.tint(space.hue);
                mTinted = true;
                paint();
                // The hidden sidebar's grip takes the shown space's colour.
                SidebarEdge edge = SidebarEdge.of(mActivity);
                if (edge != null) edge.setGripColor(mTint);
                mHeader.setText(headerText(space));
                mHeader.setContentDescription(
                        mActivity.getString(R.string.lb_space_button, space.name));
            }
            TextView dot = new TextView(mActivity);
            dot.setText(space.icon);
            dot.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
            dot.setGravity(Gravity.CENTER);
            dot.setContentDescription(space.name);
            if (current) {
                GradientDrawable disc = new GradientDrawable();
                disc.setShape(GradientDrawable.OVAL);
                disc.setColor(SpaceButton.withAlpha(SpaceStore.tint(space.hue), 0x55));
                dot.setBackground(disc);
            }
            final String id = space.id;
            dot.setOnClickListener(
                    v -> {
                        LbPhoneShell shell = LbPhoneShell.forActivity(mActivity);
                        if (shell != null) shell.switchTo(id);
                    });
            int size = dp(36);
            mDots.addView(dot, new LinearLayout.LayoutParams(size, size));
        }
    }

    /**
     * The sidebar's colour in a space whose colour is {@code tint}: the rail's own, washed with a
     * little of the space's, a subtle tint as on the desktop (docs/ux.md §2).
     */
    static int washed(int base, int tint) {
        return ColorUtils.compositeColors(SpaceButton.withAlpha(tint, 0x22), base | 0xff000000);
    }

    /**
     * The header: the space's icon, then its name, and for a space outside the default profile
     * the profile badge, 🔒 and the profile's name (docs/ux.md §2), as on the desktop.
     */
    static String headerText(Space space) {
        String text = space.icon + "  " + space.name;
        if (!space.profile.isEmpty() && !Profiles.DEFAULT.equals(space.profile)) {
            text += "   🔒 " + Profiles.nameOf(space.profile);
        }
        return text;
    }

    TextView headerForTesting() {
        return mHeader;
    }

    LinearLayout dotsForTesting() {
        return mDots;
    }

    TextView pinnedHeadingForTesting() {
        return mPinnedHeading;
    }

    TextView tabsHeadingForTesting() {
        return mTabsHeading;
    }

    SidebarRows rowsForTesting() {
        return mRows;
    }

    private int dp(int value) {
        return Math.round(value * mActivity.getResources().getDisplayMetrics().density);
    }
}
