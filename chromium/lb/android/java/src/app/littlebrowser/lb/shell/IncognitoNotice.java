// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.Context;
import android.os.Build;

import org.chromium.build.annotations.NullMarked;

import java.time.Duration;

/**
 * The incognito tabs' notification (docs/ux.md §10), which asks to close them all: its {@code
 * title} and {@code text}, and whether swiping it away closes them as a tap does ({@code
 * swipeCloses}). Chromium shows it (android/patches/incognito-notification-swipe.patch).
 */
@NullMarked
public record IncognitoNotice(String title, String text, boolean swipeCloses) {
    /**
     * How long it stays: for good, as the tabs do. Android takes a notification that doesn't say
     * away after three days, which looks the same as a swipe.
     */
    public static final long STAYS_MS = Duration.ofDays(3650).toMillis();

    public static IncognitoNotice of(Context context) {
        String swipe = context.getString(R.string.lb_close_incognito_swipe);
        String tap = context.getString(R.string.lb_close_incognito_tap);
        // From Android 14 on, even an ongoing notification can be swiped away. That closes the
        // tabs only where the notification says so: in a language without our words it has
        // Chromium's, the same for both, which speak of no swipe.
        boolean swipes =
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && !swipe.equals(tap);
        return new IncognitoNotice(
                context.getString(R.string.lb_close_incognito_title), swipes ? swipe : tap, swipes);
    }
}
