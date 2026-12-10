// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package org.chromium.chrome.browser.omnibox.suggestions;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.mockito.Mockito.mock;

import android.app.Activity;

import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.omnibox.R;
import org.chromium.chrome.browser.omnibox.styles.OmniboxDrawableState;
import org.chromium.chrome.browser.omnibox.styles.OmniboxResourceProvider;
import org.chromium.chrome.browser.omnibox.suggestions.base.BaseSuggestionViewProperties;
import org.chromium.chrome.browser.omnibox.suggestions.basic.SuggestionViewProperties;
import org.chromium.ui.modelutil.PropertyKey;
import org.chromium.ui.modelutil.PropertyModel;

import app.littlebrowser.lb.search.TabSuggestions;

import java.util.Collection;
import java.util.List;

/**
 * The search screen's tab rows (android/patches/search-tabs.patch): what a row shows, what tapping
 * it does, and that it leaves nothing of a suggestion its recycled view showed before.
 */
@RunWith(BaseRobolectricTestRunner.class)
public class LbTabRowsProcessorTest {
    private Activity mActivity;
    private int mFinished;
    private int mOpened;

    @Before
    public void setUp() {
        mActivity = Robolectric.buildActivity(Activity.class).setup().get();
        TabSuggestions.setProvider(
                mActivity,
                query ->
                        List.of(
                                new TabSuggestions.Row(
                                        "Mail", "Personal · mail.example", () -> mOpened++)));
    }

    @After
    public void tearDown() {
        TabSuggestions.setProvider(mActivity, null);
    }

    private PropertyModel row() {
        LbTabRowsProcessor processor =
                new LbTabRowsProcessor(
                        mActivity, mock(OmniboxResourceProvider.class), () -> mFinished++);
        List<DropdownItemViewInfo> rows = processor.rows("ma");
        assertEquals(1, rows.size());
        return rows.get(0).model;
    }

    @Test
    public void aRowShowsItsTabAndTappingItOpensTheTab() {
        PropertyModel model = row();
        assertEquals("Mail", model.get(SuggestionViewProperties.TEXT_LINE_1_TEXT).toString());
        assertEquals(
                "Personal · mail.example",
                model.get(SuggestionViewProperties.TEXT_LINE_2_TEXT).toString());
        assertEquals(
                "Mail", model.get(SuggestionViewProperties.CONTENT_DESCRIPTION_SUPPLIER).get());
        OmniboxDrawableState icon = model.get(BaseSuggestionViewProperties.ICON);
        assertEquals(R.drawable.ic_globe_24dp, icon.resourceIdForTesting);
        assertEquals(OmniboxDrawableState.IconSize.SMALL, icon.size);
        assertTrue(icon.allowTint);
        model.get(BaseSuggestionViewProperties.ON_ACTIVATE).onResult(0);
        assertEquals(1, mFinished);
        assertEquals(1, mOpened);
    }

    // A view is bound only with what its model sets, so a key left unset would keep a recycled
    // suggestion's refine button, chips, dot or long press on the tab row.
    @Test
    public void aRowClearsWhatARecycledSuggestionViewShowedOrDid() {
        PropertyModel model = row();
        Collection<PropertyKey> set = model.getAllSetProperties();
        PropertyKey[] cleared = {
            BaseSuggestionViewProperties.ACTION_BUTTONS,
            BaseSuggestionViewProperties.ACTION_CHIPS,
            BaseSuggestionViewProperties.END_ICON,
            BaseSuggestionViewProperties.ON_LONG_CLICK,
            BaseSuggestionViewProperties.ON_FOCUS_VIA_SELECTION,
            BaseSuggestionViewProperties.ON_TOUCH_DOWN_EVENT,
            SuggestionViewProperties.IS_SEARCH_SUGGESTION,
            SuggestionViewProperties.TEXT_LINE_1_WRAP,
            SuggestionViewProperties.TEXT_LINE_2_WRAP,
        };
        for (PropertyKey key : cleared) assertTrue(key.toString(), set.contains(key));
        assertNull(model.get(BaseSuggestionViewProperties.ACTION_BUTTONS));
        assertNull(model.get(BaseSuggestionViewProperties.ACTION_CHIPS));
        assertNull(model.get(BaseSuggestionViewProperties.END_ICON));
        assertNull(model.get(BaseSuggestionViewProperties.ON_LONG_CLICK));
        assertNull(model.get(BaseSuggestionViewProperties.ON_FOCUS_VIA_SELECTION));
        assertNull(model.get(BaseSuggestionViewProperties.ON_TOUCH_DOWN_EVENT));
        assertFalse(model.get(SuggestionViewProperties.IS_SEARCH_SUGGESTION));
        assertFalse(model.get(SuggestionViewProperties.TEXT_LINE_1_WRAP));
        assertFalse(model.get(SuggestionViewProperties.TEXT_LINE_2_WRAP));
    }
}
