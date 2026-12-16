// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.view.LayoutInflater;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.TextView;

import androidx.preference.PreferenceViewHolder;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.ui.widget.ButtonCompat;

import app.littlebrowser.lb.sync.Sync;

import java.util.ArrayList;
import java.util.List;

/** Settings → Sync's cards: what the status card says for each state, and the button rows. */
@RunWith(BaseRobolectricTestRunner.class)
public class SyncCardsTest {
    private final Context mContext = ApplicationProvider.getApplicationContext();

    private static Sync.Status card(int look, int line) {
        return new Sync.Status(look, line, Sync.BAR_NONE, false, 0, 0);
    }

    @Test
    public void theStatusCardSaysWhatSyncIsDoing() {
        long now = 60 * 60 * 1000;
        long justNow = now - 1000;
        Sync.Status upToDate = card(Sync.LOOK_UP_TO_DATE, Sync.LINE_LAST_SYNCED);
        assertEquals("Up to date", SyncCards.headline(mContext, upToDate));
        assertEquals("Last synced just now", SyncCards.line(mContext, upToDate, justNow, now));
        assertEquals(R.drawable.lb_check_circle, SyncCards.icon(upToDate));

        Sync.Status receiving =
                new Sync.Status(Sync.LOOK_SYNCING, Sync.LINE_RECEIVING, 30, false, 12, 40);
        assertEquals("Syncing…", SyncCards.headline(mContext, receiving));
        assertEquals(
                "Getting changes from your other devices · 12 of 40",
                SyncCards.line(mContext, receiving, justNow, now));
        // A spinner in place of an icon.
        assertEquals(0, SyncCards.icon(receiving));
        Sync.Status noCount =
                new Sync.Status(Sync.LOOK_SYNCING, Sync.LINE_RECEIVING, 0, false, 0, 0);
        assertEquals(
                "Getting changes from your other devices",
                SyncCards.line(mContext, noCount, justNow, now));
        assertEquals(
                "Checking for changes",
                SyncCards.line(
                        mContext, card(Sync.LOOK_SYNCING, Sync.LINE_CONNECTING), justNow, now));
        assertEquals(
                "Sending this phone's changes",
                SyncCards.line(mContext, card(Sync.LOOK_SYNCING, Sync.LINE_SENDING), justNow, now));
        assertEquals(
                "Finishing",
                SyncCards.line(
                        mContext, card(Sync.LOOK_SYNCING, Sync.LINE_FINISHING), justNow, now));
        assertEquals(
                "Not synced yet",
                SyncCards.line(
                        mContext, card(Sync.LOOK_SYNCING, Sync.LINE_NOT_SYNCED_YET), -1, now));
    }

    @Test
    public void theStatusCardSaysWhatIsWrongAndWhenItLastSynced() {
        long now = 60 * 60 * 1000;
        Sync.Status unreachable = card(Sync.LOOK_PROBLEM, Sync.LINE_UNREACHABLE);
        assertEquals(
                "Can't reach Little Browser's servers",
                SyncCards.headline(mContext, unreachable));
        String line = SyncCards.line(mContext, unreachable, now - 1000, now);
        assertTrue(line, line.startsWith(mContext.getString(R.string.lb_sync_unreachable)));
        assertTrue(line, line.endsWith("Last synced just now."));
        assertEquals(R.drawable.lb_warning, SyncCards.icon(unreachable));
        Sync.Status full = card(Sync.LOOK_PROBLEM, Sync.LINE_FULL);
        assertEquals(
                "Out of room on Little Browser's servers", SyncCards.headline(mContext, full));
        assertTrue(
                SyncCards.line(mContext, full, now - 1000, now)
                        .startsWith(mContext.getString(R.string.lb_sync_full)));
        assertEquals(R.drawable.lb_warning, SyncCards.icon(full));
    }

    @Test
    public void theStatusCardKeepsWhatItWasLastToldAndSaysItAll() {
        long now = System.currentTimeMillis();
        SyncCards.StatusPreference card =
                new SyncCards.StatusPreference(
                        mContext, card(Sync.LOOK_UP_TO_DATE, Sync.LINE_LAST_SYNCED), now);
        assertEquals("status", card.getKey());
        assertFalse(card.isSelectable());
        assertEquals("Up to date\nLast synced just now", card.text());
        card.update(new Sync.Status(Sync.LOOK_SYNCING, Sync.LINE_SENDING, -2, true, 0, 0), now);
        assertEquals(Sync.LINE_SENDING, card.status().line);
        assertEquals("Syncing…\nSending this phone's changes", card.text());
    }

    @Test
    public void aButtonRowPressesAsTheRowDoes() {
        int[] pressed = {0};
        SyncCards.ButtonPreference make =
                new SyncCards.ButtonPreference(mContext, "phrase_make", "Make", true);
        make.setOnPreferenceClickListener(
                p -> {
                    pressed[0]++;
                    return true;
                });
        assertEquals("phrase_make", make.getKey());
        assertEquals("Make", make.getTitle());
        assertTrue(make.filled());
        assertFalse(make.isSelectable());
        make.press();
        assertEquals(1, pressed[0]);
        // Drawn, it is a button with the row's title, and pressing it presses the row.
        LinearLayout row = bind(make);
        assertEquals(1, row.getChildCount());
        ButtonCompat button = (ButtonCompat) row.getChildAt(0);
        assertEquals("Make", button.getText().toString());
        button.performClick();
        assertEquals(2, pressed[0]);
        // A row turned off doesn't press.
        make.setEnabled(false);
        make.press();
        assertEquals(2, pressed[0]);
        assertFalse(new SyncCards.ButtonPreference(mContext, "x", "Remove", false).filled());
    }

