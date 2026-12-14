// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Color;

import org.chromium.build.annotations.NullMarked;

/**
 * Home's colours (docs/ux.md §10, Home): its rows' and cards' surface, a card's preview frame,
 * the site initial's tile and the text on them, for the light theme, dark mode and incognito. Each
 * row's text is set from these, never left to the theme, so it always reads on its surface.
 */
@NullMarked
final class HomeColors {
    static final HomeColors LIGHT =
            new HomeColors(
                    Color.WHITE,
                    Color.rgb(0xee, 0xf0, 0xf4),
                    Color.rgb(0xe8, 0xea, 0xef),
                    Color.rgb(0x33, 0x33, 0x33),
                    Color.rgb(0x1f, 0x1f, 0x1f));
    static final HomeColors NIGHT =
            new HomeColors(
                    Color.rgb(0x30, 0x31, 0x34),
                    Color.rgb(0x3c, 0x40, 0x43),
                    Color.rgb(0x46, 0x49, 0x4e),
                    Color.rgb(0xe8, 0xea, 0xed),
                    Color.rgb(0xe8, 0xea, 0xed));
    static final HomeColors INCOGNITO =
            new HomeColors(
                    Color.rgb(0x2d, 0x29, 0x35),
                    Color.rgb(0x3a, 0x35, 0x42),
                    Color.rgb(0x4a, 0x43, 0x56),
                    Color.rgb(0xee, 0xee, 0xee),
                    Color.rgb(0xee, 0xee, 0xee));

    /** A row's or card's background. */
    final int surface;

    /** A card's preview frame, behind the site's initial until there is a preview. */
    final int previewFrame;

    /** The tile behind a site's initial, a favicon's stand-in, and the initial on it. */
    final int tile;

    final int tileText;

    /** The text on a surface, opaque ({@link #ink} gives it at an alpha). */
    private final int mInk;

    private HomeColors(int surface, int previewFrame, int tile, int tileText, int ink) {
        this.surface = surface;
        this.previewFrame = previewFrame;
        this.tile = tile;
        this.tileText = tileText;
        mInk = ink;
    }

    /** The colours for {@code context}'s theme, or incognito's in {@code incognito}. */
    static HomeColors of(Context context, boolean incognito) {
        if (incognito) return INCOGNITO;
        int night = context.getResources().getConfiguration().uiMode
                & Configuration.UI_MODE_NIGHT_MASK;
        return night == Configuration.UI_MODE_NIGHT_YES ? NIGHT : LIGHT;
    }

    /** The text's colour at {@code alpha} (0–0xff). */
    int ink(int alpha) {
        return (alpha << 24) | (mInk & 0x00ffffff);
    }
}
