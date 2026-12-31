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
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.activity.ComponentActivity;
import androidx.activity.OnBackPressedCallback;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;

import app.littlebrowser.lb.spaces.ArchiveStore;
import app.littlebrowser.lb.spaces.ArchiveStore.Entry;
import app.littlebrowser.lb.tabs.TabNames;

import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

/**
 * Archived tabs on Android (docs/ux.md §6): a full screen over the window, opened from home's page
 * panel, or a tablet's ⋮ menu. The archive by day, newest first, under "Today", "Yesterday" or the
 * date; a row for each tab, or for a group's tabs archived together. Tapping a row restores it
 * (its host does, into its space) and closes the screen; its ✕ removes it; Clear archive empties
 * the list. It lists the window's profile's tabs, also those of its deleted spaces, as the
 * desktop's does (ArchiveStore.readForProfile); another profile's are that profile's own. The rows
 * are lb-core's (ArchiveStore); the list is built from them here, and again whenever the archive
 * changes while it shows (an archive pass, another window, sync).
 */
@NullMarked
final class ArchivedTabsScreen {
    /** What restoring a row does: the shell's. */
    interface Host {
        /** Restores the archived tabs with {@code ids}; returns whether any came back. */
        boolean restore(String[] ids);
    }

    /** A row of the list. */
    static final class Row {
        final String title;
        final String subtitle;
        final String[] ids;

        /** The day heading above it when it is its day's first row, else null. */
        final @Nullable String heading;

        Row(String title, String subtitle, String[] ids, @Nullable String heading) {
            this.title = title;
            this.subtitle = subtitle;
            this.ids = ids;
            this.heading = heading;
        }
    }

    private final Activity mActivity;
    private final Host mHost;
    private final Map<String, String> mSpaceNames;
    private final FrameLayout mRoot;
    private final LinearLayout mColumn;
    private final OnBackPressedCallback mBack =
            new OnBackPressedCallback(true) {
                @Override
                public void handleOnBackPressed() {
                    dismiss();
                }
            };
    private final Runnable mRebuild = this::build;
    // The window's profile: the list is its spaces' tabs (ArchiveStore.readForProfile).
    private final String mProfile;
    private boolean mShown;

    /**
     * The rows for {@code archive} (ArchiveStore.read's order), one for each row lb-core placed
     * its entries in, where its first entry is (a row's tabs needn't be side by side: sync can
     * interleave them): a row's title is its tab's, or for a group its name ("Group" for none)
     * and tab count; its subtitle the site, or a group's first tab, and the space's name from
     * {@code spaceNames} (none for a space that is gone).
     */
    static List<Row> rows(Context context, List<Entry> archive, Map<String, String> spaceNames) {
        List<Row> rows = new ArrayList<>();
        Set<Integer> listed = new HashSet<>();
        int lastDay = -1;
        for (Entry first : archive) {
            if (!listed.add(first.row)) continue;
            String[] ids = ArchiveStore.rowIds(archive, first.row);
            String title =
                    first.inGroup() ? groupTitle(context, first, ids.length) : first.displayTitle;
            String where = first.inGroup() ? first.displayTitle : TabNames.siteOf(first.url);
            if (where.isEmpty()) where = first.url;
            String space = spaceNames.get(first.space);
            String subtitle =
                    space == null
                            ? where
                            : context.getString(R.string.lb_archived_where, where, space);
            String heading = null;
            if (first.daysAgo != lastDay) {
                heading = dayHeading(context, first.daysAgo, first.archivedMs);
                lastDay = first.daysAgo;
            }
            rows.add(new Row(title, subtitle, ids, heading));
        }
        return rows;
    }

    /** A group's row title: its name, or "Group" for none, and how many tabs it has. */
    static String groupTitle(Context context, Entry first, int count) {
        String name =
                first.groupTitle.isEmpty()
                        ? context.getString(R.string.lb_archived_unnamed_group)
                        : first.groupTitle;
        return context.getResources()
                .getQuantityString(R.plurals.lb_archived_group, count, name, count);
    }

    /** "Today", "Yesterday", else the day's date ("Mon 30 Nov"). */
    static String dayHeading(Context context, int daysAgo, long archivedMs) {
        if (daysAgo <= 0) return context.getString(R.string.lb_archived_today);
        if (daysAgo == 1) return context.getString(R.string.lb_archived_yesterday);
        Locale locale = Locale.getDefault();
        String pattern = android.text.format.DateFormat.getBestDateTimePattern(locale, "EEEdMMM");
        return new SimpleDateFormat(pattern, locale).format(new Date(archivedMs));
    }

    ArchivedTabsScreen(
            Activity activity, String profile, Map<String, String> spaceNames, Host host) {
        mProfile = profile;
        mActivity = activity;
        mHost = host;
        mSpaceNames = spaceNames;
        mRoot = new FrameLayout(activity);
        mRoot.setBackgroundColor(themeColor(activity, android.R.attr.colorBackground));
        mRoot.setClickable(true);
        ScrollView scroll = new ScrollView(activity);
        mColumn = new LinearLayout(activity);
        mColumn.setOrientation(LinearLayout.VERTICAL);
        int pad = dp(24);
        mColumn.setPadding(pad, dp(48), pad, pad);
        scroll.addView(mColumn);
        mRoot.addView(scroll, match());
        build();
    }

