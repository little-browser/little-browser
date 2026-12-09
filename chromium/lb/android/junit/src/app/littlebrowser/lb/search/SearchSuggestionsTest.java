// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

package app.littlebrowser.lb.search;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.mockito.ArgumentMatchers.anyBoolean;
import static org.mockito.ArgumentMatchers.anyString;
import static org.mockito.Mockito.doReturn;
import static org.mockito.Mockito.never;
import static org.mockito.Mockito.verify;

import org.junit.Rule;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.mockito.Mock;
import org.mockito.junit.MockitoJUnit;
import org.mockito.junit.MockitoRule;

import org.chromium.base.test.BaseRobolectricTestRunner;
import org.chromium.chrome.browser.preferences.Pref;
import org.chromium.components.prefs.PrefService;

/** Search suggestions' switch on the Search engine page. */
@RunWith(BaseRobolectricTestRunner.class)
public class SearchSuggestionsTest {
    @Rule public final MockitoRule mMockito = MockitoJUnit.rule();

    @Mock private PrefService mPrefs;

    @Test
    public void theSwitchShowsThePref() {
        doReturn(false).when(mPrefs).getBoolean(Pref.SEARCH_SUGGEST_ENABLED);
        assertFalse(SearchSuggestions.isOn(mPrefs));
        doReturn(true).when(mPrefs).getBoolean(Pref.SEARCH_SUGGEST_ENABLED);
        assertTrue(SearchSuggestions.isOn(mPrefs));
    }

    @Test
    public void turningItSetsThePref() {
        SearchSuggestions.turn(mPrefs, true);
        verify(mPrefs).setBoolean(Pref.SEARCH_SUGGEST_ENABLED, true);
        SearchSuggestions.turn(mPrefs, false);
        verify(mPrefs).setBoolean(Pref.SEARCH_SUGGEST_ENABLED, false);
    }

    // A policy that sets suggestions keeps the switch as it is.
    @Test
    public void aPolicyKeepsTheSwitch() {
        assertTrue(SearchSuggestions.canTurn(mPrefs));
        doReturn(true).when(mPrefs).isManagedPreference(Pref.SEARCH_SUGGEST_ENABLED);
        assertFalse(SearchSuggestions.canTurn(mPrefs));
        SearchSuggestions.turn(mPrefs, true);
        verify(mPrefs, never()).setBoolean(anyString(), anyBoolean());
    }
}
