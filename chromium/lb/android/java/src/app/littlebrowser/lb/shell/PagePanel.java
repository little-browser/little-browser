// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup.LayoutParams;
import android.widget.CheckBox;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetContent;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetContent.HeightMode;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetController;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetType;
import org.chromium.content_public.browser.HostZoomMap;

import java.util.ArrayList;
import java.util.List;

/**
 * The phone's page panel (docs/ux.md §10), opened by the bar's domain, its ⌃ or a drag of the bar
 * up, in place of the ⋯ menu. Over a page: a pill with back, forward, the domain, copy link and
 * reload; the Pin, Bookmark, Find and Share tiles; the page's items (Translate, Zoom, Desktop
 * site, Site settings); the tab's own items; the ad blocker's line; and a row of the browser's own
 * pages. On home only New tab, Archived tabs, Archive now (not on the incognito tabs' page),
 * Import bookmarks and that row. What it lists comes from a {@link State}; what an item does is
 * the {@link Listener}'s (the shell's).
 */
@NullMarked
final class PagePanel implements BottomSheetContent {
    /** What an item of the panel does. */
    enum Action {
        BACK,
        FORWARD,
        ADDRESS,
        COPY_LINK,
        RELOAD,
        PIN,
        BOOKMARK,
        FIND,
        SHARE,
        TRANSLATE,
        ZOOM_OUT,
        ZOOM_IN,
        ZOOM_RESET,
        DESKTOP_SITE,
        SITE_SETTINGS,
        RENAME,
        EDIT_LINK,
        USE_PAGE_AS_LINK,
        MOVE_TO_SPACE,
        SEND_TO_DEVICE,
        ADD_TO_NEW_GROUP,
        CLOSE_TAB,
        NEW_TAB,
        ARCHIVED_TABS,
        ARCHIVE_NOW,
        IMPORT_BOOKMARKS,
        INCOGNITO,
        BOOKMARKS,
        HISTORY,
        DOWNLOADS,
        SETTINGS,
    }

    /** Carries out a chosen item. */
    interface Listener {
        void onPanelAction(Action action);
    }

    /** What the panel shows: the shown page and tab, or home ({@link #onPage} false). */
    static final class State {
        boolean onPage;
        boolean incognito;

        /** The incognito tabs' page of home or an incognito new tab: no space is on screen. */
        boolean noSpace;

        String domain = "";
        /** Whether the page came over a secure connection: its domain has a lock before it. */
        boolean secure;
        boolean canGoBack;
        boolean canGoForward;
        boolean pinned;
        boolean bookmarked;
        boolean desktopSite;

        /** The page's zoom level, as Chromium's HostZoomMap has it (0: 100%). */
        double zoomLevel;

        /** Whether the page has an Ads setting (a web page), and whether ads are allowed. */
        boolean hasAdsSetting;

        boolean adsAllowed;

        /** A pinned tab's Edit Link… and Use Current Page as Link (TabNames.menuItems). */
        boolean editLink;

        boolean usePageAsLink;

        /** Whether there is a space to move the tab to. */
        boolean otherSpaces;

        /** Whether the page can be sent to another device of the sync group (Send to device). */
        boolean canSend;
    }

    // ------------------------------------------------------------------ what it lists

    /** The pill's items, over a page. */
    static List<Action> pill(State state) {
        if (!state.onPage) return List.of();
        return List.of(Action.BACK, Action.FORWARD, Action.ADDRESS, Action.COPY_LINK, Action.RELOAD);
    }

    /** The tiles, over a page. */
    static List<Action> tiles(State state) {
        if (!state.onPage) return List.of();
        return List.of(Action.PIN, Action.BOOKMARK, Action.FIND, Action.SHARE);
    }

    /** The page's items, over a page; Zoom's row has its − and + too. */
    static List<Action> pageItems(State state) {
        if (!state.onPage) return List.of();
        return List.of(
                Action.TRANSLATE, Action.ZOOM_RESET, Action.DESKTOP_SITE, Action.SITE_SETTINGS);
    }