    void show() {
        if (mShown) return;
        ViewGroup content = mActivity.findViewById(android.R.id.content);
        content.addView(mRoot, match());
        if (mActivity instanceof ComponentActivity) {
            ((ComponentActivity) mActivity).getOnBackPressedDispatcher().addCallback(mBack);
        }
        mShown = true;
        ArchiveStore.addObserver(mRebuild);
        build();
    }

    /** Done, Back, or a row restored: the screen closes. */
    void dismiss() {
        if (!mShown) return;
        mShown = false;
        ArchiveStore.removeObserver(mRebuild);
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

    /** Lays the list out again from the archive as it is now. */
    void build() {
        Context context = mActivity;
        mColumn.removeAllViews();
        LinearLayout header = new LinearLayout(context);
        header.setOrientation(LinearLayout.HORIZONTAL);
        header.setGravity(Gravity.CENTER_VERTICAL);
        TextView title = text(context, context.getString(R.string.lb_archived_tabs), 24);
        title.setTypeface(null, Typeface.BOLD);
        header.addView(title, new LinearLayout.LayoutParams(0, wrap(), 1));
        Button done = new Button(context, null, android.R.attr.borderlessButtonStyle);
        done.setText(R.string.lb_done);
        done.setOnClickListener(v -> dismiss());
        header.addView(done);
        mColumn.addView(header);

        List<ArchiveStore.Entry> listed = ArchiveStore.readForProfile(mProfile);
        List<Row> rows = rows(context, listed, mSpaceNames);
        if (rows.isEmpty()) {
            TextView empty = text(context, context.getString(R.string.lb_archived_empty), 15);
            empty.setAlpha(0.7f);
            empty.setPadding(0, dp(24), 0, 0);
            mColumn.addView(empty);
            return;
        }
        for (Row row : rows) {
            if (row.heading != null) {
                TextView heading = text(context, row.heading, 14);
                heading.setTypeface(null, Typeface.BOLD);
                heading.setPadding(0, dp(20), 0, dp(4));
                mColumn.addView(heading);
            }
            mColumn.addView(rowView(context, row));
        }
        Button clear = new Button(context, null, android.R.attr.borderlessButtonStyle);
        clear.setText(R.string.lb_clear_archive);
        clear.setOnClickListener(
                v -> {
                    // Only what the list shows: another profile's tabs are its own.
                    String[] ids = new String[listed.size()];
                    for (int i = 0; i < ids.length; i++) ids[i] = listed.get(i).id;
                    ArchiveStore.remove(ids);
                    build();
                });
        LinearLayout.LayoutParams clearParams = new LinearLayout.LayoutParams(wrap(), wrap());
        clearParams.topMargin = dp(16);
        mColumn.addView(clear, clearParams);
    }

    private LinearLayout rowView(Context context, Row row) {
        LinearLayout line = new LinearLayout(context);
        line.setOrientation(LinearLayout.HORIZONTAL);
        line.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout texts = new LinearLayout(context);
        texts.setOrientation(LinearLayout.VERTICAL);
        texts.setPadding(0, dp(10), 0, dp(10));
        TextView title = text(context, row.title, 17);
        title.setSingleLine(true);
        TextView subtitle = text(context, row.subtitle, 14);
        subtitle.setAlpha(0.7f);
        subtitle.setSingleLine(true);
        texts.addView(title);
        texts.addView(subtitle);
        texts.setClickable(true);
        texts.setFocusable(true);
        texts.setContentDescription(row.title + ". " + row.subtitle);
        texts.setOnClickListener(
                v -> {
                    // A row gone meanwhile (expired, restored elsewhere) restores nothing: the
                    // list shows what is left instead.
                    if (mHost.restore(row.ids)) {
                        dismiss();
                    } else {
                        build();
                    }
                });
        line.addView(texts, new LinearLayout.LayoutParams(0, wrap(), 1));
        Button remove = new Button(context, null, android.R.attr.borderlessButtonStyle);
        remove.setText("✕");
        remove.setContentDescription(
                context.getString(R.string.lb_remove_from_archive, row.title));
        remove.setOnClickListener(
                v -> {
                    ArchiveStore.remove(row.ids);
                    build();
                });
        line.addView(remove, new LinearLayout.LayoutParams(wrap(), wrap()));
        return line;
    }

    private int dp(int value) {
        return Math.round(value * mActivity.getResources().getDisplayMetrics().density);
    }

    private static int wrap() {
        return ViewGroup.LayoutParams.WRAP_CONTENT;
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

    private static TextView text(Context context, String text, int sp) {
        return AllTabsView.text(context, text, sp);
    }
}
