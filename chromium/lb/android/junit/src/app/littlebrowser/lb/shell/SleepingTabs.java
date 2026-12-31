// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.mock;

import android.app.Activity;

import java.util.Map;

/** Puts tabs to sleep in a window that is being made again, for tests outside this package. */
public final class SleepingTabs {
    private SleepingTabs() {}

    public static void sleep(int tabId) {
        LbPhoneShell.TabExtra extra = new LbPhoneShell.TabExtra();
        extra.asleep = true;
        Activity window = mock(Activity.class);
        doReturn(1).when(window).getTaskId();
        RemadeWindows.keep(window, new RemadeWindows.Kept("Default", "a", Map.of(tabId, extra)));
    }

    public static void clear() {
        RemadeWindows.clearForTesting();
    }
}
