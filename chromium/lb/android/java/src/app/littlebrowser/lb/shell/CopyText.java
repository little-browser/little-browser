// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.widget.Toast;

import org.chromium.build.annotations.NullMarked;

/** Copying text to the clipboard from a copy button, with a short "copied" message. */
@NullMarked
final class CopyText {
    private CopyText() {}

    /** Puts {@code text} on the clipboard and says {@code copied}; nothing for empty text. */
    static void copy(Context context, String text, int copied) {
        if (text.isEmpty()) return;
        ClipboardManager clipboard =
                (ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
        if (clipboard == null) return;
        clipboard.setPrimaryClip(ClipData.newPlainText(text, text));
        Toast.makeText(context, copied, Toast.LENGTH_SHORT).show();
    }
}
