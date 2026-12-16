// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.Context;
import android.content.res.ColorStateList;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

import androidx.preference.Preference;
import androidx.preference.PreferenceViewHolder;

import org.chromium.build.annotations.NullMarked;
import org.chromium.build.annotations.Nullable;
import org.chromium.ui.widget.ButtonCompat;

import app.littlebrowser.lb.sync.Sync;

/**
 * Settings → Sync's cards (docs/ux.md §15): the status card at the top of the page, which says
 * whether sync is up to date, syncing (with a bar and what the check is doing) or stuck, and a
 * row that is a button, so that what can be pressed looks it.
 */
@NullMarked
final class SyncCards {
    private SyncCards() {}

    /** The status card's headline. */
    static String headline(Context context, Sync.Status status) {
        switch (status.line) {
            case Sync.LINE_UNREACHABLE:
                return context.getString(R.string.lb_sync_unreachable_headline);
            case Sync.LINE_FULL:
                return context.getString(R.string.lb_sync_full_headline);
            default:
                return context.getString(
                        status.look == Sync.LOOK_SYNCING
                                ? R.string.lb_sync_syncing
                                : R.string.lb_sync_up_to_date);
        }
    }

    /** The line under it, with when this device last synced ({@code lastSynced}) as of {@code now}. */
    static String line(Context context, Sync.Status status, long lastSynced, long now) {
        String last = SyncSettings.lastSyncedText(context, lastSynced, now);
        switch (status.line) {
            case Sync.LINE_CONNECTING:
                return context.getString(R.string.lb_sync_connecting);
            case Sync.LINE_RECEIVING:
                return status.total > 0
                        ? context.getString(
                                R.string.lb_sync_receiving_count, status.done, status.total)
                        : context.getString(R.string.lb_sync_receiving);
            case Sync.LINE_SENDING:
                return context.getString(R.string.lb_sync_sending);
            case Sync.LINE_FINISHING:
                return context.getString(R.string.lb_sync_finishing);
            case Sync.LINE_UNREACHABLE:
                return context.getString(R.string.lb_sync_unreachable) + " " + last + ".";
            case Sync.LINE_FULL:
                return context.getString(R.string.lb_sync_full) + " " + last + ".";
            default:
                return last;
        }
    }

    /** The status card's icon, while it shows one: none while syncing, which shows a spinner. */
    static int icon(Sync.Status status) {
        if (status.look == Sync.LOOK_SYNCING) return 0;
        return status.look == Sync.LOOK_PROBLEM ? R.drawable.lb_warning : R.drawable.lb_check_circle;
    }

    /** The row's own view, {@code lb_card_preference}'s layout, which the card fills. */
    static LinearLayout cardOf(PreferenceViewHolder holder) {
        return (LinearLayout) holder.itemView;
    }

    /** A colour of the theme, by its attribute. */
    static int themeColor(Context context, int attr) {
        TypedValue value = new TypedValue();
        context.getTheme().resolveAttribute(attr, value, true);
        return value.resourceId != 0 ? context.getColor(value.resourceId) : value.data;
    }

    static int dp(Context context, int dp) {
        return Math.round(dp * context.getResources().getDisplayMetrics().density);
    }

    /**
     * The status card: an icon or a spinner, the headline, a bar while a check runs, the line,
     * "You can keep browsing…" on a first sync, and the route with a lock. {@link #update} shows a
     * step of a check in the views already drawn, without the rest of the page.
     */
    static final class StatusPreference extends Preference {
        private Sync.Status mStatus;
        private long mLastSynced;
        // The card as last drawn, while its row is this card's: a step of a check changes these in
        // place, so the spinner and the bar keep going and the row doesn't fade out and in.
        private @Nullable LinearLayout mCard;
        private @Nullable ProgressBar mSpinner;
        private @Nullable ImageView mIcon;
        private @Nullable TextView mHeadline;
        private @Nullable ProgressBar mBar;
        private @Nullable TextView mLine;
        private @Nullable TextView mFirst;

        StatusPreference(Context context, Sync.Status status, long lastSynced) {
            super(context);
            setKey("status");
            setLayoutResource(R.layout.lb_card_preference);
            setSelectable(false);
            mStatus = status;
            mLastSynced = lastSynced;
        }

        Sync.Status status() {
            return mStatus;
        }

        /** What the card says now, headline and line, for the tests. */
        String text() {
            Context context = getContext();
            return headline(context, mStatus)
                    + "\n"
                    + line(context, mStatus, mLastSynced, System.currentTimeMillis());
        }

        /** All the card says, for TalkBack: its text, the first sync's note and the route. */
        String description() {
            Context context = getContext();
            StringBuilder all = new StringBuilder(text());
            if (mStatus.first) all.append("\n").append(context.getString(R.string.lb_sync_first));
            return all.append("\n").append(context.getString(R.string.lb_sync_route)).toString();
        }

        void update(Sync.Status status, long lastSynced) {
            mStatus = status;
            mLastSynced = lastSynced;
            if (mCard != null && mCard.getTag() == this) {
                fill();
            } else {
                notifyChanged();
            }
        }

