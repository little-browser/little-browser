// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.omnibox;

import static org.junit.Assert.assertEquals;

import android.app.Activity;
import android.view.accessibility.AccessibilityNodeInfo;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

/**
 * The address's spoken security warning is about the shown page: a blank address, as home over a
 * page has it, has none (android/patches/url-bar-blank-no-warning.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class UrlBarBlankWarningTest {
    private UrlBar mUrlBar;

    @Before
    public void setUp() {
        Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
        activity.setTheme(R.style.Theme_BrowserUI_DayNight);
        mUrlBar = new UrlBarApi26(activity, null);
        mUrlBar.setHint("Search or address");
        mUrlBar.setAccessibilityWarning("Connection is not secure");
    }

    private String spoken() {
        AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain();
        mUrlBar.onInitializeAccessibilityNodeInfo(info);
        return String.valueOf(info.getText());
    }

    @Test
    public void aShownAddressSaysItsPagesWarning() {
        mUrlBar.setText("example.com");
        assertEquals("example.com. Connection is not secure", spoken());
    }

    @Test
    public void aBlankAddressSaysNoWarning() {
        mUrlBar.setText("");
        assertEquals("Search or address", spoken());
    }
}
