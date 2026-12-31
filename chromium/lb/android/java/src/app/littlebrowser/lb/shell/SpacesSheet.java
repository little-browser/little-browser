// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.app.Activity;
import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.style.ForegroundColorSpan;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewGroup.LayoutParams;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.ScrollView;
import android.widget.TextView;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.chrome.browser.settings.SettingsNavigationFactory;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetContent;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetContent.HeightMode;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetController;
import org.chromium.components.browser_ui.bottomsheet.BottomSheetType;
import org.chromium.ui.modaldialog.ModalDialogManager;
import org.chromium.ui.util.ColorUtils;

import app.littlebrowser.lb.profiles.Profiles;
import app.littlebrowser.lb.spaces.SpaceStore;
import app.littlebrowser.lb.spaces.SpaceStore.Space;

import java.util.ArrayList;
import java.util.List;

/**
 * The spaces sheet (docs/ux.md §10: tap the space icon): switch space, incognito, new space,
 * each space's options (hold it: rename, icon, colour, profile, delete), and the spaces' order
 * (drag a space by its handle, ☰, as the desktop's footer drags its buttons).
 */
@NullMarked
final class SpacesSheet implements BottomSheetContent {
    private final Activity mActivity;
    private final LbPhoneShell mShell;
    private final BottomSheetController mSheets;
    private final ModalDialogManager mDialogs;
    private final ScrollView mView;
    private final LinearLayout mList;
    private final int mSpaceCount;
    private final boolean mDark;
    // The row being dragged by its handle, where it started, and where the finger went down, in
    // the list's coordinates and the screen's.
    private @Nullable View mDragged;
    private int mDragFrom = -1;
    private float mDownListY;
    private float mDownRawY;

    SpacesSheet(
            Activity activity,
            LbPhoneShell shell,
            BottomSheetController sheets,
            ModalDialogManager dialogs) {
        mActivity = activity;
        mShell = shell;
        mSheets = sheets;
        mDialogs = dialogs;
        // Chromium's sheet under the rows is the theme's, also over the incognito tabs.
        mDark = ColorUtils.inNightMode(activity);
        mView = new ScrollView(activity);
        // Its title, then the rows (docs/ux.md §10, the spaces sheet).
        LinearLayout column = new LinearLayout(activity);
        column.setOrientation(LinearLayout.VERTICAL);
        TextView title = new TextView(activity);
        title.setText(R.string.lb_spaces);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
        title.setTypeface(null, Typeface.BOLD);
        title.setPadding(dp(20), dp(6), dp(20), dp(8));
        column.addView(title);
        LinearLayout list = new LinearLayout(activity);
        list.setOrientation(LinearLayout.VERTICAL);
        list.setPadding(dp(8), 0, dp(8), dp(16));
        mList = list;
        column.addView(list);
        mView.addView(column);
        List<Space> spaces = shell.spaces();
        mSpaceCount = spaces.size();
        boolean incognitoShown = shell.selector().isIncognitoSelected();
        for (Space space : spaces) {
            int tabs = shell.tabCountOf(space.id);
            LinearLayout row =
                    row(
                            disc(space),
                            space.name,
                            activity.getString(
                                    R.string.lb_space_subtitle,
                                    Profiles.nameOf(space.profile),
                                    activity.getResources()
                                            .getQuantityString(R.plurals.lb_tab_count, tabs, tabs)),
                            !incognitoShown && space.id.equals(shell.currentSpaceId()));
            row.setTag(space.id);
            if (spaces.size() > 1) {
                TextView handle = new TextView(activity);
                handle.setText("☰");
                handle.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
                handle.setTextColor(PagePanel.dimColor(mDark));
                handle.setPadding(dp(12), dp(10), dp(12), dp(10));
                handle.setContentDescription(
                        activity.getString(R.string.lb_reorder_space, space.name));
                handle.setOnTouchListener((v, event) -> onHandleTouch(row, v, event));
                row.addView(handle);
            }
            row.setOnClickListener(
                    v -> {
                        hide();
                        mShell.showSpace(space.id);
                    });
            row.setOnLongClickListener(v -> showOptions(v, space, shell.canDeleteSpace(space.id)));
            list.addView(row);
        }
        int incognitoTabs = shell.selector().getModel(/* incognito= */ true).getCount();
        LinearLayout incognito =
                row(
                        glyph("🕶"),
                        activity.getString(R.string.lb_incognito_tabs),
                        activity.getString(R.string.lb_incognito_subtitle, incognitoTabs),
                        incognitoShown);
        incognito.setOnClickListener(
                v -> {
                    hide();
                    mShell.openIncognitoTabs();
                });
        list.addView(incognito);
        LinearLayout add = row(glyph("＋"), activity.getString(R.string.lb_new_space), null, false);
        add.setOnClickListener(
                v -> {
                    hide();
                    NewSpaceDialog.show(
                            mActivity,
                            mDialogs,
                            Profiles.list(),
                            mShell.windowProfile(),
                            mShell::createSpace);
                });
        list.addView(add);
        LinearLayout manage =
                row(glyph("⚙"), activity.getString(R.string.lb_manage_spaces), null, false);
        ((TextView) ((ViewGroup) manage.getChildAt(1)).getChildAt(0)).setTypeface(null, Typeface.NORMAL);
        manage.setOnClickListener(
                v -> {
                    hide();
                    SettingsNavigationFactory.createSettingsNavigation()
                            .startSettings(mActivity, SpacesSettings.class);
                });
        list.addView(manage);
    }

