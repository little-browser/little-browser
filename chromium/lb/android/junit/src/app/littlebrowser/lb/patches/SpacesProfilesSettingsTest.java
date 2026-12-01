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

/**
 * Settings lists Profiles then Spaces first among the basics, opening our pages
 * (android/patches/spaces-profiles-settings.patch).
 */
@RunWith(BaseRobolectricTestRunner.class)
public class SpacesProfilesSettingsTest {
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
    public void mainSettingsHasProfilesThenSpacesBeforeTheSearchEngine() throws Exception {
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
        assertEquals("keys read: " + keys, true, keys.contains("basics_section"));
        int profiles = keys.indexOf("lb_profiles");
        int spaces = keys.indexOf("lb_spaces");
        assertEquals(keys.indexOf("basics_section") + 1, profiles);
        assertEquals(profiles + 1, spaces);
        assertEquals(spaces + 1, keys.indexOf("search_engine"));
        assertEquals("app.littlebrowser.lb.shell.ProfilesSettings", fragments.get(profiles));
        assertEquals("app.littlebrowser.lb.shell.SpacesSettings", fragments.get(spaces));
        // The screen sorts by order, and equal orders by title, which is translated for Chrome's
        // own rows: the Basics header must sort strictly before ours in every language, and every
        // row above it strictly before it.
        int basics = orders.get(keys.indexOf("basics_section"));
        assertTrue("orders: " + orders, basics < orders.get(profiles));
        assertEquals(orders.get(profiles), orders.get(spaces));
        assertTrue("orders: " + orders, orders.get(spaces) < orders.get(spaces + 1));
        for (int i = 0; i < keys.indexOf("basics_section"); i++) {
            if (orders.get(i) >= 0) assertTrue(keys.get(i) + ": " + orders, orders.get(i) < basics);
        }
    }
}
