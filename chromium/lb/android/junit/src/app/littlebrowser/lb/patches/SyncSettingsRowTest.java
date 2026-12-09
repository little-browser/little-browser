// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.patches;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.content.res.XmlResourceParser;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.xmlpull.v1.XmlPullParser;

import org.chromium.base.ContextUtils;
import org.chromium.base.test.BaseRobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

/** Settings lists Sync last among the basics, opening our page (android/patches/sync-settings.patch). */
@RunWith(BaseRobolectricTestRunner.class)
public class SyncSettingsRowTest {
    private static final String ANDROID = "http://schemas.android.com/apk/res/android";

    // An android: attribute of the current tag, by name, however the compiled XML names it.
    private static String attribute(XmlResourceParser xml, String name) {
        String value = xml.getAttributeValue(ANDROID, name);
        for (int i = 0; value == null && i < xml.getAttributeCount(); i++) {
            String attr = xml.getAttributeName(i);
            if (attr.equals(name) || attr.endsWith(":" + name)) value = xml.getAttributeValue(i);
        }
        return value;
    }

    @Test
    public void mainSettingsHasSyncLastAmongTheBasics() throws Exception {
        Context context = ContextUtils.getApplicationContext();
        List<String> keys = new ArrayList<>();
        List<String> fragments = new ArrayList<>();
        List<Integer> orders = new ArrayList<>();
        try (XmlResourceParser xml =
                context.getResources().getXml(org.chromium.chrome.R.xml.main_preferences)) {
            for (int e = xml.next(); e != XmlPullParser.END_DOCUMENT; e = xml.next()) {
                if (e != XmlPullParser.START_TAG) continue;
                String key = attribute(xml, "key");
                if (key == null) continue;
                keys.add(key);
                String fragment = attribute(xml, "fragment");
                fragments.add(fragment == null ? "" : fragment);
                String order = attribute(xml, "order");
                orders.add(order == null ? -1 : Integer.parseInt(order));
            }
        }
        int sync = keys.indexOf("lb_sync");
        assertTrue("keys read: " + keys, sync > keys.indexOf("basics_section"));
        assertEquals("app.littlebrowser.lb.shell.SyncSettings", fragments.get(sync));
        // The screen sorts by order, and equal orders by translated title: Sync's own order sits
        // strictly after every basic row and before the Advanced header.
        int advanced = keys.indexOf("advanced_section");
        assertEquals(advanced - 1, sync);
        for (int i = keys.indexOf("basics_section"); i < sync; i++) {
            assertTrue(keys.get(i) + ": " + orders, orders.get(i) < orders.get(sync));
        }
        assertTrue("orders: " + orders, orders.get(sync) < orders.get(advanced));
    }
}
