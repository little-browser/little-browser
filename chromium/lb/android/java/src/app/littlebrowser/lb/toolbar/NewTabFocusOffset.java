// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.toolbar;

import org.chromium.build.annotations.NullMarked;

/**
 * When Chromium's toolbar shifts the focused address by its status icon's width on a new tab page,
 * so the address seems to grow out of the page's own search box. Only where the bar stands in for
 * that search box: on a phone home covers the page, and the bar is the plain bar there
 * (home-bar-address.patch), so shifting it would leave the address under the space button once the
 * search closes.
 */
@NullMarked
public final class NewTabFocusOffset {
    private NewTabFocusOffset() {}

    /**
     * Whether the offset applies: the address has focus, over a new tab page that is shown, whose
     * search box the bar stands in for (Chromium's {@code isLocationBarShownInNtp}).
     */
    public static boolean applies(
            boolean hasFocus, boolean newTabPageShown, boolean barStandsInForSearchBox) {
        return hasFocus && newTabPageShown && barStandsInForSearchBox;
    }
}
