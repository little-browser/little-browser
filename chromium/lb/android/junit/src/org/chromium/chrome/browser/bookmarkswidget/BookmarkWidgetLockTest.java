// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.bookmarkswidget;

import static org.junit.Assert.assertEquals;

import android.content.Context;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.TextView;

import androidx.test.core.app.ApplicationProvider;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.annotation.Config;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.R;

import app.littlebrowser.lb.lock.BrowserLockTest.FakeLock;
import app.littlebrowser.lb.shell.LockForTests;

/**
 * The bookmarks widget lists none while the browser's lock is on, locked now or not
 * (android/patches/browser-lock-hides.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
@Config(sdk = 33)
public class BookmarkWidgetLockTest {
    private FakeLock mLock;

    @Before
    public void setUp() {
        mLock = LockForTests.install();
    }

    @After
    public void tearDown() {
        LockForTests.remove();
    }

    @Test
    public void oneRowSaysThatTheyAreHidden() {
        Context context = ApplicationProvider.getApplicationContext();
        BookmarkWidgetServiceImpl.BookmarkAdapter widget =
                new BookmarkWidgetServiceImpl.BookmarkAdapter(context, 1);
        mLock.setting = 3;
        widget.onDataSetChanged();
        assertEquals(1, widget.getCount());
        View row = widget.getViewAt(0).apply(context, new FrameLayout(context));
        assertEquals(
                context.getString(app.littlebrowser.lb.shell.R.string.lb_lock_widget),
                ((TextView) row.findViewById(R.id.title)).getText().toString());
        assertEquals(View.GONE, row.findViewById(R.id.favicon).getVisibility());
    }
}
