// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.toolbar;

import org.chromium.build.annotations.NullMarked;

/**
 * When Chromium's toolbar folds away on a tablet (docs/ux.md §10, Tablets): while the sidebar
 * shows the toolbar's rows itself, but for typing an address or finding in the page, which bring
 * Chromium's toolbar back above the page until they end. Chromium's toolbar keeps one
 * (sidebar-toolbar.patch) and folds or unfolds as it says.
 */
@NullMarked
public final class ToolbarFold {
    private boolean mIntoSidebar;
    private boolean mTyping;
    private boolean mFinding;

    /** Whether the toolbar is folded away now. */
    public boolean isFoldedAway() {
        return mIntoSidebar && !mTyping && !mFinding;
    }

    /** The sidebar shows the toolbar's rows (true), or the toolbar is above the page again. */
    public void setIntoSidebar(boolean intoSidebar) {
        mIntoSidebar = intoSidebar;
    }

    /**
     * The address is about to be typed in: the toolbar shows first, as a folded one takes no
     * focus; {@link #typing} then says whether the address took it.
     */
    public void startTyping() {
        mTyping = true;
    }

    /**
     * The address has focus, or not: typing goes on while it has, and ends when it loses it, or
     * when a start to type didn't give it focus (Chromium doesn't focus an address with no page
     * to show), so the toolbar never stays out for nothing.
     */
    public void typing(boolean addressFocused) {
        mTyping = addressFocused;
    }

    /** Find in page is open (true) or closed. */
    public void setFinding(boolean finding) {
        mFinding = finding;
    }
}
