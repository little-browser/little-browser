// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.view.KeyEvent;

import org.chromium.build.annotations.NullMarked;

/**
 * The phone's home (docs/ux.md §10): the space's tabs, pinned rows and today's tabs, above the bar,
 * whose address is the input. A new tab shows it in place of Chromium's new tab page (no search
 * box, no shortcuts), and the tab count shows it over a page. The rules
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
     * Whether typing in the address searches for a new tab, made only once something is picked:
     * after ＋ ({@code searchOn}), or from home over a page, the regular tabs' or the incognito
     * tabs', whose address is blank.
     */
    static boolean typingIsForNewTab(boolean searchOn, boolean homeShown, boolean homeForNewTab) {
        return searchOn || (homeShown && !homeForNewTab);
    }

    /** What a button for a new tab is called: among the incognito tabs, a new incognito one. */
    static int newTabName(boolean incognito) {
        return incognito ? R.string.lb_new_incognito_tab : R.string.lb_new_tab;
    }

    /**
     * Whether typing for a new tab first opens one, as ＋ does, and is typed there: with no tab
     * shown to search from (the incognito tabs' page with none open).
     */
    static boolean typingOpensTabFirst(boolean forNewTab, boolean tabShown) {
        return forNewTab && !tabShown;
    }

    /**
     * Whether the bar shows a page: its domain with a ⌃, a tap on either opening the page panel,
     * and ＋ (a new tab's search) beside it. On a phone, over a page that isn't a new tab, while
     * nobody types and home isn't up (its own ＋ is there, and the address is its input).
     */
    static boolean barOverPage(
            boolean phone, boolean typing, boolean homeShown, boolean newTabPage) {
        return phone && !typing && !homeShown && !newTabPage;
    }

    /**
     * Whether the bar's ⌃ after the tab count shows, opening the page panel: on a phone, while
     * home is up or a new tab is shown, whose address is for typing, and nobody types.
     */
    static boolean panelButtonShows(
            boolean phone, boolean typing, boolean homeShown, boolean newTabPage) {
        return phone && !typing && (homeShown || newTabPage);
    }

    /**
     * Whether the bar shows Cancel at the address's end: on a phone, while the address is typed
     * in. It leaves the search screen as Back does.
     */
    static boolean cancelShows(boolean phone, boolean typing) {
        return phone && typing;
    }

    /**
     * Whether Chromium's status icon at the address's start shows: the shown page's security, or
     * the search engine while the address is typed in. Home's blank address belongs to no page, so
     * it has none while home is up and nobody types (the incognito page, over a regular tab, would
     * show that tab's).
     */
    static boolean addressStatusShows(boolean typing, boolean homeShown) {
        return typing || !homeShown;
    }

    /**
     * Whether the address home blanked shows again when home goes: over the same tab, or another
     * showing the same page (Chromium doesn't set an address it already set, so nothing else would
     * fill it). Another page, such as a new incognito tab's, has its own.
     */
    static boolean restoresAddress(int blankedTab, String blankedUrl, int shownTab, String shownUrl) {
        return blankedTab == shownTab || (!blankedUrl.isEmpty() && blankedUrl.equals(shownUrl));
    }

    /**
     * Whether home draws a tab faded: a sleeping pinned tab, which a close took back to its link.
     * Any other tab not loaded since a restart looks as it did; it loads when shown.
     */
    static boolean fades(boolean pinned, boolean asleep) {
        return pinned && asleep;
    }

    /**
     * Whether a tap on the window's bottom edge brings the bar back: on a phone, while the bar at
     * the bottom is hidden (scrolled away); otherwise the tap is the page's.
     */
    static boolean edgeTapShowsBar(boolean phone, boolean barHiddenAtBottom) {
        return phone && barHiddenAtBottom;
    }

    /**
     * Whether a shown home stays when the shown tab changes (another tab, or the incognito tabs):
     * as the new shown tab's own home ({@code showsForShown}, {@link #showsFor} for it); or when
     * the shown tab now is among the tabs home lists ({@code sameTabs}) because the shown one was
     * closed ({@code shownTabClosed}, by home's ✕ or its menu's Close) and the next took its place,
     * or because the window switched to the tabs home shows ({@code modelSwitched}: opening the
     * incognito tabs' page shows Chromium's incognito tabs under it). Closing the last incognito
     * tab shows a regular one, and home goes.
     */
    static boolean staysWhenShownTabChanges(
            boolean showsForShown, boolean shownTabClosed, boolean sameTabs, boolean modelSwitched) {
        return showsForShown || (sameTabs && (shownTabClosed || modelSwitched));
    }

    /**
     * Whether home going away also leaves the incognito tabs: their page was shown with none of
     * them open, so there is no incognito page to show under it.
     */
    static boolean leavesIncognito(boolean incognitoSelected, int incognitoTabs) {
        return incognitoSelected && incognitoTabs == 0;
    }

    /** What the page panel's Incognito was chosen over, which Cancel in its search goes back to. */
    enum IncognitoFrom {
        PAGE,
        /** A space's page of home, over a page. */
        HOME,
        /** The incognito tabs' page of home. */
        INCOGNITO_HOME,
        /** An incognito page: the search is typed over it, so leaving the search shows it. */
        INCOGNITO_PAGE
    }

    /**
     * What the page panel's Incognito is chosen over. A new tab's home counts as its page: it shows
     * whenever that tab does.
     */
    static IncognitoFrom incognitoFrom(boolean homeOverPage, boolean incognitoSelected) {
        if (homeOverPage) {
            return incognitoSelected ? IncognitoFrom.INCOGNITO_HOME : IncognitoFrom.HOME;
        }
        return incognitoSelected ? IncognitoFrom.INCOGNITO_PAGE : IncognitoFrom.PAGE;
    }

    /**
     * Whether home shows: not while the bar's address is typed in (the search screen is up). A
     * bottom sheet (the spaces sheet, a Peek) opens over it.
     */
    static boolean visible(boolean typing) {
        return !typing;
    }

    /** Whether Back is home's: not the search's, nor an open bottom sheet's. */
    static boolean takesBack(boolean typing, boolean sheetOpen) {
        return visible(typing) && !sheetOpen;
    }

    /**
     * Whether home, shown, takes the keyboard that nothing on it has: while it covers the page,
     * but not from an open bottom sheet or one of our full-window screens over it ({@code
     * screenOver}: Archived tabs, a first-run question).
     */
    static boolean takesKeyboard(boolean typing, boolean sheetOpen, boolean screenOver) {
        return visible(typing) && !sheetOpen && !screenOver;
    }

    /** Whether {@code event} of {@code key}, on a tab, opens its menu: Shift+F10, or Enter held. */
    static boolean opensMenu(int key, KeyEvent event) {
        if (event.getAction() != KeyEvent.ACTION_DOWN) return false;
        return switch (key) {
            case KeyEvent.KEYCODE_F10 -> event.isShiftPressed() && event.getRepeatCount() == 0;
            case KeyEvent.KEYCODE_ENTER,
                    KeyEvent.KEYCODE_NUMPAD_ENTER,
                    KeyEvent.KEYCODE_DPAD_CENTER -> event.isLongPress();
            default -> false;
        };
    }

    /**
     * Whether {@code event} of {@code key} is the arrow to a row's {@code end}, or its start. With
     * Alt, Ctrl or another modifier it is a shortcut (Alt+Left, back), not ours.
     */
    static boolean isArrowTo(boolean end, boolean rightToLeft, int key, KeyEvent event) {
        int arrow = end == rightToLeft ? KeyEvent.KEYCODE_DPAD_LEFT : KeyEvent.KEYCODE_DPAD_RIGHT;
        return key == arrow
                && event.getAction() == KeyEvent.ACTION_DOWN
                && event.hasNoModifiers();
    }

    /** What Back does on home: see {@link #back}. */
    enum Back {
        /** Home goes, and the page under it shows. */
        DISMISS,
        /** The new tab whose home it is closes, and the tab shown before it shows. */
        CLOSE_NEW_TAB,
        /** Back is Chromium's: the app goes to the background. */
        CHROMIUMS
    }

    /**
     * What Back does on home: over a page it takes home away; on a new tab's own home it closes
     * that new tab and shows the tab before ({@code otherTabs}, the space's other tabs), and with
     * none it is Chromium's, leaving the app.
     */
    static Back back(boolean forNewTab, int otherTabs) {
        if (!forNewTab) return Back.DISMISS;
        return otherTabs > 0 ? Back.CLOSE_NEW_TAB : Back.CHROMIUMS;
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
     * The padding at home's top. Its parent, {@code parentTop} below the window's top, may run
     * under the status bar, edge to edge, so home whose top margin {@code topMargin} leaves it under
     * a status bar {@code statusBarHeight} high draws its background there and starts its names and
     * tabs below it.
     */
    static int topPadding(int topMargin, int statusBarHeight, int parentTop) {
        return Math.max(0, statusBarHeight - parentTop - topMargin);
    }
}