        @Override
        public void onBindViewHolder(PreferenceViewHolder holder) {
            super.onBindViewHolder(holder);
            Context context = getContext();
            LinearLayout card = cardOf(holder);
            card.removeAllViews();
            card.setTag(this);
            mCard = card;
            LinearLayout row = new LinearLayout(context);
            row.setOrientation(LinearLayout.HORIZONTAL);
            card.addView(row);

            int size = dp(context, 24);
            FrameLayout iconFrame = new FrameLayout(context);
            LinearLayout.LayoutParams iconParams = new LinearLayout.LayoutParams(size, size);
            // The rows below put their text 32dp after the icon; the card does the same.
            iconParams.setMarginEnd(dp(context, 32));
            row.addView(iconFrame, iconParams);
            mSpinner = new ProgressBar(context);
            mSpinner.setIndeterminate(true);
            iconFrame.addView(mSpinner, new FrameLayout.LayoutParams(size, size));
            mIcon = new ImageView(context);
            iconFrame.addView(mIcon, new FrameLayout.LayoutParams(size, size));

            LinearLayout column = new LinearLayout(context);
            column.setOrientation(LinearLayout.VERTICAL);
            row.addView(
                    column,
                    new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
            mHeadline = text(context, column, "", true);
            mHeadline.setTextAppearance(android.R.style.TextAppearance_Material_Subhead);
            mBar = new ProgressBar(context, null, android.R.attr.progressBarStyleHorizontal);
            mBar.setMax(100);
            LinearLayout.LayoutParams barParams =
                    new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(context, 4));
            barParams.topMargin = dp(context, 8);
            barParams.bottomMargin = dp(context, 4);
            column.addView(mBar, barParams);
            mLine = text(context, column, "", false);
            mFirst = text(context, column, context.getString(R.string.lb_sync_first), false);
            LinearLayout route = new LinearLayout(context);
            route.setOrientation(LinearLayout.HORIZONTAL);
            route.setGravity(Gravity.CENTER_VERTICAL);
            LinearLayout.LayoutParams routeParams =
                    new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT);
            routeParams.topMargin = dp(context, 6);
            column.addView(route, routeParams);
            ImageView lock = new ImageView(context);
            lock.setImageResource(R.drawable.lb_lock);
            lock.setImageTintList(
                    ColorStateList.valueOf(
                            themeColor(context, android.R.attr.textColorSecondary)));
            int small = dp(context, 14);
            LinearLayout.LayoutParams lockParams = new LinearLayout.LayoutParams(small, small);
            lockParams.setMarginEnd(dp(context, 6));
            route.addView(lock, lockParams);
            text(context, route, context.getString(R.string.lb_sync_route), false);
            fill();
        }

        /** Shows {@link #mStatus} in the card's views, changing only what changed. */
        private void fill() {
            LinearLayout card = mCard;
            ImageView iconView = mIcon;
            ProgressBar barView = mBar;
            if (card == null || iconView == null || barView == null) return;
            Context context = getContext();
            int icon = icon(mStatus);
            show(mSpinner, icon == 0);
            show(mIcon, icon != 0);
            if (icon != 0) {
                iconView.setImageResource(icon);
                iconView.setImageTintList(
                        ColorStateList.valueOf(
                                themeColor(
                                        context,
                                        mStatus.look == Sync.LOOK_PROBLEM
                                                ? android.R.attr.colorError
                                                : android.R.attr.colorAccent)));
            }
            setText(mHeadline, headline(context, mStatus));
            boolean bar = mStatus.percent != Sync.BAR_NONE;
            show(barView, bar);
            boolean moving = mStatus.percent == Sync.BAR_MOVING;
            if (bar && barView.isIndeterminate() != moving) barView.setIndeterminate(moving);
            barView.setProgress(mStatus.percent >= 0 ? mStatus.percent : 0);
            setText(mLine, line(context, mStatus, mLastSynced, System.currentTimeMillis()));
            show(mFirst, mStatus.first);
            card.setContentDescription(description());
        }

        private static void show(@Nullable View view, boolean shown) {
            int visibility = shown ? View.VISIBLE : View.GONE;
            if (view != null && view.getVisibility() != visibility) view.setVisibility(visibility);
        }

        private static void setText(@Nullable TextView view, String words) {
            if (view != null && !words.contentEquals(view.getText())) view.setText(words);
        }

        private static TextView text(
                Context context, LinearLayout into, String words, boolean primary) {
            TextView view = new TextView(context);
            view.setText(words);
            view.setTextAppearance(android.R.style.TextAppearance_Material_Body1);
            if (!primary) {
                view.setTextColor(themeColor(context, android.R.attr.textColorSecondary));
            }
            into.addView(
                    view,
                    new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
            return view;
        }
    }

    /**
     * A row that is a button with the row's title on it, filled for the main thing a section
     * offers or as text for a lesser one; pressing it clicks the row, so the row's listener runs.
     */
    static final class ButtonPreference extends Preference {
        private final boolean mFilled;

        ButtonPreference(Context context, String key, String title, boolean filled) {
            super(context);
            setKey(key);
            setTitle(title);
            setLayoutResource(R.layout.lb_card_preference);
            setSelectable(false);
            mFilled = filled;
        }

        boolean filled() {
            return mFilled;
        }

        /**
         * The button was pressed: the row's listener runs. A row that isn't selectable ignores
         * Preference#performClick, so the button calls the listener itself.
         */
        void press() {
            OnPreferenceClickListener listener = getOnPreferenceClickListener();
            if (isEnabled() && listener != null) listener.onPreferenceClick(this);
        }

        @Override
        public void onBindViewHolder(PreferenceViewHolder holder) {
            super.onBindViewHolder(holder);
            Context context = getContext();
            LinearLayout card = cardOf(holder);
            card.removeAllViews();
            card.setTag(this);
            ButtonCompat button =
                    new ButtonCompat(
                            context,
                            mFilled
                                    ? org.chromium.ui.R.style.FilledButtonThemeOverlay
                                    : org.chromium.ui.R.style.TextButtonThemeOverlay);
            button.setText(getTitle());
            button.setOnClickListener(v -> press());
            card.addView(
                    button,
                    new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
            card.setGravity(Gravity.START);
        }
    }
}
