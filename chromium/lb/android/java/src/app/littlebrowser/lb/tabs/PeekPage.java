// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.tabs;

import org.chromium.build.annotations.NullMarked;
import org.chromium.content_public.browser.Visibility;
import org.chromium.content_public.browser.WebContents;

/** The page in a Peek's sheet (android/patches/peek-dialogs.patch). */
@NullMarked
public final class PeekPage {
    private PeekPage() {}

    /**
     * Has {@code page} show only while its sheet does: Chromium moves an open sheet out of sight
     * while the address bar has the focus, and the page's dialogs would show over the suggestions.
     */
    public static void showWithSheet(WebContents page, boolean sheetShows) {
        @Visibility int visibility = sheetShows ? Visibility.VISIBLE : Visibility.HIDDEN;
        if (page.isDestroyed() || page.getVisibility() == visibility) return;
        page.updateWebContentsVisibility(visibility);
    }
}
