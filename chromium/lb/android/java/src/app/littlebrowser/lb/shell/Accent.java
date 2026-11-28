// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Color;

import org.chromium.build.annotations.NullMarked;

/** Little Blue, the shell's accent (branding/palette.css): lighter in dark mode and incognito. */
@NullMarked
final class Accent {
    static final int LIGHT = Color.rgb(0x24, 0x5B, 0xDB);
    static final int DARK = Color.rgb(0x55, 0x81, 0xE7);

    private Accent() {}

    /** The accent for {@code context}'s theme, or the dark one in {@code incognito}. */
    static int of(Context context, boolean incognito) {
        int night = context.getResources().getConfiguration().uiMode
                & Configuration.UI_MODE_NIGHT_MASK;
        return incognito || night == Configuration.UI_MODE_NIGHT_YES ? DARK : LIGHT;
    }
}