    /**
     * A row: {@code icon}, then {@code name} in bold with {@code detail} under it, if any; on a
     * light blue while {@code current}, a dark one in dark mode. Rounded, the height of a finger.
     * The text's colours are set, not left to the theme, so they read on it.
     */
    private LinearLayout row(View icon, String name, @Nullable String detail, boolean current) {
        LinearLayout row = new LinearLayout(mActivity);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setMinimumHeight(dp(58));
        row.setPadding(dp(12), dp(6), dp(4), dp(6));
        android.graphics.drawable.GradientDrawable background =
                new android.graphics.drawable.GradientDrawable();
        background.setCornerRadius(dp(14));
        background.setColor(current ? (mDark ? 0xFF2E3648 : 0xFFEEF2FC) : Color.TRANSPARENT);
        row.setBackground(background);
        row.setSelected(current);
        row.addView(icon, new LinearLayout.LayoutParams(dp(38), dp(38)));
        LinearLayout texts = new LinearLayout(mActivity);
        texts.setOrientation(LinearLayout.VERTICAL);
        texts.setPadding(dp(12), 0, 0, 0);
        TextView label = new TextView(mActivity);
        label.setText(name);
        label.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        label.setTypeface(null, Typeface.BOLD);
        label.setTextColor(PagePanel.textColor(mDark));
        texts.addView(label);
        if (detail != null) {
            TextView small = new TextView(mActivity);
            small.setText(detail);
            small.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f);
            small.setTextColor(PagePanel.dimColor(mDark));
            texts.addView(small);
        }
        row.addView(texts, new LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f));
        return row;
    }

    /** A space's disc: its icon on its colour, as the bar's space button shows it. */
    private View disc(Space space) {
        TextView disc = glyph(space.icon);
        android.graphics.drawable.GradientDrawable circle =
                new android.graphics.drawable.GradientDrawable();
        circle.setShape(android.graphics.drawable.GradientDrawable.OVAL);
        circle.setColor(SpaceStore.tint(space.hue));
        disc.setBackground(circle);
        return disc;
    }

    private TextView glyph(String text) {
        TextView glyph = new TextView(mActivity);
        glyph.setText(text);
        glyph.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
        glyph.setGravity(Gravity.CENTER);
        return glyph;
    }

    private int dp(float value) {
        return Math.round(value * mActivity.getResources().getDisplayMetrics().density);
    }

    /** The space rows' ids, in the order the sheet shows them. */
    List<String> shownOrder() {
        List<String> ids = new ArrayList<>();
        for (int i = 0; i < mSpaceCount; i++) ids.add((String) mList.getChildAt(i).getTag());
        return ids;
    }

    /**
     * A finger on a space's handle drags its row up and down the spaces; the others make room
     * (lb-core's drop rule), and lifting it saves the order. A cancelled drag puts it back.
     */
    private boolean onHandleTouch(View row, View handle, MotionEvent event) {
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                mDragged = row;
                mDragFrom = mList.indexOfChild(row);
                mDownListY = row.getTop() + handle.getTop() + event.getY();
                mDownRawY = event.getRawY();
                handle.getParent().requestDisallowInterceptTouchEvent(true);
                return true;
            case MotionEvent.ACTION_MOVE:
                if (mDragged != row) return false;
                float y = mDownListY + event.getRawY() - mDownRawY;
                int[] centres = new int[mSpaceCount];
                for (int i = 0; i < mSpaceCount; i++) {
                    View child = mList.getChildAt(i);
                    centres[i] = child.getTop() + child.getHeight() / 2;
                }
                int at = mList.indexOfChild(row);
                int to = SpaceStore.dropIndex(centres, at, Math.round(y));
                if (to != at && to >= 0 && to < mSpaceCount) moveRowTo(row, to);
                return true;
            case MotionEvent.ACTION_UP:
                if (mDragged != row) return false;
                int dropped = mList.indexOfChild(row);
                mDragged = null;
                if (dropped != mDragFrom) {
                    SpaceStore.move((String) row.getTag(), dropped);
                    mShell.spacesChanged();
                }
                return true;
            case MotionEvent.ACTION_CANCEL:
                if (mDragged != row) return false;
                mDragged = null;
                moveRowTo(row, mDragFrom);
                return true;
            default:
                return false;
        }
    }

    /**
     * Moves the dragged row to {@code to} by moving the rows it passes, never the row itself: it
     * holds the finger, and taking it out of the list would cancel the drag.
     */
    private void moveRowTo(View row, int to) {
        int at = mList.indexOfChild(row);
        while (at > to) {
            View above = mList.getChildAt(at - 1);
            mList.removeViewAt(at - 1);
            mList.addView(above, at);
            at--;
        }
        while (at < to) {
            View below = mList.getChildAt(at + 1);
            mList.removeViewAt(at + 1);
            mList.addView(below, at);
            at++;
        }
    }

    /** Asks before a space is deleted: its tabs close in every window. */
    static void confirmDelete(
            Context context,
            ModalDialogManager dialogs,
            Space space,
            org.chromium.base.Callback<String> delete) {
        ConfirmPrompt.show(
                context,
                dialogs,
                context.getString(R.string.lb_delete_space_title, space.name),
                context.getString(R.string.lb_delete_space_confirm),
                context.getString(R.string.lb_delete),
                () -> delete.onResult(space.id));
    }

    void show() {
        mSheets.requestShowContent(this, /* animate= */ true);
    }

    private void hide() {
        mSheets.hideContent(this, /* animate= */ true);
    }

    /** A colour's name led by a swatch of it (a disc of its tint), for the colour menus. */
    static CharSequence colourLabel(String name, int hue) {
        SpannableString label = new SpannableString("●  " + name);
        label.setSpan(
                new ForegroundColorSpan(SpaceStore.tint(hue)),
                0,
                1,
                Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        return label;
    }

    /** The names of {@code profiles}, in order. */
    static String[] profileNames(List<Profiles.Entry> profiles) {
        String[] names = new String[profiles.size()];
        for (int i = 0; i < names.length; i++) names[i] = profiles.get(i).name;
        return names;
    }

    /**
     * A space's options: rename, icon, colour, delete (when every window showing it has another
     * space to go to).
     */
    private boolean showOptions(View anchor, Space space, boolean canDelete) {
        PopupMenu popup = new PopupMenu(mActivity, anchor);
        popup.getMenu()
                .add(R.string.lb_rename_space)
                .setOnMenuItemClickListener(
                        m -> {
                            hide();
                            TextPrompt.show(
                                    mActivity,
                                    mDialogs,
                                    mActivity.getString(R.string.lb_rename_space),
                                    space.name,
                                    name -> {
                                        if (TextPrompt.trim(name).isEmpty()) return false;
                                        SpaceStore.rename(space.id, TextPrompt.trim(name));
                                        mShell.spacesChanged();
                                        return true;
                                    });
                            return true;
                        });
        android.view.SubMenu icons = popup.getMenu().addSubMenu(R.string.lb_space_icon);
        for (String icon : SpaceStore.icons()) {
            icons.add(icon)
                    .setOnMenuItemClickListener(
                            m -> {
                                SpaceStore.setIcon(space.id, icon);
                                mShell.spacesChanged();
                                hide();
                                return true;
                            });
        }
        android.view.SubMenu colours = popup.getMenu().addSubMenu(R.string.lb_space_colour);
        String[] names = SpaceStore.colourNames();
        int[] hues = SpaceStore.colourHues();
        for (int i = 0; i < names.length && i < hues.length; i++) {
            final int hue = hues[i];
            colours.add(colourLabel(names[i], hue))
                    .setOnMenuItemClickListener(
                            m -> {
                                SpaceStore.setHue(space.id, hue);
                                mShell.spacesChanged();
                                hide();
                                return true;
                            });
        }
        // Its profile (docs/ux.md §5): moving it shows it in that profile's window.
        android.view.SubMenu profiles = popup.getMenu().addSubMenu(R.string.lb_profile);
        List<Profiles.Entry> profileList = Profiles.list();
        for (int i = 0; i < profileList.size(); i++) {
            Profiles.Entry profile = profileList.get(i);
            // Each its own id, so the menu can tell them apart.
            profiles.add(
                            android.view.Menu.NONE,
                            i + 1,
                            i,
                            (profile.dir.equals(space.profile) ? "✓ " : "") + profile.name)
                    .setOnMenuItemClickListener(
                            m -> {
                                hide();
                                mShell.moveSpaceToProfile(space.id, profile.dir);
                                return true;
                            });
        }
        profiles.add(
                        android.view.Menu.NONE,
                        android.view.Menu.NONE,
                        profileList.size(),
                        R.string.lb_new_profile)
                .setOnMenuItemClickListener(
                        m -> {
                            hide();
                            TextPrompt.show(
                                    mActivity,
                                    mDialogs,
                                    mActivity.getString(R.string.lb_new_profile_name),
                                    // "Profile 2", as a new space is "Space 2".
                                    SpaceStore.nextProfileName(profileNames(profileList)),
                                    name -> {
                                        if (TextPrompt.trim(name).isEmpty()) return false;
                                        // Moved once the profile is made: its window needs it
                                        // loaded.
                                        String[] dir = {""};
                                        dir[0] =
                                                Profiles.create(
                                                        TextPrompt.trim(name),
                                                        ready -> {
                                                            if (ready != null) {
                                                                mShell.moveSpaceToProfile(
                                                                        space.id, dir[0]);
                                                            }
                                                        });
                                        return true;
                                    });
                            return true;
                        });
        if (canDelete) {
            popup.getMenu()
                    .add(
                            android.view.Menu.NONE,
                            R.id.lb_menu_delete_space,
                            android.view.Menu.NONE,
                            R.string.lb_delete_space)
                    .setOnMenuItemClickListener(
                            m -> {
                                hide();
                                confirmDelete(mActivity, mDialogs, space, mShell::deleteSpace);
                                return true;
                            });
        }
        popup.show();
        return true;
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

    // Opened by a tap on the space button, so it shows over a sheet that opened by itself.
    @Override
    public BottomSheetType getSheetType() {
        return new BottomSheetType.Builder().setUserInitiated(true).build();
    }

    @Override
    public boolean swipeToDismissEnabled() {
        return true;
    }

    /** As tall as its rows, scrolling once there are more than fit. */
    @Override
    public float getFullHeightRatio() {
        return HeightMode.WRAP_CONTENT;
    }

    /** Chromium's grab handle at the sheet's top, as the prototype draws it. */
    @Override
    public boolean showHandlebar() {
        return true;
    }

    @Override
    public int getSheetHalfHeightAccessibilityStringId() {
        return R.string.lb_spaces;
    }

    @Override
    public int getSheetFullHeightAccessibilityStringId() {
        return R.string.lb_spaces;
    }

    @Override
    public int getSheetClosedAccessibilityStringId() {
        return R.string.lb_spaces;
    }
}