    /** Draws {@code preference} into its row's layout, as Settings' list does. */
    private LinearLayout bind(androidx.preference.Preference preference) {
        View view =
                LayoutInflater.from(mContext)
                        .inflate(preference.getLayoutResource(), new FrameLayout(mContext), false);
        preference.onBindViewHolder(PreferenceViewHolder.createInstanceForTests(view));
        return (LinearLayout) view;
    }

    /** Every text the views under {@code view} show, in order. */
    private static String texts(View view) {
        if (view.getVisibility() != View.VISIBLE) return "";
        if (view instanceof TextView text) return text.getText() + "\n";
        StringBuilder all = new StringBuilder();
        if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) all.append(texts(group.getChildAt(i)));
        }
        return all.toString();
    }

    /** The progress bars and spinners shown under {@code view}. */
    private static List<ProgressBar> bars(View view) {
        List<ProgressBar> found = new ArrayList<>();
        if (view.getVisibility() != View.VISIBLE) return found;
        if (view instanceof ProgressBar bar) found.add(bar);
        if (view instanceof ViewGroup group) {
            for (int i = 0; i < group.getChildCount(); i++) found.addAll(bars(group.getChildAt(i)));
        }
        return found;
    }

    @Test
    public void theCardDrawsABarAndASpinnerWhileSyncing() {
        long now = System.currentTimeMillis();
        SyncCards.StatusPreference card =
                new SyncCards.StatusPreference(
                        mContext,
                        new Sync.Status(Sync.LOOK_SYNCING, Sync.LINE_RECEIVING, 30, true, 12, 40),
                        now);
        LinearLayout row = bind(card);
        String text = texts(row);
        assertTrue(text, text.contains("Syncing…"));
        assertTrue(text, text.contains("Getting changes from your other devices · 12 of 40"));
        assertTrue(text, text.contains(mContext.getString(R.string.lb_sync_first)));
        assertTrue(text, text.contains(mContext.getString(R.string.lb_sync_route)));
        List<ProgressBar> bars = bars(row);
        // The spinner in place of the icon, and the bar, 30% full.
        assertEquals(2, bars.size());
        assertTrue(bars.get(0).isIndeterminate());
        assertFalse(bars.get(1).isIndeterminate());
        assertEquals(30, bars.get(1).getProgress());

        // Sending has no count: the bar moves. The step is shown in the views already drawn, so
        // the spinner and the bar go on as they were.
        ProgressBar spinner = bars.get(0);
        ProgressBar bar = bars.get(1);
        card.update(new Sync.Status(Sync.LOOK_SYNCING, Sync.LINE_SENDING, -2, false, 0, 0), now);
        bars = bars(row);
        assertEquals(2, bars.size());
        assertSame(spinner, bars.get(0));
        assertSame(bar, bars.get(1));
        assertTrue(bars.get(1).isIndeterminate());
        assertFalse(texts(row).contains(mContext.getString(R.string.lb_sync_first)));
        assertTrue(texts(row), texts(row).contains("Sending this phone's changes"));

        // Once up to date: the icon in place of the spinner, and no bar.
        card.update(card(Sync.LOOK_UP_TO_DATE, Sync.LINE_LAST_SYNCED), now);
        assertEquals(0, bars(row).size());
        assertTrue(texts(row), texts(row).startsWith("Up to date\n"));
    }

    // TalkBack hears all the card says: the first sync's note and the route as well.
    @Test
    public void theCardSaysItAllToTalkBack() {
        long now = System.currentTimeMillis();
        SyncCards.StatusPreference card =
                new SyncCards.StatusPreference(
                        mContext,
                        new Sync.Status(Sync.LOOK_SYNCING, Sync.LINE_CONNECTING, -2, true, 0, 0),
                        now);
        String said = bind(card).getContentDescription().toString();
        assertTrue(said, said.startsWith(card.text()));
        assertTrue(said, said.contains(mContext.getString(R.string.lb_sync_first)));
        assertTrue(said, said.endsWith(mContext.getString(R.string.lb_sync_route)));
    }

    // A row the list gave to another card since is that card's: an update draws it again whole.
    @Test
    public void anUpdateLeavesARowAnotherCardHas() {
        long now = System.currentTimeMillis();
        SyncCards.StatusPreference card =
                new SyncCards.StatusPreference(
                        mContext, card(Sync.LOOK_UP_TO_DATE, Sync.LINE_LAST_SYNCED), now);
        LinearLayout row = bind(card);
        new SyncCards.ButtonPreference(mContext, "x", "Make", true)
                .onBindViewHolder(PreferenceViewHolder.createInstanceForTests(row));
        card.update(new Sync.Status(Sync.LOOK_SYNCING, Sync.LINE_SENDING, -2, false, 0, 0), now);
        assertEquals("Make\n", texts(row));
    }

    @Test
    public void theCardBetweenChecksHasNoBarAndAnIcon() {
        SyncCards.StatusPreference card =
                new SyncCards.StatusPreference(
                        mContext,
                        card(Sync.LOOK_UP_TO_DATE, Sync.LINE_LAST_SYNCED),
                        System.currentTimeMillis());
        LinearLayout row = bind(card);
        assertEquals(0, bars(row).size());
        String text = texts(row);
        assertTrue(text, text.startsWith("Up to date\nLast synced just now\n"));
        // Drawn again, it doesn't add to what it drew.
        card.onBindViewHolder(PreferenceViewHolder.createInstanceForTests(row));
        assertEquals(text, texts(row));
    }
}
