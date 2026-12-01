// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import org.chromium.build.annotations.NullMarked;

/**
 * The phone's home (docs/ux.md §10): the space's tabs, pinned rows and today's tabs, above the bar,
 * whose address is the input. A new tab shows it in place of Chromium's new tab page (no search
 * box, no shortcuts), and the tab count or a drag of the bar up shows it over a page. The rules
 * here are pure; AllTabsView draws it, docked above the bar, and LbPhoneShell applies them.
 */
@NullMarked
final class Home {
    /** Below this smallest width a device has the phone's layout, as Chromium counts tablets. */
    static final int TABLET_MIN_WIDTH_DP = 600;

    private Home() {}

    /** Whether a device of {@code smallestWidthDp} has the phone's layout, and so home. */
    static boolean isPhone(int smallestWidthDp) {
        return smallestWidthDp < TABLET_MIN_WIDTH_DP;
    }

    /**
     * Whether {@code url} is Chromium's new tab page, which home stands in for. A page at
     * about:blank or with no address yet (a page's popup it writes into) is a page, not a new tab.
     */
    static boolean isNewTabPage(String url) {
        return url.startsWith("chrome-native://newtab") || url.startsWith("chrome://newtab");
    }

    /** Whether the shown tab brings home up: a regular new tab, on a phone. */
    static boolean showsFor(boolean phone, boolean incognito, boolean newTabPage) {
        return phone && !incognito && newTabPage;
    }

    /**
     * What happens to a shown home when the shown tab changes (another tab, or the incognito tabs):
     * it stays only as the new shown tab's own home, so false when the new one is a page.
     * {@code showsForShown} is {@link #showsFor} for the tab now shown.
     */
    static boolean staysWhenShownTabChanges(boolean showsForShown) {
        return showsForShown;
    }

    /**
     * Whether typing in the bar's address takes home away: over a page, yes (what is typed opens
     * there); a new tab's home only steps aside while the search screen is up, and comes back.
     */
    static boolean typingDismisses(boolean forNewTab) {
        return !forNewTab;
    }

    /**
     * Whether home shows: not while the bar's address is typed in (the search screen is up), and
     * not while a bottom sheet is open (the spaces sheet, a Peek), which home, laid over the
     * window's content, would otherwise cover and take the taps of. It comes back after both.
     */
    static boolean visible(boolean typing, boolean sheetOpen) {
        return !typing && !sheetOpen;
    }

    /**
     * Whether Back takes home away: when it is over a page, yes; when it is a new tab's own, no,
     * Back is the tab's, as on Chromium's new tab page.
     */
    static boolean backDismisses(boolean forNewTab) {
        return !forNewTab;
    }

    /**
     * Whether home docks to a bar whose top and bottom edge in a content area {@code contentHeight}
     * high are {@code barTop} and {@code barBottom}: not without a bar laid out (both edges 0, one
     * off the content, or a "bar" taller than a third of the content, which is no bar).
     */
    static boolean docks(int contentHeight, int barTop, int barBottom) {
        return barBottom > barTop
                && barTop >= 0
                && barBottom <= contentHeight
                && (barBottom - barTop) * 3 <= contentHeight;
    }

    /**
     * Home's margins, {top, bottom}, in a content area {@code contentHeight} high, given the bar's
     * top and bottom edge in it: above a bar at the bottom, under a bar at the top. Without a bar
     * (see {@link #docks}), home takes the whole area.
     */
    static int[] margins(int contentHeight, int barTop, int barBottom) {
        if (!docks(contentHeight, barTop, barBottom)) return new int[] {0, 0};
        boolean atBottom = barTop > contentHeight - barBottom;
        return atBottom ? new int[] {0, contentHeight - barTop} : new int[] {barBottom, 0};
    }

    /**
     * The padding at home's top. The content runs under the status bar, edge to edge, so home whose
     * top margin {@code topMargin} leaves it under a status bar {@code statusBarHeight} high draws
     * its background there and starts its names and tabs below it.
     */
    static int topPadding(int topMargin, int statusBarHeight) {
        return Math.max(0, statusBarHeight - topMargin);
    }
}
