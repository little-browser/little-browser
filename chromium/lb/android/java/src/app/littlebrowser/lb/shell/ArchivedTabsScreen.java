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

import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import java.util.Locale;
import java.util.Map;

/**
 * Archived tabs on a phone (docs/ux.md, Not built yet, Auto-archive): a full screen over the
 * window, opened from the ⋯ menu. The archive by day, newest first, under "Today", "Yesterday" or
 * the date; a row for each tab, or for a group's tabs archived together. Tapping a row restores it
 * (its host does, into its space) and closes the screen; its ✕ removes it; Clear archive empties
 * the list. The rows are lb-core's (ArchiveStore); the list is built from them here.
 */
@NullMarked
final class ArchivedTabsScreen {
    /** What restoring a row does: the shell's. */
    interface Host {
        void restore(String[] ids);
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
    private boolean mShown;

    /**
     * The rows for {@code archive} (ArchiveStore.read's order): a row's title is its tab's, or for
     * a group its name and tab count; its subtitle the site, or a group's first tab, and the
     * space's name from {@code spaceNames} (none for a space that is gone).
     */
    static List<Row> rows(Context context, List<Entry> archive, Map<String, String> spaceNames) {
        List<Row> rows = new ArrayList<>();
        int lastDay = -1;
        for (int i = 0; i < archive.size(); ) {
            Entry first = archive.get(i);
            int end = i;
            while (end < archive.size() && archive.get(end).row == first.row) end++;
            int count = end - i;
            String title =
                    first.inGroup()
                            ? context.getString(
                                    R.string.lb_archived_group,
                                    first.groupTitle.isEmpty()
                                            ? first.displayTitle
                                            : first.groupTitle,
                                    count)
                            : first.displayTitle;
            String where = first.inGroup() ? first.displayTitle : TabInfo.siteOf(first.url);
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
            rows.add(
                    new Row(
                            title,
                            subtitle,
                            ArchiveStore.rowIds(archive.subList(i, end), first.row),
                            heading));
            i = end;
        }
        return rows;
    }

    /** "Today", "Yesterday", else the day's date ("Mon 30 Nov"). */
    static String dayHeading(Context context, int daysAgo, long archivedMs) {
        if (daysAgo <= 0) return context.getString(R.string.lb_archived_today);
        if (daysAgo == 1) return context.getString(R.string.lb_archived_yesterday);
        Locale locale = Locale.getDefault();
        String pattern = android.text.format.DateFormat.getBestDateTimePattern(locale, "EEEdMMM");
        return new SimpleDateFormat(pattern, locale).format(new Date(archivedMs));
    }

    ArchivedTabsScreen(Activity activity, Map<String, String> spaceNames, Host host) {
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
    }

    /** Done, Back, or a row restored: the screen closes. */
    void dismiss() {
        if (!mShown) return;
        mShown = false;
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

        List<Row> rows = rows(context, ArchiveStore.read(), mSpaceNames);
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
                    ArchiveStore.clear();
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
                    mHost.restore(row.ids);
                    dismiss();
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
