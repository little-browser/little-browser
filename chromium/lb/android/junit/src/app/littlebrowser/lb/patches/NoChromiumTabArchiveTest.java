// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.tab.TabArchiveSettings;

/**
 * Chromium's own tab archive, of inactive and duplicate tabs, is off on phones too
 * (android/patches/no-chromium-tab-archive.patch): Little Browser's auto-archive is the only one.
 * Left on, it archived a duplicate tab as the app started, and open tabs sync closed it everywhere.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class NoChromiumTabArchiveTest {
    private TabArchiveSettings mSettings;

    @Before
    public void setUp() {
        mSettings = TabArchiveSettings.getInstance();
        mSettings.resetSettingsForTesting();
    }

    @Test
    public void chromiumsArchiveIsOff() {
        assertTrue(TabArchiveSettings.isArchiveForceDisabled());
        assertFalse(mSettings.getArchiveEnabled());
    }

    @Test
    public void itStaysOffWhenItsSettingsAreOn() {
        mSettings.setArchiveEnabled(true);
        mSettings.setArchiveDuplicateTabsEnabled(true);
        assertFalse(mSettings.getArchiveEnabled());
        assertFalse(mSettings.isArchiveDuplicateTabsEnabled());
    }
}