    /**
     * The tab's own items, those of its hold menu: an incognito tab has Close Tab alone; on home,
     * which shows no tab, the space's items stand in their place: New tab, Archived tabs, Archive
     * now (not on the incognito tabs' page, where no space is on screen to tidy) and Import
     * bookmarks….
     */
    static List<Action> tabItems(State state) {
        if (!state.onPage) {
            List<Action> items = new ArrayList<>(List.of(Action.NEW_TAB, Action.ARCHIVED_TABS));
            if (!state.noSpace) items.add(Action.ARCHIVE_NOW);
            items.add(Action.IMPORT_BOOKMARKS);
            return items;
        }
        if (state.incognito) return List.of(Action.CLOSE_TAB);
        List<Action> items = new ArrayList<>();
        items.add(Action.RENAME);
        if (state.editLink) items.add(Action.EDIT_LINK);
        if (state.usePageAsLink) items.add(Action.USE_PAGE_AS_LINK);
        if (state.otherSpaces) items.add(Action.MOVE_TO_SPACE);
        if (state.canSend) items.add(Action.SEND_TO_DEVICE);
        items.add(Action.ADD_TO_NEW_GROUP);
        items.add(Action.CLOSE_TAB);
        return items;
    }

    /** Whether the ad blocker's line shows: over a web page, which has an Ads setting. */
    static boolean showsAdsLine(State state) {
        return state.onPage && state.hasAdsSetting;
    }

    /** The browser's own pages, a row of icons at the bottom, over a page and on home. */
    static List<Action> apps() {
        return List.of(
                Action.INCOGNITO,
                Action.BOOKMARKS,
                Action.HISTORY,
                Action.DOWNLOADS,
                Action.SETTINGS);
    }

    /** Whether {@code action} can be chosen: back and forward where there is somewhere to go. */
    static boolean enabled(State state, Action action) {
        switch (action) {
            case BACK:
                return state.canGoBack;
            case FORWARD:
                return state.canGoForward;
            case PIN:
                return !state.incognito;
            case ZOOM_OUT:
                return state.zoomLevel > zoomLevels()[0] + 0.005;
            case ZOOM_IN:
                return state.zoomLevel < zoomLevels()[zoomLevels().length - 1] - 0.005;
            default:
                return true;
        }
    }

    /**
     * Whether the panel stays open after {@code action}: stepping through the history, a
     * bookmark, zoom and the desktop site, whose result it shows; everything else closes it.
     */
    static boolean keepsOpen(Action action) {
        switch (action) {
            case BACK:
            case FORWARD:
            case BOOKMARK:
            case ZOOM_OUT:
            case ZOOM_IN:
            case ZOOM_RESET:
            case DESKTOP_SITE:
                return true;
            default:
                return false;
        }
    }

    // ------------------------------------------------------------------ zoom

    /** The zoom levels Chromium's zoom steps through (HostZoomMap's), smallest first. */
    static double[] zoomLevels() {
        return HostZoomMap.AVAILABLE_ZOOM_FACTORS;
    }

    /** The percentage zoom level {@code level} shows the page at, as Chromium's zoom bar says. */
    static int percent(double level) {
        return (int) Math.round(100 * Math.pow(1.2, level));
    }

    /** The next zoom level from {@code level}: the next larger one {@code in}, else smaller. */
    static double stepZoom(double level, boolean in) {
        double[] levels = zoomLevels();
        double current = Math.round(level * 100) / 100.0;
        if (in) {
            for (double step : levels) {
                if (step > current + 0.005) return step;
            }
            return levels[levels.length - 1];
        }
        for (int i = levels.length - 1; i >= 0; i--) {
            if (levels[i] < current - 0.005) return levels[i];
        }
        return levels[0];
    }

    // ------------------------------------------------------------------ the view

    private final Activity mActivity;
    private final BottomSheetController mSheets;
    private final Listener mListener;
    private final ScrollView mView;
    private final LinearLayout mList;
    private final boolean mDark;
    private State mState;

