// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.shell;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.app.Activity;
import android.widget.ImageButton;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;

/** The tablet sidebar's title and address rows. */
@RunWith(BaseRobolectricTestRunner.class)
public class SidebarRowsTest {
    private Activity mActivity;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
    }

    @Test
    public void theTitleRowHasBackForwardReloadThenTheMenuAtItsEnd() {
        SidebarRows rows = new SidebarRows(mActivity);
        // Back, forward, reload, a spacer, the menu; the toggle joins first (SidebarSpaces).
        assertEquals(5, rows.titleRow().getChildCount());
        assertEquals(
                mActivity.getString(R.string.lb_back),
                rows.titleRow().getChildAt(0).getContentDescription());
        assertEquals(
                mActivity.getString(R.string.lb_menu),
                rows.titleRow().getChildAt(4).getContentDescription());
        // The address row: the site's info, a warning (none yet), then the address.
        assertEquals(3, rows.addressRow().getChildCount());
        assertEquals(
                mActivity.getString(R.string.lb_site_info),
                rows.addressRow().getChildAt(0).getContentDescription());
    }

    @Test
    public void showFollowsTheShownTab() {
        SidebarRows rows = new SidebarRows(mActivity);
        rows.show(false, true, false, "example.com", SidebarRows.SECURITY_OK);
        assertFalse(rows.backEnabledForTesting());
        assertTrue(rows.forwardEnabledForTesting());
        // The address as Chromium's bar has it.
        assertEquals("example.com", rows.addressForTesting());

        // Loading: reload is Stop, its tooltip too.
        ImageButton reload = (ImageButton) rows.titleRow().getChildAt(2);
        rows.show(true, false, true, "example.com", SidebarRows.SECURITY_OK);
        assertEquals(mActivity.getString(R.string.lb_stop), reload.getContentDescription());
        assertEquals(mActivity.getString(R.string.lb_stop), rows.reloadTooltipForTesting());
        rows.show(true, false, false, "example.com", SidebarRows.SECURITY_OK);
        assertEquals(mActivity.getString(R.string.lb_reload), reload.getContentDescription());
        assertEquals(mActivity.getString(R.string.lb_reload), rows.reloadTooltipForTesting());
    }

    @Test
    public void aPageTheAddressBarWarnsAboutLeadsWithItsWarning() {
        SidebarRows rows = new SidebarRows(mActivity);
        rows.show(false, false, false, "example.com", SidebarRows.SECURITY_OK);
        assertNull(rows.warningForTesting());
        rows.show(false, false, false, "example.com", SidebarRows.NOT_SECURE);
        assertEquals(mActivity.getString(R.string.lb_not_secure), rows.warningForTesting());
        rows.show(false, false, false, "example.com", SidebarRows.DANGEROUS);
        assertEquals(mActivity.getString(R.string.lb_dangerous), rows.warningForTesting());
        rows.show(false, false, false, "example.com", SidebarRows.SECURITY_OK);
        assertNull(rows.warningForTesting());
    }

    @Test
    public void aNewTabShowsTheHint() {
        SidebarRows rows = new SidebarRows(mActivity);
        rows.show(false, false, false, "", SidebarRows.SECURITY_OK);
        assertEquals("", rows.addressForTesting());
    }

    @Test
    public void buttonsWithoutAShellDoNothing() {
        SidebarRows rows = new SidebarRows(mActivity);
        for (int i = 0; i < rows.titleRow().getChildCount(); i++) {
            rows.titleRow().getChildAt(i).performClick();
        }
        for (int i = 0; i < rows.addressRow().getChildCount(); i++) {
            rows.addressRow().getChildAt(i).performClick();
        }
        rows.addressRow().performClick();
    }
}