    PagePanel(
            Activity activity, BottomSheetController sheets, Listener listener, State state) {
        mActivity = activity;
        mSheets = sheets;
        mListener = listener;
        mState = state;
        int night =
                activity.getResources().getConfiguration().uiMode
                        & Configuration.UI_MODE_NIGHT_MASK;
        mDark = state.incognito || night == Configuration.UI_MODE_NIGHT_YES;
        mView = new ScrollView(activity);
        mList = new LinearLayout(activity);
        mList.setOrientation(LinearLayout.VERTICAL);
        int pad = dp(12);
        mList.setPadding(pad, dp(4), pad, dp(36));
        mView.setBackgroundColor(mDark ? 0xFF1F1F22 : 0xFFF1F3F6);
        mView.addView(mList);
        fill();
    }

    void show() {
        mSheets.requestShowContent(this, /* animate= */ true);
    }

    void hide() {
        mSheets.hideContent(this, /* animate= */ true);
    }

    /** Shows {@code state} in place, for an item that keeps the panel open. */
    void update(State state) {
        mState = state;
        fill();
    }

    State state() {
        return mState;
    }

    /** The view of item {@code action}, or null where the panel doesn't list it. */
    @Nullable View itemView(Action action) {
        return mList.findViewWithTag(action);
    }

    private void fill() {
        mList.removeAllViews();
        State state = mState;
        if (state.onPage) {
            mList.addView(pillView(state), block(dp(48)));
            LinearLayout tiles = new LinearLayout(mActivity);
            tiles.setOrientation(LinearLayout.HORIZONTAL);
            for (Action action : tiles(state)) {
                LinearLayout.LayoutParams params =
                        new LinearLayout.LayoutParams(0, dp(68), 1f);
                if (tiles.getChildCount() > 0) params.setMarginStart(dp(8));
                tiles.addView(tile(state, action), params);
            }
            mList.addView(tiles, block(LayoutParams.WRAP_CONTENT));
            LinearLayout page = card();
            for (Action action : pageItems(state)) page.addView(pageRow(state, action));
            mList.addView(page, block(LayoutParams.WRAP_CONTENT));
        }
        LinearLayout tab = card();
        for (Action action : tabItems(state)) tab.addView(row(action, label(state, action)));
        mList.addView(tab, block(LayoutParams.WRAP_CONTENT));
        if (showsAdsLine(state)) mList.addView(adsLine(state), block(LayoutParams.WRAP_CONTENT));
        LinearLayout apps = new LinearLayout(mActivity);
        apps.setOrientation(LinearLayout.HORIZONTAL);
        for (Action action : apps()) {
            apps.addView(appButton(action), new LinearLayout.LayoutParams(0, dp(64), 1f));
        }
        mList.addView(apps, block(LayoutParams.WRAP_CONTENT));
    }

    private LinearLayout.LayoutParams block(int height) {
        LinearLayout.LayoutParams params =
                new LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, height);
        params.topMargin = dp(10);
        return params;
    }

    private View pillView(State state) {
        LinearLayout pill = new LinearLayout(mActivity);
        pill.setOrientation(LinearLayout.HORIZONTAL);
        pill.setGravity(Gravity.CENTER_VERTICAL);
        pill.setBackground(rounded(cardColor(), dp(24)));
        pill.setPadding(dp(4), 0, dp(4), 0);
        for (Action action : pill(state)) {
            if (action == Action.ADDRESS) {
                TextView domain = text(domainText(state), 16, textColor());
                domain.setGravity(Gravity.CENTER);
                domain.setSingleLine();
                domain.setEllipsize(TextUtils.TruncateAt.END);
                domain.setPadding(dp(8), 0, dp(8), 0);
                domain.setMinHeight(dp(44));
                prepare(domain, state, action);
                pill.addView(domain, new LinearLayout.LayoutParams(0, dp(44), 1f));
                continue;
            }
            ImageView button = icon(action);
            button.setContentDescription(label(state, action));
            int pad = dp(8);
            button.setPadding(pad, pad, pad, pad);
            prepare(button, state, action);
            pill.addView(button, new LinearLayout.LayoutParams(dp(44), dp(44)));
        }
        return pill;
    }

    /** The domain, after a lock, at the text's size and a little faded, if the page is secure. */
    private CharSequence domainText(State state) {
        if (!state.secure) return state.domain;
        android.graphics.drawable.Drawable lock = mActivity.getDrawable(R.drawable.lb_lock);
        if (lock == null) return state.domain;
        lock = lock.mutate();
        lock.setTint(textColor());
        lock.setAlpha(0x99);
        lock.setBounds(0, 0, dp(13), dp(13));
        android.text.SpannableString text = new android.text.SpannableString("  " + state.domain);
        text.setSpan(
                new android.text.style.ImageSpan(
                        lock, android.text.style.DynamicDrawableSpan.ALIGN_BASELINE),
                0,
                1,
                android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        return text;
    }

    private View tile(State state, Action action) {
        LinearLayout tile = new LinearLayout(mActivity);
        tile.setOrientation(LinearLayout.VERTICAL);
        tile.setGravity(Gravity.CENTER);
        tile.setBackground(rounded(cardColor(), dp(16)));
        ImageView image = icon(action);
        boolean on = (action == Action.PIN && state.pinned)
                || (action == Action.BOOKMARK && state.bookmarked);
        if (on) image.setImageTintList(ColorStateList.valueOf(Accent.of(mActivity, mDark)));
        tile.addView(image, new LinearLayout.LayoutParams(dp(24), dp(24)));
        TextView name = text(label(state, action), 12.5f, textColor());
        name.setGravity(Gravity.CENTER);
        name.setPadding(0, dp(4), 0, 0);
        tile.addView(name);
        tile.setContentDescription(label(state, action));
        prepare(tile, state, action);
        return tile;
    }

    /** A page item's row: Zoom's has its − percentage + and Desktop site's a checkbox. */
    private View pageRow(State state, Action action) {
        LinearLayout row = row(action, label(state, action));
        if (action == Action.ZOOM_RESET) {
            row.addView(zoomButton(state, Action.ZOOM_OUT, "−"));
            TextView percent =
                    text(
                            mActivity.getString(
                                    R.string.lb_zoom_percent, percent(state.zoomLevel)),
                            14,
                            textColor());
            percent.setGravity(Gravity.CENTER);
            row.addView(percent, new LinearLayout.LayoutParams(dp(52), LayoutParams.WRAP_CONTENT));
            row.addView(zoomButton(state, Action.ZOOM_IN, "+"));
            if (Math.abs(state.zoomLevel) > ZOOM_EPSILON) {
                // Off 100%, the label says a tap on it resets the zoom.
                TextView name = (TextView) row.getChildAt(1);
                android.text.SpannableStringBuilder text =
                        new android.text.SpannableStringBuilder(label(state, action));
                int start = text.length();
                text.append(" ").append(mActivity.getString(R.string.lb_zoom_tap_to_reset));
                text.setSpan(
                        new android.text.style.RelativeSizeSpan(0.83f),
                        start,
                        text.length(),
                        android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                text.setSpan(
                        new android.text.style.ForegroundColorSpan(dimColor()),
                        start,
                        text.length(),
                        android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
                name.setText(text);
            }
        } else if (action == Action.DESKTOP_SITE) {
            CheckBox box = new CheckBox(mActivity);
            box.setChecked(state.desktopSite);
            box.setClickable(false);
            box.setFocusable(false);
            box.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            // The panel is dark on an incognito page in the light theme too, whose own box isn't.
            if (state.incognito) box.setButtonTintList(ColorStateList.valueOf(textColor()));
            row.addView(box);
        }
        return row;
    }

    private View zoomButton(State state, Action action, String glyph) {
        TextView button = text(glyph, 18, textColor());
        button.setGravity(Gravity.CENTER);
        button.setBackground(rounded(mDark ? 0xFF3A3B3F : 0xFFEEF0F3, dp(18)));
        button.setContentDescription(label(state, action));
        prepare(button, state, action);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(dp(36), dp(36));
        button.setLayoutParams(params);
        return button;
    }

    private View adsLine(State state) {
        LinearLayout line = new LinearLayout(mActivity);
        line.setOrientation(LinearLayout.HORIZONTAL);
        line.setGravity(Gravity.CENTER_VERTICAL);
        line.setPadding(dp(8), dp(4), dp(8), dp(4));
        ImageView shield = new ImageView(mActivity);
        shield.setImageResource(R.drawable.lb_shield);
        shield.setImageTintList(ColorStateList.valueOf(dimColor()));
        line.addView(shield, new LinearLayout.LayoutParams(dp(22), dp(22)));
        LinearLayout words = new LinearLayout(mActivity);
        words.setOrientation(LinearLayout.VERTICAL);
        words.setPadding(dp(12), 0, 0, 0);
        words.addView(
                text(
                        mActivity.getString(
                                state.adsAllowed ? R.string.lb_ads_allowed : R.string.lb_ads_blocked),
                        14,
                        textColor()));
        words.addView(
                text(
                        mActivity.getString(
                                state.adsAllowed
                                        ? R.string.lb_ads_allowed_hint
                                        : R.string.lb_ads_blocked_hint),
                        12.5f,
                        dimColor()));
        line.addView(words);
        // Its tap opens the site's information, as Site settings does; tagged for that row.
        line.setOnClickListener(v -> choose(Action.SITE_SETTINGS));
        line.setTag("ads");
        return line;
    }

    private View appButton(Action action) {
        LinearLayout button = new LinearLayout(mActivity);
        button.setOrientation(LinearLayout.VERTICAL);
        button.setGravity(Gravity.CENTER);
        button.addView(icon(action), new LinearLayout.LayoutParams(dp(22), dp(22)));
        TextView name = text(label(mState, action), 11.5f, textColor());
        name.setGravity(Gravity.CENTER);
        name.setSingleLine();
        name.setPadding(0, dp(4), 0, 0);
        button.addView(name);
        button.setContentDescription(label(mState, action));
        prepare(button, mState, action);
        return button;
    }

    private LinearLayout card() {
        LinearLayout card = new LinearLayout(mActivity);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setBackground(rounded(cardColor(), dp(16)));
        card.setClipToOutline(true);
        return card;
    }

    private LinearLayout row(Action action, String label) {
        LinearLayout row = new LinearLayout(mActivity);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setMinimumHeight(dp(50));
        row.setPadding(dp(14), 0, dp(10), 0);
        ImageView image = icon(action);
        row.addView(image, new LinearLayout.LayoutParams(dp(22), dp(22)));
        boolean danger = action == Action.CLOSE_TAB && closeIsFinal(mState);
        TextView name = text(label, 15, danger ? dangerColor() : textColor());
        name.setPadding(dp(14), 0, 0, 0);
        if (danger) image.setImageTintList(ColorStateList.valueOf(dangerColor()));
        row.addView(name, new LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));
        prepare(row, mState, action);
        return row;
    }

    /** Tags {@code view} with {@code action}, and makes a tap choose it where it is enabled. */
    private void prepare(View view, State state, Action action) {
        view.setTag(action);
        boolean on = enabled(state, action);
        view.setEnabled(on);
        view.setAlpha(on ? 1f : 0.35f);
        view.setOnClickListener(v -> choose(action));
        TypedValue ripple = new TypedValue();
        if (mActivity
                .getTheme()
                .resolveAttribute(android.R.attr.selectableItemBackground, ripple, true)) {
            view.setForeground(mActivity.getDrawable(ripple.resourceId));
        }
    }

    private void choose(Action action) {
        if (!enabled(mState, action)) return;
        if (!keepsOpen(action)) hide();
        mListener.onPanelAction(action);
    }

    private ImageView icon(Action action) {
        ImageView image = new ImageView(mActivity);
        Drawable drawable = iconFor(action);
        if (drawable != null) image.setImageDrawable(drawable.mutate());
        image.setImageTintList(ColorStateList.valueOf(iconColor()));
        image.setScaleType(ImageView.ScaleType.FIT_CENTER);
        return image;
    }

    private @Nullable Drawable iconFor(Action action) {
        int id = iconId(mState, action);
        return id == 0 ? null : mActivity.getDrawable(id);
    }

    /**
     * {@code action}'s icon for {@code state}, or 0 for those drawn as text (the domain, zoom's −
     * and +). Our own drawables: Chromium's can't be looked up by name in a release build.
     */
    static int iconId(State state, Action action) {
        switch (action) {
            case BACK:
                return R.drawable.lb_back;
            case FORWARD:
                return R.drawable.lb_forward;
            case COPY_LINK:
                return R.drawable.lb_copy_link;
            case RELOAD:
                return R.drawable.lb_reload;
            case PIN:
                return state.pinned ? R.drawable.lb_pin_filled : R.drawable.lb_pin;
            case BOOKMARK:
                return state.bookmarked ? R.drawable.lb_star_filled : R.drawable.lb_star;
            case FIND:
                return R.drawable.lb_find;
            case SHARE:
                return R.drawable.lb_share;
            case TRANSLATE:
                return R.drawable.lb_translate;
            case ZOOM_RESET:
                return R.drawable.lb_zoom;
            case DESKTOP_SITE:
                return R.drawable.lb_desktop;
            case SITE_SETTINGS:
                return R.drawable.lb_site_info;
            case RENAME:
                return R.drawable.lb_edit;
            case EDIT_LINK:
            case USE_PAGE_AS_LINK:
                return R.drawable.lb_link;
            case MOVE_TO_SPACE:
                return R.drawable.lb_move;
            case SEND_TO_DEVICE:
                return R.drawable.lb_send;
            case ADD_TO_NEW_GROUP:
                return R.drawable.lb_group;
            case CLOSE_TAB:
                return R.drawable.lb_close;
            case NEW_TAB:
                return R.drawable.lb_add;
            case ARCHIVED_TABS:
                return R.drawable.lb_archived;
            case ARCHIVE_NOW:
                return R.drawable.lb_archive;
            case IMPORT_BOOKMARKS:
                return R.drawable.lb_folder;
            case INCOGNITO:
                return R.drawable.lb_incognito;
            case BOOKMARKS:
                return R.drawable.lb_star_filled;
            case HISTORY:
                return R.drawable.lb_history;
            case DOWNLOADS:
                return R.drawable.lb_download;
            case SETTINGS:
                return R.drawable.lb_settings;
            default:
                return 0;
        }
    }

    /** {@code action}'s label, as the panel shows it for {@code state}. */
    String label(State state, Action action) {
        return mActivity.getString(labelId(state, action));
    }

    /** Below this a zoom level is 100%. */
    private static final double ZOOM_EPSILON = 1e-6;

    /**
     * Whether Close tab closes it for good, drawn in red: not for a pinned tab, which goes to
     * sleep instead, and says so ("Close tab (sleeps)").
     */
    static boolean closeIsFinal(State state) {
        return !state.pinned;
    }

    static int labelId(State state, Action action) {
        switch (action) {
            case BACK:
                return R.string.lb_back;
            case FORWARD:
                return R.string.lb_forward;
            case ADDRESS:
                return R.string.lb_address_hint;
            case COPY_LINK:
                return R.string.lb_copy_link;
            case RELOAD:
                return R.string.lb_reload;
            case PIN:
                return state.pinned ? R.string.lb_unpin : R.string.lb_pin;
            case BOOKMARK:
                return state.bookmarked ? R.string.lb_bookmarked : R.string.lb_bookmark;
            case FIND:
                return R.string.lb_find;
            case SHARE:
                return R.string.lb_share;
            case TRANSLATE:
                return R.string.lb_translate;
            case ZOOM_OUT:
                return R.string.lb_zoom_out;
            case ZOOM_IN:
                return R.string.lb_zoom_in;
            case ZOOM_RESET:
                return R.string.lb_zoom;
            case DESKTOP_SITE:
                return R.string.lb_desktop_site;
            case SITE_SETTINGS:
                return R.string.lb_site_settings;
            case RENAME:
                return R.string.lb_panel_rename;
            case EDIT_LINK:
                return R.string.lb_edit_link;
            case USE_PAGE_AS_LINK:
                return R.string.lb_use_page_as_link;
            case MOVE_TO_SPACE:
                return R.string.lb_panel_move;
            case SEND_TO_DEVICE:
                return R.string.lb_panel_send;
            case ADD_TO_NEW_GROUP:
                return R.string.lb_panel_group;
            case CLOSE_TAB:
                return state.pinned ? R.string.lb_panel_close_sleeps : R.string.lb_panel_close;
            case NEW_TAB:
                return R.string.lb_new_tab;
            case ARCHIVED_TABS:
                return R.string.lb_archived_tabs;
            case ARCHIVE_NOW:
                return R.string.lb_archive_now;
            case IMPORT_BOOKMARKS:
                return R.string.lb_import_bookmarks;
            case INCOGNITO:
                return R.string.lb_incognito;
            case BOOKMARKS:
                return R.string.lb_bookmarks;
            case HISTORY:
                return R.string.lb_history;
            case DOWNLOADS:
                return R.string.lb_downloads;
            case SETTINGS:
                return R.string.lb_settings;
        }
        throw new IllegalArgumentException(action.name());
    }

    private TextView text(CharSequence value, float sp, int color) {
        TextView view = new TextView(mActivity);
        view.setText(value);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        view.setTextColor(color);
        return view;
    }

    private static GradientDrawable rounded(int color, int radius) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(radius);
        return shape;
    }

    private int cardColor() {
        return mDark ? 0xFF2C2D31 : Color.WHITE;
    }

    private int textColor() {
        return textColor(mDark);
    }

    private int dimColor() {
        return dimColor(mDark);
    }

    /** A sheet's text, on its own background in the light theme or a {@code dark} one. */
    static int textColor(boolean dark) {
        return dark ? 0xFFE6E6E9 : 0xFF1F1F1F;
    }

    /** A sheet's second lines and lesser icons. */
    static int dimColor(boolean dark) {
        return dark ? 0xFF9AA0A6 : 0xFF5F6368;
    }

    private int iconColor() {
        return mDark ? 0xFFC4C7C5 : 0xFF444746;
    }

    private int dangerColor() {
        return mDark ? 0xFFF2B8B5 : 0xFFB3261E;
    }

    private int dp(float value) {
        return Math.round(value * mActivity.getResources().getDisplayMetrics().density);
    }

    // ------------------------------------------------------------------ BottomSheetContent

    @Override
    public View getContentView() {
        return mView;
    }

    @Override
    public @Nullable View getToolbarView() {
        return null;
    }

    @Override
    public int getVerticalScrollOffset() {
        return mView.getScrollY();
    }

    @Override
    public void destroy() {}

    // Opened by the user (the bar's domain, ⌃ or a swipe up), so it shows over a sheet that opened
    // by itself.
    @Override
    public BottomSheetType getSheetType() {
        return new BottomSheetType.Builder().setUserInitiated(true).build();
    }

    @Override
    public boolean swipeToDismissEnabled() {
        return true;
    }

    /** Home's few items fit their height; a page's open at half height, scrolled up to full. */
    @Override
    public float getFullHeightRatio() {
        return mState.onPage ? HeightMode.DEFAULT : HeightMode.WRAP_CONTENT;
    }

    /** Chromium's grab handle at the sheet's top, as the prototype draws it. */
    @Override
    public boolean showHandlebar() {
        return true;
    }

    @Override
    public int getSheetHalfHeightAccessibilityStringId() {
        return R.string.lb_page_panel;
    }

    @Override
    public int getSheetFullHeightAccessibilityStringId() {
        return R.string.lb_page_panel;
    }

    @Override
    public int getSheetClosedAccessibilityStringId() {
        return R.string.lb_page_panel;
    }
}
